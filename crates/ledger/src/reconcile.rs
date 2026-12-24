use crate::{
    Source, Tool, Usage,
    input::{Issue, Log, Observation, Start},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};

/// Keep the ordered source inventory even for copies whose events are omitted.
pub(crate) fn reconcile(logs: &mut [Log]) -> Vec<Source> {
    let mut seen = HashMap::new();
    let mut sessions: HashMap<String, Vec<usize>> = HashMap::new();
    let mut sources = Vec::with_capacity(logs.len());
    for (index, log) in logs.iter_mut().enumerate() {
        // The readable part of a damaged archive never proves a complete copy.
        let unique = log.damaged().then_some(index);
        let key = (log.bytes, log.digest.clone(), unique);
        let duplicate_of = seen.get(&key).cloned();
        if duplicate_of.is_some() {
            log.observations.clear();
        } else {
            seen.insert(key, log.path.clone());
            if !log.invalid_meta
                && let Some(id) = &log.session
            {
                sessions.entry(id.clone()).or_default().push(index);
            }
        }
        sources.push(Source {
            tool: Tool::Codex,
            file: log.path.clone(),
            bytes: log.bytes,
            blake3: log.digest.clone(),
            duplicate_of,
            shared_with: None,
            shared_through_line: None,
        });
    }

    for group in sessions.values().filter(|group| group.len() > 1) {
        // Where a file breaks off is not a conflicting observation. Return it
        // to its own file for review after comparing completed records.
        let mut pending = Vec::new();
        for &i in group {
            let observations = &mut logs[i].observations;
            if let Some(tail) = observations
                .pop_if(|o| matches!(o.issue, Some(Issue::UnfinishedLine | Issue::DamagedArchive)))
            {
                pending.push((i, tail));
            }
        }
        // Unless Codex named them all, any log may be a copy of any other.
        let named = group.iter().all(|&i| logs[i].id().is_some());
        let mut copies: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for &i in group {
            let id = logs[i].id().filter(|_| named).unwrap_or_default();
            copies.entry(id.to_owned()).or_default().push(i);
        }
        let found = copies
            .into_iter()
            .map(|(id, indices)| (id, merge(logs, &mut sources, &indices)))
            .collect();
        follow(logs, &found);
        for (i, tail) in pending {
            logs[i].observations.push(tail);
        }
    }
    sources
}

/// Copies of one log count once. Returns the copy that keeps the shared part.
fn merge(logs: &mut [Log], sources: &mut [Source], indices: &[usize]) -> usize {
    // The first path in a tie wins. An earlier snapshot may end anywhere
    // along the same history. Only a conflicting observation splits it.
    let &primary = indices
        .iter()
        .min_by_key(|&&i| Reverse((logs[i].observations.len(), logs[i].bytes)))
        .unwrap();
    let reference = &logs[primary];
    let boundary = indices
        .iter()
        .filter(|&&i| i != primary)
        .filter_map(|&i| {
            reference
                .observations
                .iter()
                .zip(&logs[i].observations)
                .position(|(a, b)| a.prefix != b.prefix)
        })
        .min()
        .unwrap_or(reference.observations.len());

    for &i in indices {
        let shared = boundary.min(logs[i].observations.len());
        let observations = &mut logs[i].observations;
        for obs in &mut observations[shared..] {
            obs.issue = Some(Issue::OverlappingSession);
        }
        if i != primary && shared > 0 {
            sources[i].shared_with = Some(sources[primary].file.clone());
            sources[i].shared_through_line = Some(observations[shared - 1].line);
            observations.drain(..shared);
            logs[i].baseline = None;
        }
    }
    primary
}

/// Codex goes on in a new log when a conversation is rolled back, and copies no
/// rows into it. Every log then holds calls of its own, later than those in the
/// logs before it. A log that does not fit in goes to review, the others count.
fn follow(logs: &mut [Log], found: &BTreeMap<String, usize>) {
    let mut order = Vec::new();
    for &i in found.values() {
        let times = || logs[i].observations.iter().filter_map(|o| o.time);
        if let (Some(from), Some(to)) = (times().min(), times().max()) {
            order.push((from, to, i));
        }
    }
    order.sort();
    let mut end = None;
    for (n, &(from, to, i)) in order.iter().enumerate() {
        let log = &logs[i];
        let (fits, start) = match origin(logs, found, log) {
            Origin::Unknown => (true, None),
            // A copied history would start at zero as well.
            Origin::Zero => {
                let copied = order[..n].iter().any(|&(.., e)| repeats(log, &logs[e]));
                (grows_from(log, ZERO) && !copied, None)
            }
            Origin::Record(source, record) => {
                let fits = record.cumulative.is_some_and(|n| grows_from(log, n));
                let start = Start {
                    file: source.path.clone(),
                    record: record.clone(),
                };
                (fits, Some(start))
            }
        };
        let log = &mut logs[i];
        // Nothing comes before the first log, so it cannot repeat anything.
        if n == 0 || (fits && end <= Some(from)) {
            log.start = start;
        } else {
            for obs in &mut log.observations {
                obs.issue = Some(Issue::OverlappingSession);
            }
        }
        end = end.max(Some(to));
    }
}

const ZERO: Usage = Usage {
    input_tokens: 0,
    output_tokens: 0,
    cached_input_tokens: Some(0),
    reasoning_output_tokens: Some(0),
    total_tokens: Some(0),
};

enum Origin<'a> {
    Zero,
    Record(&'a Log, &'a Observation),
    /// The earlier log is missing, or cannot be read up to the position.
    Unknown,
}

/// What the header says the running total of a log starts from.
fn origin<'a>(logs: &'a [Log], found: &BTreeMap<String, usize>, log: &'a Log) -> Origin<'a> {
    let mut next = log.continues.as_ref();
    // A broken header could lead back to itself.
    for _ in found {
        let Some(at) = next else {
            return Origin::Zero;
        };
        let Some(source) = found
            .get(&at.log)
            .map(|&i| &logs[i])
            .filter(|source| at.end <= source.offset())
        else {
            return Origin::Unknown;
        };
        let last = source.observations.iter().rev().find(|o| {
            o.end <= at.end
                && !matches!(
                    o.issue,
                    Some(Issue::UnverifiedUsageRecord | Issue::MissingInfo)
                )
        });
        match last {
            Some(record) if record.issue.is_none() => return Origin::Record(source, record),
            Some(_) => return Origin::Unknown,
            None => next = source.continues.as_ref(),
        }
    }
    Origin::Unknown
}

/// The first new count is one call above `total`.
fn grows_from(log: &Log, total: Usage) -> bool {
    log.observations
        .iter()
        .filter(|o| o.issue.is_none())
        // Codex can repeat the last count before the first new one.
        .find(|o| o.cumulative != Some(total))
        .is_none_or(|o| {
            o.cumulative
                .zip(o.last)
                .is_some_and(|(now, last)| now.delta(total).is_ok_and(|d| d.matches_last(last)))
        })
}

/// The first count of `log` is also in `earlier`.
fn repeats(log: &Log, earlier: &Log) -> bool {
    let first = log.observations.iter().find(|o| o.issue.is_none());
    first.is_some_and(|first| {
        earlier
            .observations
            .iter()
            .any(|o| (o.cumulative, o.last) == (first.cumulative, first.last))
    })
}

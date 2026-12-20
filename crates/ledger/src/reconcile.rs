use crate::{
    Source,
    input::{Issue, Log},
};
use std::{cmp::Reverse, collections::HashMap};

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
            file: log.path.clone(),
            bytes: log.bytes,
            blake3: log.digest.clone(),
            duplicate_of,
            shared_with: None,
            shared_through_line: None,
        });
    }

    for indices in sessions.values().filter(|group| group.len() > 1) {
        // Where a file breaks off is not a conflicting observation. Return it
        // to its own file for review after comparing completed records.
        let mut pending = Vec::new();
        for &i in indices {
            let observations = &mut logs[i].observations;
            if let Some(tail) = observations
                .pop_if(|o| matches!(o.issue, Some(Issue::UnfinishedLine | Issue::DamagedArchive)))
            {
                pending.push((i, tail));
            }
        }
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
        for (i, tail) in pending {
            logs[i].observations.push(tail);
        }
    }
    sources
}

use crate::{Event, Ledger, Source, Status, Usage, input::Issue};
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::{io, path::PathBuf};

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct Totals {
    pub total: u128,
    pub input: u128,
    pub output: u128,
    pub cached_input: Option<u128>,
    pub reasoning_output: Option<u128>,
}

impl Default for Totals {
    fn default() -> Self {
        Self {
            total: 0,
            input: 0,
            output: 0,
            cached_input: Some(0),
            reasoning_output: Some(0),
        }
    }
}

impl From<Usage> for Totals {
    fn from(usage: Usage) -> Self {
        let (input, output) = (usage.input_tokens.into(), usage.output_tokens.into());
        Self {
            total: input + output,
            input,
            output,
            cached_input: usage.cached_input_tokens.map(u128::from),
            reasoning_output: usage.reasoning_output_tokens.map(u128::from),
        }
    }
}

impl Totals {
    pub(crate) fn add(&mut self, more: impl Into<Self>) {
        let more = more.into();
        let sum = |(a, b): (u128, u128)| a + b;
        self.input += more.input;
        self.output += more.output;
        self.total = self.input + self.output;
        self.cached_input = self.cached_input.zip(more.cached_input).map(sum);
        self.reasoning_output = self.reasoning_output.zip(more.reasoning_output).map(sum);
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Group {
    pub name: Option<String>,
    pub usage: Totals,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub reasoning_efforts: BTreeSet<Option<String>>,
}

#[derive(Debug, Default, Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Any,
    Unknown,
    Exact(String),
}

impl Filter {
    fn matches(&self, value: &Option<String>) -> bool {
        match self {
            Self::Any => true,
            Self::Unknown => value.is_none(),
            Self::Exact(wanted) => value.as_ref() == Some(wanted),
        }
    }
}

#[derive(Debug, Default, Serialize, serde::Deserialize, Clone)]
pub struct Query {
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    pub project: Filter,
    pub model: Filter,
    pub session: Filter,
}

impl Query {
    fn matches(&self, e: &Event) -> bool {
        // Undated observations remain visible, outside all daily buckets.
        e.day
            .is_none_or(|d| self.start.is_none_or(|s| s <= d) && self.end.is_none_or(|t| d <= t))
            && self.project.matches(&e.project)
            && self.model.matches(&e.model)
            && self.session.matches(&e.session)
    }
}

#[derive(Debug, Serialize)]
pub struct Day {
    pub day: NaiveDate,
    pub usage: Totals,
    pub included: usize,
    pub review: usize,
    pub excluded: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub roots: Vec<PathBuf>,
    pub synthetic: bool,
    pub query: Query,
    pub daily: Vec<Day>,
    pub included: usize,
    pub scanned_at: String,
    pub day: Option<NaiveDate>,
    pub confirmed: Totals,
    pub review: usize,
    pub undated: usize,
    pub excluded: usize,
    pub duplicates: usize,
    /// Archives that could not be decoded to the end, whatever the filters.
    pub damaged: usize,
    pub projects: Vec<Group>,
    pub models: Vec<Group>,
    pub sessions: Vec<Group>,
    pub sources: Vec<Source>,
    pub events: Vec<Event>,
}

fn ranked(groups: BTreeMap<&Option<String>, Group>) -> Vec<Group> {
    let mut groups: Vec<_> = groups
        .into_iter()
        .map(|(name, group)| Group {
            name: name.clone(),
            ..group
        })
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.usage.total));
    groups
}

impl Ledger {
    pub fn query(&self, query: Query) -> io::Result<Report> {
        if query
            .start
            .zip(query.end)
            .is_some_and(|(start, end)| start > end)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "起始日期不能晚于结束日期",
            ));
        }
        let mut report = Report {
            roots: self.roots.clone(),
            synthetic: self.synthetic,
            scanned_at: self.scanned_at.clone(),
            sources: self.sources.clone(),
            duplicates: self
                .sources
                .iter()
                .filter(|s| s.duplicate_of.is_some())
                .count(),
            damaged: self
                .events
                .iter()
                .filter(|e| e.rule == Issue::DamagedArchive.code())
                .count(),
            day: query.start.filter(|d| Some(*d) == query.end),
            query,
            ..Report::default()
        };
        let mut daily = BTreeMap::new();
        let mut groups: [BTreeMap<&Option<String>, Group>; 3] = Default::default();
        for e in self.events.iter().filter(|e| report.query.matches(e)) {
            report.events.push(e.clone());
            report.undated += usize::from(e.day.is_none());
            let bucket = e.day.map(|day| {
                daily.entry(day).or_insert_with(|| Day {
                    day,
                    usage: Totals::default(),
                    included: 0,
                    review: 0,
                    excluded: 0,
                })
            });
            match e.status {
                Status::Review => {
                    report.review += 1;
                    if let Some(day) = bucket {
                        day.review += 1;
                    }
                }
                Status::Excluded => {
                    report.excluded += 1;
                    if let Some(day) = bucket {
                        day.excluded += 1;
                    }
                }
                Status::Included => {
                    let diff = e.delta.expect("included requires a delta");
                    let day = bucket.expect("included requires a date");
                    day.usage.add(diff);
                    day.included += 1;
                    report.included += 1;
                    report.confirmed.add(diff);
                    let [projects, models, sessions] = &mut groups;
                    projects.entry(&e.project).or_default().usage.add(diff);
                    sessions.entry(&e.session).or_default().usage.add(diff);
                    let model = models.entry(&e.model).or_default();
                    model.usage.add(diff);
                    model.reasoning_efforts.insert(e.reasoning_effort.clone());
                }
            }
        }
        report.daily = daily.into_values().collect();
        [report.projects, report.models, report.sessions] = groups.map(ranked);
        Ok(report)
    }
}

//! What Claude's desktop app writes down about the subscription. The logs of
//! Claude Code only name a limit once it is used up.
use agentdesk_ledger::quota::{
    Shown,
    claude::{Answers, History},
};
use chrono::{DateTime, Local};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    mem,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The app keeps about a month, which takes a fraction of this.
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Default)]
struct Record {
    /// Length and time of the file when it was read.
    version: Option<(u64, SystemTime)>,
    history: Option<History>,
}

impl Record {
    fn refresh(&mut self, file: &Path) -> io::Result<()> {
        let file = File::open(file)?;
        let info = file.metadata()?;
        let version = Some((info.len(), info.modified()?));
        if version == self.version {
            return Ok(());
        }
        let mut text = Vec::new();
        file.take(LIMIT).read_to_end(&mut text)?;
        // One that is just being written still says what it said before.
        if let Ok(history) = History::read(&text) {
            self.history = history;
            self.version = version;
        }
        Ok(())
    }
}

/// The quota of Claude, which takes a file and the answers in the logs.
pub struct Plan {
    /// Every place where the file can be. It has moved before.
    places: Box<dyn Fn() -> Vec<PathBuf> + Send>,
    records: BTreeMap<PathBuf, Record>,
    answers: Answers,
}

impl Plan {
    /// Logs are only followed from now on. `answers` are those before.
    pub fn new(places: impl Fn() -> Vec<PathBuf> + Send + 'static, answers: Answers) -> Self {
        Self {
            places: Box::new(places),
            records: BTreeMap::new(),
            answers,
        }
    }

    pub(crate) fn add(&mut self, answers: Answers) {
        self.answers.merge(answers);
    }

    /// Read whatever has changed.
    pub(crate) fn look(&mut self) {
        let mut known = mem::take(&mut self.records);
        for file in (self.places)() {
            let mut record = known.remove(&file).unwrap_or_default();
            match record.refresh(&file) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => {
                    self.records.insert(file, record);
                }
            }
        }
    }

    pub(crate) fn view(&self, now: DateTime<Local>) -> Option<Shown> {
        let known = self.records.iter();
        let (file, history) = known
            .filter_map(|(file, record)| Some((file, record.history.as_ref()?)))
            .max_by_key(|(_, history)| history.seen())?;
        Some(Shown {
            file: Some(file.clone()),
            ..history.view(&self.answers, now)
        })
    }
}

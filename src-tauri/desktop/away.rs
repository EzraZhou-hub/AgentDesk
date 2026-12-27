//! Notices that somebody was away for a while and is back.
use chrono::{DateTime, Local, TimeDelta};
use std::{fs, path::Path};
use windows::Win32::{
    System::SystemInformation::GetTickCount,
    UI::{
        Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        Shell::{QUNS_NOT_PRESENT, SHQueryUserNotificationState},
    },
};

type Time = DateTime<Local>;

/// Whoever comes back for less than this has not really been back.
const GLANCE: TimeDelta = TimeDelta::seconds(15);
/// How long an absence can be looked up.
const KEPT: TimeDelta = TimeDelta::minutes(30);

/// The latest use of the keyboard or the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// Another one for every input. The time alone is not exact enough, and
    /// moves along when the clock is set.
    mark: u32,
    pub at: Time,
}

/// Ask Windows. What is typed to unlock the screen does not count.
pub fn input(now: Time) -> Option<Input> {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    let idle = unsafe {
        let locked = SHQueryUserNotificationState() == Ok(QUNS_NOT_PRESENT);
        if locked || !GetLastInputInfo(&mut last).as_bool() {
            return None;
        }
        // It starts over after 49 days, and goes on while the computer sleeps.
        GetTickCount().wrapping_sub(last.dwTime)
    };
    Some(Input {
        mark: last.dwTime,
        at: now - TimeDelta::milliseconds(idle.into()),
    })
}

/// Tests write down for how many seconds nobody has been there. Without such a
/// file somebody is.
pub fn pretended(file: &Path, now: Time) -> Option<Input> {
    let seconds = fs::read_to_string(file).ok();
    let seconds = seconds.and_then(|s| s.trim().parse().ok());
    let written = fs::metadata(file).and_then(|m| m.modified());
    Some(match (seconds, written) {
        (Some(seconds), Ok(written)) => Input {
            mark: 0,
            at: Time::from(written) - TimeDelta::seconds(seconds),
        },
        _ => Input {
            mark: now.timestamp_millis() as u32 | 1,
            at: now,
        },
    })
}

#[derive(Default)]
pub struct Watch {
    last: Option<Input>,
    /// From the last input before it to the first one after it.
    away: Option<(Time, Time)>,
}

impl Watch {
    /// Look whether somebody is there. Without a limit nobody wants to know.
    pub fn look(&mut self, input: Option<Input>, limit: Option<TimeDelta>) {
        let Some(limit) = limit else {
            *self = Self::default();
            return;
        };
        let Some(input) = input else {
            return;
        };
        let Some(last) = self.last.replace(input) else {
            return;
        };
        if input.mark != last.mark && input.at - last.at >= limit {
            let from = match self.away {
                Some((from, to)) if last.at - to < GLANCE => from,
                _ => last.at,
            };
            self.away = Some((from, input.at));
        }
    }

    /// The latest absence, for as long as it is worth a look.
    pub fn over(&self, now: Time) -> Option<(Time, Time)> {
        self.away.filter(|(_, to)| now - *to < KEPT)
    }

    /// Since when nothing may be forgotten. Whoever is there may just have left.
    pub fn left(&self, now: Time) -> Option<Time> {
        let last = self.last?.at;
        let from = self.away.filter(|(_, to)| {
            let glance = last - *to < GLANCE;
            glance || now - *to < KEPT
        });
        Some(from.map_or(last, |(from, _)| from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32, minute: u32, second: u32) -> Time {
        let time = Local.with_ymd_and_hms(2026, 12, 15, hour, minute, second);
        time.unwrap()
    }

    const LIMIT: Option<TimeDelta> = Some(TimeDelta::minutes(10));

    /// Somebody presses a key at each of these times.
    fn press(watch: &mut Watch, times: &[Time]) {
        for time in times {
            let input = Input {
                mark: time.timestamp() as u32,
                at: *time,
            };
            watch.look(Some(input), LIMIT);
        }
    }

    #[test]
    fn a_long_pause_is_an_absence_once_somebody_is_back() {
        let mut watch = Watch::default();
        assert_eq!(watch.left(at(9, 0, 0)), None);
        press(&mut watch, &[at(9, 0, 0), at(9, 9, 59), at(9, 19, 58)]);
        assert_eq!(watch.over(at(9, 20, 0)), None);
        // The same input as before says nothing new, even when the clock is set.
        let same = Input {
            mark: at(9, 19, 58).timestamp() as u32,
            at: at(9, 49, 58),
        };
        watch.look(Some(same), LIMIT);
        assert_eq!(watch.over(at(9, 50, 0)), None);
        press(&mut watch, &[at(9, 50, 0), at(10, 32, 0)]);
        let away = (at(9, 50, 0), at(10, 32, 0));
        assert_eq!(watch.over(at(10, 32, 0)), Some(away));
        // It can be looked up for a while, and nothing of it is forgotten.
        press(&mut watch, &[at(10, 40, 0), at(10, 49, 0), at(10, 58, 0)]);
        assert_eq!(watch.over(at(11, 1, 59)), Some(away));
        assert_eq!(watch.left(at(11, 1, 59)), Some(at(9, 50, 0)));
        assert_eq!(watch.over(at(11, 2, 0)), None);
        assert_eq!(watch.left(at(11, 2, 0)), Some(at(10, 58, 0)));
    }

    #[test]
    fn a_locked_screen_and_a_short_glance_do_not_end_an_absence() {
        let mut watch = Watch::default();
        press(&mut watch, &[at(9, 0, 0)]);
        // The password is typed at 9:30, but the screen stays locked.
        watch.look(None, LIMIT);
        assert_eq!(watch.over(at(9, 30, 0)), None);
        press(&mut watch, &[at(9, 45, 0), at(9, 45, 10)]);
        assert_eq!(watch.over(at(9, 46, 0)), Some((at(9, 0, 0), at(9, 45, 0))));
        // They only looked in. Later it may be long since then.
        assert_eq!(watch.left(at(12, 0, 0)), Some(at(9, 0, 0)));
        press(&mut watch, &[at(12, 0, 0), at(12, 0, 20)]);
        assert_eq!(watch.over(at(12, 1, 0)), Some((at(9, 0, 0), at(12, 0, 0))));
        // This time they stayed.
        press(&mut watch, &[at(12, 20, 0)]);
        let last = (at(12, 0, 20), at(12, 20, 0));
        assert_eq!(watch.over(at(12, 21, 0)), Some(last));
        watch.look(None, None);
        assert_eq!(
            (watch.over(at(12, 21, 0)), watch.left(at(12, 21, 0))),
            (None, None)
        );
    }

    #[test]
    fn tests_can_pretend_that_nobody_is_there() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("idle");
        let mut watch = Watch::default();
        let mut look = |now| watch.look(pretended(&file, now), LIMIT);
        let now = Local::now();
        look(now);
        fs::write(&file, "2520").unwrap();
        look(now);
        look(now + TimeDelta::seconds(1));
        fs::remove_file(&file).unwrap();
        look(now + TimeDelta::seconds(2));
        let (from, to) = watch.over(now + TimeDelta::seconds(2)).unwrap();
        assert_eq!((to - from).num_minutes(), 42);
    }

    #[test]
    fn windows_tells_when_the_last_input_was() {
        let now = Local::now();
        // Nobody can say who is at the computer while this runs.
        if let Some(input) = input(now) {
            assert!(input.at <= now && now - input.at < TimeDelta::days(50));
        }
    }
}

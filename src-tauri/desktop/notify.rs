//! Windows notifications: what to say, how loud, and when to stay quiet.
use crate::{
    away::{self, Input},
    jump,
    startup::Startup,
};
use agentdesk_ledger::{
    Tool,
    alerts::{About, Alert, Low, News},
    live::{Client, Failure, State as Doing, Task},
};
use chrono::{DateTime, Days, Local, NaiveTime, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
use tauri::{
    AppHandle, Manager, Wry,
    menu::{CheckMenuItem, CheckMenuItemBuilder, Submenu, SubmenuBuilder},
};
use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{
        NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier,
    },
    Win32::{
        System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
    core::HSTRING,
};

type Time = DateTime<Local>;

/// Who Windows names as the sender, and what the links to it begin with.
/// Development copies are a different one.
const SENDER: &str = if cfg!(debug_assertions) {
    "dev.agentdesk.desktop.debug"
} else {
    "dev.agentdesk.desktop"
};
/// Windows only takes one back by its tag if it is in a group as well.
const GROUP: &str = "agentdesk";
const ICON: &[u8] = include_bytes!("../../public/agentdesk.png");

/// Sounds that come with Windows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    Off,
    Default,
    Im,
    Mail,
    Reminder,
    Sms,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quiet {
    Off,
    Hour,
    Morning,
    Always,
}

/// With the ids and labels of the tray items.
const CHOICES: [(Quiet, &str, &str); 4] = [
    (Quiet::Off, "quiet-off", "关闭"),
    (Quiet::Hour, "quiet-hour", "1 小时"),
    (Quiet::Morning, "quiet-morning", "到明天 8 点"),
    (Quiet::Always, "quiet-always", "一直开启"),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    enabled: bool,
    /// Sessions that wait for the user, failed or went silent.
    attention: bool,
    finished: bool,
    quota: bool,
    sound: Sound,
    /// Show what each session is called, here and in both windows, where its
    /// steps are shown as well.
    names: bool,
    /// After how many minutes without input somebody was away and gets a
    /// summary. Never if it is 0.
    away: u8,
    quiet: Quiet,
    until: Option<Time>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            attention: true,
            finished: true,
            quota: true,
            sound: Sound::Default,
            names: false,
            away: 10,
            quiet: Quiet::Off,
            until: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    Enabled(bool),
    Attention(bool),
    Finished(bool),
    Quota(bool),
    Sound(Sound),
    Names(bool),
    Away(u8),
    Quiet(Quiet),
}

impl Settings {
    fn edit(&mut self, edit: Edit, now: Time) {
        match edit {
            Edit::Enabled(value) => self.enabled = value,
            Edit::Attention(value) => self.attention = value,
            Edit::Finished(value) => self.finished = value,
            Edit::Quota(value) => self.quota = value,
            Edit::Sound(value) => self.sound = value,
            Edit::Names(value) => self.names = value,
            Edit::Away(value) => self.away = value,
            Edit::Quiet(value) => {
                self.quiet = value;
                self.until = match value {
                    Quiet::Off | Quiet::Always => None,
                    Quiet::Hour => Some(now + TimeDelta::hours(1)),
                    Quiet::Morning => {
                        let eight = NaiveTime::from_hms_opt(8, 0, 0).unwrap();
                        (now + Days::new(1)).with_time(eight).earliest()
                    }
                };
            }
        }
    }

    /// End a quiet time that has run out. Returns whether there was one.
    fn settle(&mut self, now: Time) -> bool {
        let timed = matches!(self.quiet, Quiet::Hour | Quiet::Morning);
        let over = timed && self.until.is_none_or(|end| now >= end);
        if over {
            (self.quiet, self.until) = (Quiet::Off, None);
        }
        over
    }

    fn wants(&self, alert: &Alert) -> bool {
        let kind = match &alert.about {
            About::Quota(_) => self.quota,
            About::Task(task) if task.state == Doing::Finished => self.finished,
            About::Task(_) => self.attention,
        };
        self.enabled && self.quiet == Quiet::Off && kind
    }
}

/// The clock time, with the date when it is another day.
fn moment(time: Time, now: Time) -> String {
    let format = if time.date_naive() == now.date_naive() {
        "%H:%M"
    } else {
        "%-m 月 %-d 日 %H:%M"
    };
    time.format(format).to_string()
}

fn elapsed(time: TimeDelta) -> String {
    let s = time.num_seconds().max(0);
    let (hours, minutes, seconds) = (s / 3600, s / 60 % 60, s % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// The same in words, as in sessions.ts.
fn span(time: TimeDelta) -> String {
    let minutes = time.num_minutes().max(0);
    let (days, hours) = (minutes / 1440, minutes / 60);
    let (whole, rest) = match (days, hours) {
        (0, 0) => return format!("{minutes} 分钟"),
        (0, _) => (format!("{hours} 小时"), (minutes % 60, "分钟")),
        _ => (format!("{days} 天"), (hours % 24, "小时")),
    };
    match rest {
        (0, _) => whole,
        (n, unit) => format!("{whole} {n} {unit}"),
    }
}

/// Windows refuses tags of more than 64 characters.
fn tag(id: &str) -> String {
    let letters = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-');
    letters.take(64).collect()
}

/// Which one a link is from. Anybody can write such a link.
pub fn from_link(link: &str) -> String {
    link.split_once(':')
        .map_or_else(String::new, |(_, rest)| tag(rest))
}

/// Make text from a log safe for XML and no longer than anyone reads.
fn clean(text: &str) -> String {
    let mut safe = String::new();
    for c in text.chars().take(200) {
        match c {
            '&' => safe += "&amp;",
            '<' => safe += "&lt;",
            '>' => safe += "&gt;",
            '"' => safe += "&quot;",
            c if c.is_whitespace() => safe.push(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => safe.push(c),
        }
    }
    safe
}

/// What Windows is asked to show.
struct Toast {
    /// A new one takes the place of an older one with the same tag.
    tag: String,
    texts: Vec<String>,
    /// Where a click leads. The main window if nowhere.
    task: Option<Task>,
}

impl Toast {
    fn of(alert: &Alert) -> Self {
        let task = match &alert.about {
            About::Task(task) => task.as_ref(),
            About::Quota(Low { tool, window }) => {
                let name = match window.minutes {
                    n if n % 1440 == 0 => format!("{} 天", n / 1440),
                    n if n % 60 == 0 => format!("{} 小时", n / 60),
                    n => format!("{n} 分钟"),
                };
                let left = window.left.unwrap_or_default().floor();
                // The subscription is for more than Claude Code.
                let plan = match tool {
                    Tool::Codex => "Codex",
                    Tool::Claude => "Claude",
                };
                let mut texts = vec![format!("{plan} {name}额度只剩 {left}%")];
                texts.extend(window.resets.map(|resets| {
                    let about = if window.estimated { "约 " } else { "" };
                    format!("{about}{} 重置", moment(resets, alert.at))
                }));
                return Self {
                    tag: format!("quota-{}", tool.code()),
                    texts,
                    task: None,
                };
            }
        };
        let id = task.id.as_deref().unwrap_or_default();
        let name = task.name.clone().or_else(|| {
            let opened = moment(task.opened?, alert.at);
            Some(format!("{opened} 开始的会话"))
        });
        let tool = task.tool.name();
        let mut texts = vec![
            format!("{} · {}", project(task), headline(task)),
            name.map_or(tool.into(), |name| format!("{tool} · {name}")),
        ];
        texts.extend(reason(task, alert.at));
        Self {
            tag: tag(id),
            texts,
            task: Some(task.clone()),
        }
    }

    fn test() -> Self {
        Self {
            tag: "test".into(),
            texts: vec![
                "AgentDesk 通知测试".into(),
                "能看到这条，说明通知可以正常弹出。".into(),
            ],
            task: None,
        }
    }

    fn xml(&self, sound: Sound) -> String {
        let texts: String = self
            .texts
            .iter()
            .map(|text| format!("<text>{}</text>", clean(text)))
            .collect();
        // Every click comes back here, also from the notification center. Windows
        // would start an app that is not open for a link that leads there.
        let link = format!("{SENDER}:{}", clean(&self.tag));
        let event = match sound {
            Sound::Off => None,
            Sound::Default => Some("Default"),
            Sound::Im => Some("IM"),
            Sound::Mail => Some("Mail"),
            Sound::Reminder => Some("Reminder"),
            Sound::Sms => Some("SMS"),
        };
        let audio = event.map_or_else(
            || r#"silent="true""#.into(),
            |event| format!(r#"src="ms-winsoundevent:Notification.{event}""#),
        );
        format!(
            r#"<toast activationType="protocol" launch="{link}"><visual><binding template="ToastGeneric">{texts}</binding></visual><audio {audio}/></toast>"#
        )
    }
}

fn project(task: &Task) -> &str {
    let path = task.project.as_deref().unwrap_or_default();
    let mut parts = path.rsplit(['/', '\\']);
    parts.find(|part| !part.is_empty()).unwrap_or("未知项目")
}

/// The same words as in sessions.ts.
fn headline(task: &Task) -> &'static str {
    match task.state {
        // Claude Code says so itself. For Codex it is a guess.
        Doing::Approval if task.tool == Tool::Claude => "等你批准",
        Doing::Approval => "可能在等你批准",
        Doing::Asking => "等你回答",
        Doing::Failed => "本轮失败",
        Doing::Stalled => "可能已中断",
        Doing::Finished => "本轮结束",
        Doing::Running | Doing::Interrupted | Doing::Idle => "有新状态",
    }
}

fn reason(task: &Task, now: Time) -> Option<String> {
    Some(match task.state {
        Doing::Approval if task.tool == Tool::Codex => "有一步操作迟迟没有结果".into(),
        Doing::Failed => match task.failure? {
            Failure::Quota => match task.resets {
                Some(time) => format!("额度已用完，{} 重置", moment(time, now)),
                None => "额度已用完".into(),
            },
            Failure::Context => "上下文已满".into(),
            Failure::Network => "连接失败".into(),
            Failure::Login => "需要重新登录".into(),
            Failure::Busy => "服务繁忙".into(),
            Failure::Other => return None,
        },
        Doing::Stalled => format!("{}没有新记录", span(now - task.since)),
        Doing::Finished => format!("用时 {}", elapsed(task.since - task.started?)),
        _ => return None,
    })
}

/// Why a session does not go on by itself.
pub fn trouble(task: &Task, now: Time) -> Option<String> {
    let headline = headline(task);
    match task.state {
        Doing::Failed => Some(reason(task, now).unwrap_or_else(|| headline.into())),
        Doing::Stalled => Some(format!("{headline}，{}", reason(task, now)?)),
        Doing::Interrupted => Some("本轮被中断".into()),
        _ => None,
    }
}

pub struct Notify {
    file: PathBuf,
    /// Tests write down what would be shown.
    log: Option<PathBuf>,
    settings: Mutex<Settings>,
    /// Those that are still up, by their tags, and where a click on them leads.
    shown: Mutex<HashMap<String, Option<Task>>>,
    outbox: Sender<News>,
    inbox: Mutex<Option<Receiver<News>>>,
    menu: OnceLock<Vec<CheckMenuItem<Wry>>>,
}

impl Notify {
    pub fn load(data: &Path, test: bool) -> Arc<Self> {
        let file = data.join("notify.json");
        let mut settings: Settings = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        settings.settle(Local::now());
        let (outbox, inbox) = mpsc::channel();
        Arc::new(Self {
            log: test.then(|| data.join("notices.jsonl")),
            file,
            settings: Mutex::new(settings),
            shown: Mutex::default(),
            outbox,
            inbox: Mutex::new(Some(inbox)),
            menu: OnceLock::new(),
        })
    }

    pub fn names(&self) -> bool {
        self.settings.lock().unwrap().names
    }

    /// How long somebody has to be away to get a summary.
    pub fn away(&self) -> Option<TimeDelta> {
        let minutes = self.settings.lock().unwrap().away;
        (minutes > 0).then(|| TimeDelta::minutes(minutes.into()))
    }

    /// When somebody was last at the keyboard or the mouse.
    pub fn input(&self, now: Time) -> Option<Input> {
        match &self.log {
            Some(log) => away::pretended(&log.with_file_name("idle"), now),
            None => away::input(now),
        }
    }

    /// Tests see neither windows nor other programs.
    pub fn testing(&self) -> bool {
        self.log.is_some()
    }

    /// Whether the user has the desktop app of a tool open. For tests they do,
    /// unless there is a file that says otherwise.
    pub fn is_open(&self, tool: Tool) -> bool {
        match &self.log {
            Some(log) => !log.with_file_name("closed").exists(),
            None => jump::is_open(tool),
        }
    }

    /// Those that are on this computer, but not open.
    pub fn closed(&self) -> Vec<Tool> {
        let mut tools = vec![Tool::Claude, Tool::Codex];
        tools.retain(|&tool| !self.is_open(tool) && (self.testing() || jump::linked(tool)));
        tools
    }

    /// Pass on what is new. It is shown from another thread.
    pub fn tell(&self, news: News) {
        if !news.alerts.is_empty() || !news.settled.is_empty() {
            let _ = self.outbox.send(news);
        }
    }

    /// Whoever takes it gets everything that is told.
    pub fn take_inbox(&self) -> Option<Receiver<News>> {
        self.inbox.lock().unwrap().take()
    }

    fn change(&self, edit: Edit) -> io::Result<()> {
        let mut settings = self.settings.lock().unwrap();
        let mut next = *settings;
        next.edit(edit, Local::now());
        crate::store(&self.file, &next)?;
        *settings = next;
        Ok(())
    }

    fn current(&self) -> Settings {
        let mut settings = *self.settings.lock().unwrap();
        settings.settle(Local::now());
        settings
    }

    /// Windows itself keeps them from showing.
    fn blocked(&self) -> bool {
        self.log.is_none()
            && notifier()
                .and_then(|n| n.Setting())
                .is_ok_and(|s| s != NotificationSetting::Enabled)
    }

    /// In tests, write down what would happen instead of doing it.
    pub fn note(&self, row: serde_json::Value) -> bool {
        let Some(log) = &self.log else {
            return false;
        };
        // In one piece, because a test may be reading along.
        let row = format!("{row}\n");
        let mut file = fs::OpenOptions::new().create(true).append(true).open(log);
        let noted = file.as_mut().map(|file| file.write_all(row.as_bytes()));
        assert!(
            matches!(noted, Ok(Ok(()))),
            "cannot write {}",
            log.display()
        );
        true
    }

    fn show(&self, toast: &Toast, sound: Sound) -> Result<(), Box<dyn Error>> {
        let xml = toast.xml(sound);
        let mut shown = self.shown.lock().unwrap();
        shown.insert(toast.tag.clone(), toast.task.clone());
        drop(shown);
        if self.note(json!({"tag": toast.tag, "xml": xml})) {
            return Ok(());
        }
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let item = ToastNotification::CreateToastNotification(&doc)?;
        item.SetTag(&HSTRING::from(&toast.tag))?;
        item.SetGroup(&HSTRING::from(GROUP))?;
        notifier()?.Show(&item)?;
        Ok(())
    }

    /// Where a click on one leads. Those of an earlier run are not known any more.
    pub fn clicked(&self, tag: &str) -> Option<Task> {
        self.shown.lock().unwrap().remove(tag).flatten()
    }

    /// Take one back, if it is still up.
    fn withdraw(&self, tag: &str) -> Result<(), Box<dyn Error>> {
        let up = self.shown.lock().unwrap().remove(tag).is_some();
        if !up || self.note(json!({"tag": tag})) {
            return Ok(());
        }
        let history = ToastNotificationManager::History()?;
        history.RemoveGroupedTagWithId(&tag.into(), &GROUP.into(), &SENDER.into())?;
        Ok(())
    }

    fn deliver(&self, news: News) {
        let settings = self.current();
        for id in &news.settled {
            report(self.withdraw(&tag(id)));
        }
        for alert in &news.alerts {
            let toast = Toast::of(alert);
            report(
                if settings.wants(alert) && (self.testing() || !in_view(alert)) {
                    self.show(&toast, settings.sound)
                } else {
                    // What it said before is out of date all the same.
                    self.withdraw(&toast.tag)
                },
            );
        }
    }
}

fn report(done: Result<(), impl std::fmt::Display>) {
    if let Err(e) = done {
        eprintln!("{e}");
    }
}

fn notifier() -> windows::core::Result<ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&SENDER.into())
}

/// The user is working in the app of the session, which shows what it does.
fn in_view(alert: &Alert) -> bool {
    let tool = match &alert.about {
        About::Task(task) if task.client == Client::Desktop => task.tool,
        _ => return false,
    };
    let now = Local::now();
    let here = away::input(now).is_some_and(|input| now - input.at < TimeDelta::minutes(1));
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    here && jump::image(pid).is_some_and(|path| jump::is_app(tool, &path))
}

/// Windows takes the name and the picture of a sender from the registry, and
/// what to run for its links.
fn register(icon: &Path, command: &str) -> Result<(), Box<dyn Error>> {
    if fs::read(icon).ok().as_deref() != Some(ICON) {
        fs::write(icon, ICON)?;
    }
    let icon = icon.to_string_lossy();
    let sender = format!(r"Software\Classes\AppUserModelId\{SENDER}");
    let links = format!(r"Software\Classes\{SENDER}");
    let open = format!(r"{links}\shell\open\command");
    for (key, name, value) in [
        (&sender, "DisplayName", "AgentDesk"),
        (&sender, "IconUri", icon.trim_start_matches(r"\\?\")),
        (&links, "", "URL:AgentDesk"),
        (&links, "URL Protocol", ""),
        (&open, "", command),
    ] {
        let value = HSTRING::from(value);
        let bytes = (value.len() + 1) * 2;
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        unsafe {
            let data = Some(value.as_ptr().cast());
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, data, bytes as u32).ok()?;
        }
    }
    Ok(())
}

/// Show what comes in from now on.
pub fn start(app: &AppHandle) {
    let notify = app.state::<Arc<Notify>>().inner().clone();
    let Some(inbox) = notify.take_inbox() else {
        return;
    };
    let command = app.state::<Startup>().command();
    thread::spawn(move || {
        if !notify.testing() {
            let icon = notify.file.with_file_name("agentdesk.png");
            let command = command.map_err(Into::into);
            report(command.and_then(|command| register(&icon, &command)));
            // It is not known any more what those of the last run were about.
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.ClearWithId(&SENDER.into());
            }
        }
        for news in inbox {
            notify.deliver(news);
        }
    });
}

/// The part of the tray menu that keeps notifications away for a while.
pub fn menu(app: &AppHandle) -> tauri::Result<Submenu<Wry>> {
    let notify = app.state::<Arc<Notify>>();
    let quiet = notify.current().quiet;
    let mut menu = SubmenuBuilder::new(app, "免打扰");
    let mut items = Vec::new();
    for (choice, id, text) in CHOICES {
        let item = CheckMenuItemBuilder::with_id(id, text)
            .checked(choice == quiet)
            .build(app)?;
        menu = menu.item(&item);
        items.push(item);
    }
    let _ = notify.menu.set(items);
    menu.build()
}

/// Answer a click on one of its items.
pub fn pick(app: &AppHandle, id: &str) {
    if let Some((quiet, ..)) = CHOICES.into_iter().find(|(_, item, _)| *item == id) {
        if let Err(e) = app.state::<Arc<Notify>>().change(Edit::Quiet(quiet)) {
            eprintln!("{e}");
        }
        announce(app);
    }
}

/// Bring the tray menu and both pages up to date.
fn announce(app: &AppHandle) {
    let notify = app.state::<Arc<Notify>>();
    let quiet = notify.current().quiet;
    for (item, (choice, ..)) in notify.menu.get().into_iter().flatten().zip(CHOICES) {
        let _ = item.set_checked(choice == quiet);
    }
    for name in ["main", crate::island::NAME] {
        if let Some(window) = app.get_webview_window(name) {
            let _ = window.eval("window.dispatchEvent(new Event('notify-changed'))");
        }
    }
}

/// Notice when a quiet time runs out.
pub fn tick(app: &AppHandle) {
    let notify = app.state::<Arc<Notify>>();
    let over = notify.settings.lock().unwrap().settle(Local::now());
    if over {
        announce(app);
    }
}

#[derive(Serialize)]
pub struct Status {
    #[serde(flatten)]
    settings: Settings,
    blocked: bool,
}

#[tauri::command(async)]
pub fn notify_settings(app: AppHandle, edit: Option<Edit>) -> Result<Status, String> {
    let notify = app.state::<Arc<Notify>>();
    if let Some(edit) = edit {
        notify.change(edit).map_err(|e| e.to_string())?;
        announce(&app);
    }
    Ok(Status {
        settings: notify.current(),
        blocked: notify.blocked(),
    })
}

#[tauri::command(async)]
pub fn notify_test(notify: tauri::State<'_, Arc<Notify>>) -> Result<(), String> {
    let sound = notify.current().sound;
    let shown = notify.show(&Toast::test(), sound);
    shown.map_err(|e| e.to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use agentdesk_ledger::{
        Tool,
        live::{Client, Failure, State, Task},
        quota::Left,
    };
    use chrono::TimeZone;
    use serde_json::Value;

    fn at(day: u32, hour: u32, minute: u32) -> Time {
        let time = Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
        time.unwrap()
    }

    pub fn task(state: State) -> Task {
        Task {
            tool: Tool::Codex,
            id: Some("0199-ab".into()),
            client: Client::Desktop,
            project: Some(r"D:\work\desk".into()),
            opened: Some(at(15, 9, 5)),
            name: None,
            log: None,
            pid: None,
            state,
            since: at(15, 14, 0),
            started: Some(at(15, 13, 48)),
            seen: at(15, 14, 0),
            failure: None,
            resets: None,
            steps: Vec::new(),
            act: None,
            changed: 0,
            models: Vec::new(),
        }
    }

    #[test]
    fn the_other_app_hears_why_a_session_stopped() {
        let now = at(15, 14, 37);
        let says = |task: Task| trouble(&task, now);
        let failed = |failure, resets| Task {
            failure,
            resets,
            ..task(State::Failed)
        };
        let quota = failed(Some(Failure::Quota), Some(at(16, 9, 30)));
        let words = "额度已用完，12 月 16 日 09:30 重置";
        assert_eq!(says(quota).as_deref(), Some(words));
        for unknown in [None, Some(Failure::Other)] {
            assert_eq!(says(failed(unknown, None)).as_deref(), Some("本轮失败"));
        }
        for (minutes, silent) in [
            (37, "37 分钟"),
            (60, "1 小时"),
            (20 * 60 + 12, "20 小时 12 分钟"),
            (48 * 60 + 5, "2 天"),
            (75 * 60, "3 天 3 小时"),
        ] {
            let stalled = Task {
                since: now - TimeDelta::minutes(minutes),
                ..task(State::Stalled)
            };
            let words = format!("可能已中断，{silent}没有新记录");
            assert_eq!(says(stalled), Some(words));
        }
        let words = "本轮被中断";
        assert_eq!(says(task(State::Interrupted)).as_deref(), Some(words));
        for state in [State::Running, State::Asking, State::Finished] {
            assert_eq!(says(task(state)), None);
        }
    }

    fn alert(task: Task) -> Alert {
        Alert {
            at: at(15, 14, 0),
            about: About::Task(Box::new(task)),
        }
    }

    fn low(tool: Tool, minutes: u64, left: f64, resets: Option<Time>) -> Alert {
        let window = Left {
            minutes,
            left: Some(left),
            resets,
            // As it is known: Codex says so, for Claude it is worked out.
            estimated: tool == Tool::Claude && resets.is_some(),
        };
        Alert {
            at: at(15, 14, 0),
            about: About::Quota(Low { tool, window }),
        }
    }

    fn quota(minutes: u64, left: f64, resets: Time) -> Alert {
        low(Tool::Codex, minutes, left, Some(resets))
    }

    /// What Windows will read from it: the texts, and which one a click is about.
    fn read(alert: &Alert) -> (Vec<String>, String) {
        let xml = Toast::of(alert).xml(Sound::Mail);
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(&xml)).unwrap();
        let texts = doc.GetElementsByTagName(&"text".into()).unwrap();
        let texts = (0..texts.Length().unwrap())
            .map(|i| texts.Item(i).unwrap().InnerText().unwrap().to_string())
            .collect();
        let root = doc.DocumentElement().unwrap();
        let audio = doc.GetElementsByTagName(&"audio".into()).unwrap();
        let src = audio.Item(0).unwrap().Attributes().unwrap();
        let src = src.GetNamedItem(&"src".into()).unwrap();
        assert_eq!(
            src.InnerText().unwrap(),
            "ms-winsoundevent:Notification.Mail"
        );
        let says = |name: &str| root.GetAttribute(&name.into()).unwrap().to_string();
        assert_eq!(says("activationType"), "protocol");
        let link = says("launch");
        let ours = link
            .strip_prefix(SENDER)
            .is_some_and(|l| l.starts_with(':'));
        assert!(ours && !xml.contains("codex:"), "{xml}");
        (texts, from_link(&link))
    }

    #[test]
    fn settings_survive_a_restart_and_a_damaged_file() {
        let data = tempfile::tempdir().unwrap();
        let load = || *Notify::load(data.path(), true).settings.lock().unwrap();
        let first = load();
        assert_eq!(first, Settings::default());
        assert!(first.enabled && first.attention && first.finished && first.quota);
        assert_eq!((first.sound, first.quiet), (Sound::Default, Quiet::Off));
        assert!(!first.names, "names tell what a conversation is about");
        assert_eq!(first.away, 10);

        let notify = Notify::load(data.path(), true);
        notify.change(Edit::Sound(Sound::Mail)).unwrap();
        notify.change(Edit::Names(true)).unwrap();
        assert!(notify.names());
        assert_eq!((load().sound, load().names), (Sound::Mail, true));
        assert_eq!(notify.away(), Some(TimeDelta::minutes(10)));
        notify.change(Edit::Away(0)).unwrap();
        assert_eq!((notify.away(), load().away), (None, 0));

        let file = data.path().join("notify.json");
        fs::write(&file, r#"{"finished":false}"#).unwrap();
        assert!(!load().finished && load().enabled);
        fs::write(&file, r#"{"finis"#).unwrap();
        assert_eq!(load(), Settings::default());
    }

    #[test]
    fn quiet_ends_by_itself() {
        let mut settings = Settings::default();
        settings.edit(Edit::Quiet(Quiet::Hour), at(15, 23, 30));
        assert_eq!(settings.until, Some(at(16, 0, 30)));
        assert!(!settings.settle(at(16, 0, 29)));
        assert_eq!(settings.quiet, Quiet::Hour);
        assert!(settings.settle(at(16, 0, 30)));
        assert_eq!((settings.quiet, settings.until), (Quiet::Off, None));

        settings.edit(Edit::Quiet(Quiet::Morning), at(15, 23, 30));
        assert_eq!(settings.until, Some(at(16, 8, 0)));
        settings.edit(Edit::Quiet(Quiet::Always), at(15, 23, 30));
        assert_eq!(settings.until, None);
        assert!(!settings.settle(at(31, 0, 0)));

        // One that ran out while the app was closed.
        let data = tempfile::tempdir().unwrap();
        let old = r#"{"quiet":"hour","until":"2020-01-01T08:00:00+08:00"}"#;
        fs::write(data.path().join("notify.json"), old).unwrap();
        let notify = Notify::load(data.path(), true);
        assert_eq!(notify.settings.lock().unwrap().quiet, Quiet::Off);
    }

    #[test]
    fn each_kind_has_its_own_switch_and_quiet_mutes_all() {
        let kinds = [
            alert(task(State::Approval)),
            alert(task(State::Asking)),
            alert(task(State::Failed)),
            alert(task(State::Stalled)),
            alert(task(State::Finished)),
            quota(300, 20., at(15, 15, 0)),
        ];
        let wants = |edits: Vec<Edit>| {
            let mut settings = Settings::default();
            for edit in edits {
                settings.edit(edit, at(15, 14, 0));
            }
            kinds.each_ref().map(|a| settings.wants(a))
        };
        assert_eq!(wants(vec![]), [true; 6]);
        let no_attention = [false, false, false, false, true, true];
        assert_eq!(wants(vec![Edit::Attention(false)]), no_attention);
        let not_finished = [true, true, true, true, false, true];
        assert_eq!(wants(vec![Edit::Finished(false)]), not_finished);
        let no_quota = [true, true, true, true, true, false];
        assert_eq!(wants(vec![Edit::Quota(false)]), no_quota);
        assert_eq!(wants(vec![Edit::Enabled(false)]), [false; 6]);
        assert_eq!(wants(vec![Edit::Quiet(Quiet::Hour)]), [false; 6]);
    }

    #[test]
    fn a_toast_says_which_session_and_what_happened() {
        let say = |task: Task| read(&alert(task)).0;
        assert_eq!(
            say(task(State::Asking)),
            ["desk · 等你回答", "Codex · 09:05 开始的会话"]
        );
        assert_eq!(
            say(Task {
                name: Some("修复登录".into()),
                opened: Some(at(14, 9, 5)),
                failure: Some(Failure::Quota),
                ..task(State::Failed)
            }),
            ["desk · 本轮失败", "Codex · 修复登录", "额度已用完"]
        );
        assert_eq!(
            say(Task {
                opened: Some(at(14, 9, 5)),
                ..task(State::Finished)
            }),
            [
                "desk · 本轮结束",
                "Codex · 12 月 14 日 09:05 开始的会话",
                "用时 12:00"
            ]
        );
        assert_eq!(
            say(task(State::Approval)),
            [
                "desk · 可能在等你批准",
                "Codex · 09:05 开始的会话",
                "有一步操作迟迟没有结果"
            ]
        );
        let unknown = Task {
            opened: None,
            ..task(State::Asking)
        };
        assert_eq!(say(unknown), ["desk · 等你回答", "Codex"]);
        assert_eq!(
            read(&quota(300, 20.4, at(15, 15, 0))).0,
            ["Codex 5 小时额度只剩 20%", "15:00 重置"]
        );
        assert_eq!(
            read(&quota(10080, 3., at(18, 9, 0))).0,
            ["Codex 7 天额度只剩 3%", "12 月 18 日 09:00 重置"]
        );
    }

    #[test]
    fn a_low_quota_says_whose_it_is() {
        let claude = |resets| low(Tool::Claude, 300, 18.9, resets);
        let title = "Claude 5 小时额度只剩 18%";
        let known = claude(Some(at(15, 19, 10)));
        assert_eq!(read(&known).0, [title, "约 19:10 重置"]);
        // Nothing is said about what is not known.
        assert_eq!(read(&claude(None)).0, [title]);
        // One of them must not take the place of the other.
        let both = [quota(300, 18., at(15, 15, 0)), known];
        let tags = both.map(|alert| Toast::of(&alert).tag);
        assert_eq!(tags, ["quota-codex", "quota-claude"]);
    }

    #[test]
    fn claude_says_for_sure_that_it_waits_and_when_a_limit_ends() {
        let claude = |state| Task {
            tool: Tool::Claude,
            ..task(state)
        };
        assert_eq!(
            read(&alert(claude(State::Approval))).0,
            ["desk · 等你批准", "Claude Code · 09:05 开始的会话"]
        );
        let limit = |resets| {
            let failed = Task {
                failure: Some(Failure::Quota),
                resets,
                ..claude(State::Failed)
            };
            read(&alert(failed)).0[2].clone()
        };
        assert_eq!(limit(None), "额度已用完");
        assert_eq!(limit(Some(at(15, 15, 30))), "额度已用完，15:30 重置");
        let later = limit(Some(at(18, 9, 0)));
        assert_eq!(later, "额度已用完，12 月 18 日 09:00 重置");
    }

    #[test]
    fn odd_text_from_a_log_does_not_break_a_toast() {
        let odd = Task {
            project: Some("D:/work/a<b>&\"c\"\u{1}\u{ffff}".into()),
            name: Some("</text><audio/>]]>".into()),
            ..task(State::Asking)
        };
        let (texts, tag) = read(&alert(odd.clone()));
        assert_eq!(texts[0], "a<b>&\"c\" · 等你回答");
        assert_eq!(texts[1], "Codex · </text><audio/>]]>");
        assert_eq!(tag, "0199-ab");
        for link in ["", "0199-ab", ":", "dev.agentdesk.desktop:\"<&>"] {
            assert_eq!(from_link(link), "", "{link}");
        }
        for (id, tag) in [("../x", "x"), ("a\" b", "ab"), ("<a&b>", "ab")] {
            let id = Some(id.to_owned());
            assert_eq!(read(&alert(Task { id, ..odd.clone() })).1, tag);
        }
    }

    #[test]
    fn a_click_leads_to_its_session_once() {
        let data = tempfile::tempdir().unwrap();
        let notify = Notify::load(data.path(), true);
        let up = || {
            let mut up: Vec<_> = notify.shown.lock().unwrap().keys().cloned().collect();
            up.sort();
            up
        };
        let alerts = vec![alert(task(State::Asking)), quota(300, 20., at(15, 15, 0))];
        let settled = Vec::new();
        notify.deliver(News { alerts, settled });
        notify.show(&Toast::test(), Sound::Off).unwrap();
        assert_eq!(up(), ["0199-ab", "quota-codex", "test"]);
        let leads = |tag| notify.clicked(tag).and_then(|task| task.id);
        assert_eq!(leads("0199-ab").as_deref(), Some("0199-ab"));
        for other in ["0199-ab", "unknown", "", "test"] {
            assert_eq!(leads(other), None, "{other}");
        }
        assert_eq!(up(), ["quota-codex"]);
    }

    #[test]
    fn a_session_has_one_toast_and_it_leaves_once_out_of_date() {
        let data = tempfile::tempdir().unwrap();
        let notify = Notify::load(data.path(), true);
        let deliver = |alerts: Vec<Alert>, settled: &[&str]| {
            notify.deliver(News {
                alerts,
                settled: settled.iter().map(|id| id.to_string()).collect(),
            });
            let log = fs::read_to_string(data.path().join("notices.jsonl"));
            let rows: Vec<Value> = log
                .unwrap_or_default()
                .lines()
                .map(|row| serde_json::from_str(row).unwrap())
                .collect();
            let shown = |row: &Value| (row["tag"].clone(), row["xml"].is_string());
            rows.iter().map(shown).collect::<Vec<_>>()
        };
        // Nobody heard of these, so there is nothing to take back.
        assert_eq!(deliver(vec![], &["0199-ab", "b"]), []);
        let (tag, asking) = (json!("0199-ab"), alert(task(State::Asking)));
        let one = [(tag.clone(), true)];
        assert_eq!(deliver(vec![asking.clone()], &[]), one);
        let gone = [(tag.clone(), true), (tag, false)];
        assert_eq!(deliver(vec![], &["0199-ab", "b"]), gone);
        assert_eq!(deliver(vec![], &["0199-ab"]), gone);
        notify.change(Edit::Quiet(Quiet::Always)).unwrap();
        assert_eq!(deliver(vec![asking], &[]), gone);
    }

    /// Has to be started from a terminal window. Some apps give the programs
    /// they start a registry of their own, where Windows does not look.
    #[test]
    #[ignore = "shows a notification on this computer"]
    fn windows_shows_a_toast_keeps_it_and_takes_it_back() {
        let data = tempfile::tempdir().unwrap();
        let notify = Notify::load(data.path(), false);
        register(&data.path().join("agentdesk.png"), "").unwrap();
        let kept = || {
            thread::sleep(std::time::Duration::from_secs(1));
            let history = ToastNotificationManager::History().unwrap();
            let list = history.GetHistoryWithId(&SENDER.into()).unwrap();
            let tags = list.into_iter().map(|t| t.Tag().unwrap().to_string());
            tags.collect::<Vec<_>>()
        };
        let shown = notify.show(&Toast::test(), Sound::Default);
        let first = kept();
        let again = notify.show(&Toast::test(), Sound::Off);
        let replaced = kept();
        let blocked = notify.blocked();
        thread::sleep(std::time::Duration::from_secs(8));
        let later = kept();
        let taken = notify.withdraw("test");
        let gone = kept();
        for place in ["", r"AppUserModelId\"] {
            let key = format!(r"HKCU\Software\Classes\{place}{SENDER}");
            let _ = std::process::Command::new("reg")
                .args(["delete", &key, "/f"])
                .output();
        }
        println!("{shown:?} {first:?} {again:?} {replaced:?} {later:?} {taken:?} {gone:?}");
        assert!(shown.is_ok() && again.is_ok() && taken.is_ok() && !blocked);
        assert_eq!([first, replaced, later], [["test"]; 3]);
        assert!(gone.is_empty());
    }
}

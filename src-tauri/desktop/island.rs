//! The floating island: one line above other windows that opens into a card.
//! Its window is see-through and never changes size. The page draws and
//! animates inside it, and clicks beside the drawn shape reach what is behind.
use crate::notify::Notify;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, sleep},
    time::Duration,
};
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
    ipc::Channel,
    menu::{CheckMenuItem, CheckMenuItemBuilder},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        CreateRectRgn, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        SetWindowRgn,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        Shell::{
            QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
            SHQueryUserNotificationState,
        },
        WindowsAndMessaging::{
            GWL_EXSTYLE, GetCursorPos, GetSystemMetrics, GetWindowLongW, HWND_TOPMOST,
            IsWindowVisible, SM_SWAPBUTTON, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongW, SetWindowPos, WS_EX_APPWINDOW,
            WS_EX_TOOLWINDOW,
        },
    },
};

/// Label of the window and id of its tray item.
pub const NAME: &str = "island";
/// Size of the window in CSS pixels, as in Island.tsx. Wide enough to open the
/// card of a strip in a corner of the screen.
const WIDTH: f64 = 800.;
const HEIGHT: f64 = 600.;
/// Height of the closed strip, as in island.css.
const STRIP: f64 = 30.;

/// Middle of the strip and its top edge, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Spot {
    x: i32,
    y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    shown: bool,
    show_idle: bool,
    notice_seconds: u8,
    size: Size,
    opacity: u8,
    /// Where it was dragged to. Until then it is in the top middle of the main screen.
    spot: Option<Spot>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shown: true,
            show_idle: true,
            notice_seconds: 5,
            size: Size::Normal,
            opacity: 100,
            spot: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Size {
    Compact,
    Normal,
    Large,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    Shown(bool),
    ShowIdle(bool),
    NoticeSeconds(u8),
    Size(Size),
    Opacity(u8),
    Center,
    Reset,
}

impl Settings {
    fn valid(&self) -> bool {
        matches!(self.notice_seconds, 0 | 3 | 5 | 10 | 15)
            && matches!(self.opacity, 70 | 80 | 90 | 100)
    }

    fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Shown(value) => self.shown = value,
            Edit::ShowIdle(value) => self.show_idle = value,
            Edit::NoticeSeconds(value) => self.notice_seconds = value,
            Edit::Size(value) => self.size = value,
            Edit::Opacity(value) => self.opacity = value,
            Edit::Center => self.spot = None,
            Edit::Reset => *self = Self::default(),
        }
    }
}

/// A screen without its taskbar, which would cover the strip. In physical
/// pixels, and how many of them make a CSS pixel.
struct Screen {
    area: RECT,
    scale: f64,
}

impl Screen {
    /// The one at a point, or else the nearest. The main screen starts at 0, 0.
    fn at(x: i32, y: i32) -> Self {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut same) = (96, 96);
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        }
        Self {
            area: info.rcWork,
            scale: f64::from(dpi) / 96.,
        }
    }

    fn px(&self, css: f64) -> i32 {
        (css * self.scale).round() as i32
    }

    /// Keep the strip on the screen. The top edge holds on to it.
    fn hold(&self, spot: Spot, half: i32) -> Spot {
        let area = self.area;
        // clamp() would panic if the screen has just gone.
        let y = spot.y.min(area.bottom - self.px(STRIP)).max(area.top);
        Spot {
            x: spot.x.min(area.right - half).max(area.left + half),
            y: if y - area.top < self.px(12.) {
                area.top
            } else {
                y
            },
        }
    }

    /// The card opens upwards from the lower half.
    fn upwards(&self, spot: Spot) -> bool {
        spot.y + self.px(STRIP) / 2 > (self.area.top + self.area.bottom) / 2
    }

    /// Top left of the window that puts the strip there.
    fn corner(&self, spot: Spot, up: bool) -> (i32, i32) {
        let y = if up {
            spot.y + self.px(STRIP) - self.px(HEIGHT)
        } else {
            spot.y
        };
        (spot.x - self.px(WIDTH) / 2, y)
    }

    /// How far the card can open before it leaves the screen, in CSS pixels.
    fn room(&self, spot: Spot, up: bool) -> f64 {
        let room = if up {
            spot.y + self.px(STRIP) - self.area.top
        } else {
            self.area.bottom - spot.y
        };
        f64::from(room) / self.scale
    }
}

pub struct Island {
    profile: PathBuf,
    file: PathBuf,
    settings: Mutex<Settings>,
    switch: OnceLock<CheckMenuItem<Wry>>,
    /// Until it has a shape the whole window would catch clicks.
    shaped: AtomicBool,
    idle: AtomicBool,
    applying: Mutex<()>,
}

impl Island {
    pub fn load(data: &Path) -> Self {
        let file = data.join("island.json");
        let settings = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .filter(Settings::valid)
            .unwrap_or_default();
        Self {
            profile: data.join("webview"),
            file,
            settings: Mutex::new(settings),
            switch: OnceLock::new(),
            shaped: AtomicBool::new(false),
            idle: AtomicBool::new(true),
            applying: Mutex::new(()),
        }
    }

    pub fn shown(&self) -> bool {
        self.settings.lock().unwrap().shown
    }

    fn change(&self, edit: impl FnOnce(&mut Settings)) -> io::Result<()> {
        let mut settings = self.settings.lock().unwrap();
        let mut next = *settings;
        edit(&mut next);
        if !next.valid() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "灵动岛设置超出范围",
            ));
        }
        crate::store(&self.file, &next)?;
        *settings = next;
        Ok(())
    }

    /// The screen the strip belongs on, and where.
    fn locate(&self) -> (Screen, Spot) {
        if let Some(spot) = self.settings.lock().unwrap().spot {
            let screen = Screen::at(spot.x, spot.y);
            let spot = screen.hold(spot, screen.px(30.));
            return (screen, spot);
        }
        let main = Screen::at(0, 0);
        let spot = Spot {
            x: (main.area.left + main.area.right) / 2,
            y: main.area.top,
        };
        (main, spot)
    }
}

/// The tray item that turns the island on and off.
pub fn switch(app: &AppHandle) -> tauri::Result<CheckMenuItem<Wry>> {
    let island = app.state::<Island>();
    let item = CheckMenuItemBuilder::with_id(NAME, "显示灵动岛")
        .checked(island.shown())
        .build(app)?;
    let _ = island.switch.set(item.clone());
    Ok(item)
}

/// Make the window. It stays hidden until `update` finds it ready.
fn open(app: &AppHandle) -> tauri::Result<()> {
    let island = app.state::<Island>();
    island.shaped.store(false, Relaxed);
    island.idle.store(true, Relaxed);
    let window = WebviewWindowBuilder::new(app, NAME, WebviewUrl::App("island.html".into()))
        .title("AgentDesk 灵动岛")
        .data_directory(island.profile.clone())
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .transparent(true)
        .no_redirection_bitmap(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()?;
    // Keeps it out of Alt+Tab.
    let hwnd = window.hwnd()?;
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let style = style & !WS_EX_APPWINDOW.0 | WS_EX_TOOLWINDOW.0;
        SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
    }
    Ok(())
}

/// Turn it on or off for good.
pub fn show(app: &AppHandle, shown: bool) {
    if let Err(e) = save(app, Edit::Shown(shown)) {
        eprintln!("{e}");
    }
}

fn save(app: &AppHandle, edit: Edit) -> Result<(), String> {
    let island = app.state::<Island>();
    let was_shown = island.shown();
    let saved = island.change(|s| s.edit(edit));
    let shown = island.shown();
    if let Some(switch) = island.switch.get() {
        let _ = switch.set_checked(shown);
    }
    if shown != was_shown {
        apply(app);
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.eval("window.dispatchEvent(new Event('island-changed'))");
    }
    saved.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn island_settings(app: AppHandle, edit: Option<Edit>) -> Result<Settings, String> {
    if let Some(edit) = edit {
        save(&app, edit)?;
    }
    Ok(*app.state::<Island>().settings.lock().unwrap())
}

/// Make the window if it is on. Off leaves none behind.
pub fn apply(app: &AppHandle) {
    let app = app.clone();
    // A web view made inside an event handler would wait for that handler forever.
    thread::spawn(move || {
        let island = app.state::<Island>();
        let _lock = island.applying.lock().unwrap();
        let shown = island.shown();
        let done = match app.get_webview_window(NAME) {
            None if shown => open(&app),
            Some(window) if !shown => window.destroy(),
            _ => Ok(()),
        };
        if let Err(e) = done {
            eprintln!("{e}");
        }
    });
}

/// Show it once it is ready, and step aside for full-screen apps.
/// The window library's own show() would take the typing away from other windows.
pub fn update(app: &AppHandle) {
    let window = app.get_webview_window(NAME);
    let Some(hwnd) = window.and_then(|w| w.hwnd().ok()) else {
        return;
    };
    let island = app.state::<Island>();
    let prefs = *island.settings.lock().unwrap();
    let show = prefs.shown
        && island.shaped.load(Relaxed)
        && (prefs.show_idle
            || !island.idle.load(Relaxed)
            || app.state::<crate::app::Desk>().busy())
        && !full_screen();
    unsafe {
        if IsWindowVisible(hwnd).as_bool() != show {
            let change = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            let flags = change | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }
}

fn full_screen() -> bool {
    let state = unsafe { SHQueryUserNotificationState() };
    [
        QUNS_BUSY,
        QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    ]
    .iter()
    .any(|s| state.as_ref() == Ok(s))
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    point
}

fn put(hwnd: HWND, (x, y): (i32, i32)) {
    unsafe {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, flags);
    }
}

/// What the page needs to know to open the card on the screen.
#[derive(Serialize)]
pub struct Place {
    settings: Settings,
    /// Held by the top edge of the screen.
    docked: bool,
    up: bool,
    /// Room on both sides of the middle of the strip, in CSS pixels.
    left: f64,
    right: f64,
    /// Room for the card.
    room: f64,
    /// Whether anybody can see it. Tests keep it hidden and look all the same.
    visible: bool,
}

/// Put the window where the strip belongs. The page asks once a second, so a
/// new resolution or a lost screen sorts itself out.
#[tauri::command]
pub fn island_place(
    window: WebviewWindow,
    island: State<'_, Island>,
    notify: State<'_, Arc<Notify>>,
    idle: bool,
) -> Result<Place, String> {
    island.idle.store(idle, Relaxed);
    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    let (screen, spot) = island.locate();
    let up = screen.upwards(spot);
    put(hwnd, screen.corner(spot, up));
    Ok(Place {
        settings: *island.settings.lock().unwrap(),
        docked: spot.y == screen.area.top,
        up,
        left: f64::from(spot.x - screen.area.left) / screen.scale,
        right: f64::from(screen.area.right - spot.x) / screen.scale,
        room: screen.room(spot, up),
        visible: notify.testing() || unsafe { IsWindowVisible(hwnd) }.as_bool(),
    })
}

/// Clicks outside this part of the window go through it. In CSS pixels.
#[tauri::command]
pub fn island_shape(
    window: WebviewWindow,
    island: State<'_, Island>,
    rect: [f64; 4],
) -> Result<(), String> {
    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let [x, y, width, height] = rect.map(|n| n * scale);
    let cut = unsafe {
        let region = CreateRectRgn(
            x.floor() as i32,
            y.floor() as i32,
            (x + width).ceil() as i32,
            (y + height).ceil() as i32,
        );
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(region), true)
    };
    if cut == 0 {
        return Err("无法设置灵动岛的点击区域".into());
    }
    island.shaped.store(true, Relaxed);
    Ok(())
}

#[derive(Serialize)]
pub struct Drag {
    /// False for a plain click.
    moved: bool,
    /// The card now has to open the other way.
    flips: bool,
}

/// Follow the pointer until the button is up. The page hears when the strip
/// reaches or leaves the top edge.
#[tauri::command]
pub async fn island_drag(
    app: AppHandle,
    width: f64,
    docked: Channel<bool>,
) -> Result<Drag, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let island = app.state::<Island>();
        let window = app.get_webview_window(NAME).ok_or("灵动岛已关闭")?;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        let (screen, from) = island.locate();
        let up = screen.upwards(from);
        // Windows reports the buttons themselves, also when they are swapped.
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let button = if swapped { VK_RBUTTON } else { VK_LBUTTON };
        // Nobody drags what is not on the screen. The checks press it there,
        // and meanwhile the real button can be down for something else.
        let seen = window.is_visible().unwrap_or(true);
        let grip = cursor();
        let (mut spot, mut moved, mut top) = (from, false, None);
        while seen && unsafe { GetAsyncKeyState(i32::from(button.0)) } < 0 {
            let p = cursor();
            let (dx, dy) = (p.x - grip.x, p.y - grip.y);
            moved |= dx.abs().max(dy.abs()) > screen.px(4.);
            if moved {
                let screen = Screen::at(p.x, p.y);
                let next = Spot {
                    x: from.x + dx,
                    y: from.y + dy,
                };
                let next = screen.hold(next, screen.px(width) / 2);
                if next != spot {
                    put(hwnd, screen.corner(next, up));
                    spot = next;
                }
                let held = spot.y == screen.area.top;
                if top.replace(held) != Some(held) {
                    let _ = docked.send(held);
                }
            }
            sleep(Duration::from_millis(6));
        }
        if moved {
            island
                .change(|s| s.spot = Some(spot))
                .map_err(|e| e.to_string())?;
        }
        Ok(Drag {
            moved,
            flips: Screen::at(spot.x, spot.y).upwards(spot) != up,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Bring up the main window.
#[tauri::command]
pub fn island_open(app: AppHandle) {
    crate::restore(&app);
}

#[tauri::command]
pub fn island_hide(app: AppHandle) {
    show(&app, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: i32, top: i32, right: i32, bottom: i32, scale: f64) -> Screen {
        let area = RECT {
            left,
            top,
            right,
            bottom,
        };
        Screen { area, scale }
    }
    fn spot(x: i32, y: i32) -> Spot {
        Spot { x, y }
    }

    #[test]
    fn settings_survive_a_restart_and_a_damaged_file() {
        let data = tempfile::tempdir().unwrap();
        let load = || Island::load(data.path()).settings.into_inner().unwrap();
        assert_eq!(load(), Settings::default());
        assert!(load().shown && load().spot.is_none());

        let island = Island::load(data.path());
        island.change(|s| s.spot = Some(spot(300, 0))).unwrap();
        island.change(|s| s.shown = false).unwrap();
        let kept = load();
        assert_eq!((kept.shown, kept.spot), (false, Some(spot(300, 0))));

        let file = data.path().join("island.json");
        fs::write(&file, r#"{"shown":false}"#).unwrap();
        assert_eq!((load().shown, load().spot), (false, None));
        fs::write(&file, r#"{"sho"#).unwrap();
        assert_eq!(load(), Settings::default());
    }

    #[test]
    fn preferences_keep_legacy_position_and_reject_invalid_edits() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("island.json");
        fs::write(&file, r#"{"shown":false,"spot":{"x":120,"y":80}}"#).unwrap();
        let island = Island::load(data.path());
        let change = |edit| island.change(|s| s.edit(edit));
        change(Edit::ShowIdle(false)).unwrap();
        change(Edit::Size(Size::Compact)).unwrap();
        change(Edit::NoticeSeconds(10)).unwrap();
        assert!(change(Edit::Opacity(1)).is_err());
        let saved = Island::load(data.path()).settings.into_inner().unwrap();
        assert_eq!(
            saved,
            Settings {
                shown: false,
                show_idle: false,
                size: Size::Compact,
                notice_seconds: 10,
                opacity: 100,
                spot: Some(spot(120, 80))
            }
        );
        change(Edit::Center).unwrap();
        assert!(island.settings.lock().unwrap().spot.is_none());
        change(Edit::Reset).unwrap();
        assert_eq!(
            Island::load(data.path()).settings.into_inner().unwrap(),
            Settings::default()
        );
        fs::create_dir(file.with_extension("json.tmp")).unwrap();
        assert!(change(Edit::Shown(false)).is_err());
        assert!(island.shown());
    }

    #[test]
    fn the_strip_stays_on_the_screen_and_sticks_to_the_top() {
        let main = screen(0, 0, 2560, 1600, 1.5);
        assert_eq!(main.hold(spot(9999, 17), 100), spot(2460, 0));
        assert_eq!(main.hold(spot(1280, 18), 100), spot(1280, 18));
        assert_eq!(main.hold(spot(-50, 9999), 100), spot(100, 1555));
        let left = screen(-1920, 200, 0, 1280, 1.);
        assert_eq!(left.hold(spot(500, 0), 60), spot(-60, 200));
        assert_eq!(left.hold(spot(-3000, 212), 60), spot(-1860, 212));
        // Windows can lose a screen between two questions about it.
        screen(0, 0, 0, 0, 1.).hold(spot(1280, 0), 100);
    }

    #[test]
    fn the_card_opens_upwards_from_the_lower_half() {
        for (scale, height, strip) in [(1., 600, 30), (1.25, 750, 38), (1.5, 900, 45)] {
            let main = screen(0, 0, 2560, 1600, scale);
            let half = main.px(WIDTH) / 2;
            let high = spot(700, 90);
            assert!(!main.upwards(high));
            assert_eq!(main.corner(high, false), (700 - half, 90));
            let low = spot(700, 1400);
            assert!(main.upwards(low));
            let (x, y) = main.corner(low, true);
            assert_eq!((x, y + height), (700 - half, 1400 + strip));
        }
    }

    #[test]
    fn the_card_ends_where_the_screen_does() {
        let small = screen(0, 100, 1920, 1000, 1.5);
        assert_eq!(small.room(spot(700, 100), false), 600.);
        assert_eq!(small.room(spot(700, 400), false), 400.);
        assert_eq!(small.room(spot(700, 655), true), 400.);
    }
}

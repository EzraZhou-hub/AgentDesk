#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod away;
mod handover;
mod island;
mod jump;
mod notify;
mod picker;
mod startup;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tauri::{
    Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

/// The main window waits for its page, so that nobody sees it empty.
struct Opening {
    /// Nobody asked for the window, so it stays in the tray.
    background: bool,
    /// Tests stay out of sight, and ask for the animation with a file in here.
    test_dir: Option<PathBuf>,
    /// The page has answered, or taken too long.
    done: AtomicBool,
}

impl Opening {
    /// Whether this was the moment to show the window.
    fn show(&self, window: &tauri::WebviewWindow) -> bool {
        if self.done.swap(true, Relaxed) || self.background || self.test_dir.is_some() {
            return false;
        }
        let shown = window.show().is_ok();
        let _ = window.set_focus();
        shown
    }
}

/// The page is ready to be seen. Tells it whether to play the animation.
#[tauri::command]
fn opening(window: tauri::WebviewWindow, opening: tauri::State<'_, Opening>, dark: bool) -> bool {
    use tauri::window::Color;

    // What shows until the first picture is there has the color of the page.
    let _ = window.set_background_color(Some(if dark {
        Color(0, 0, 0, 255)
    } else {
        Color(242, 242, 247, 255)
    }));
    let shown = opening.show(&window);
    match &opening.test_dir {
        Some(dir) => dir.join("opening").exists(),
        None => shown,
    }
}

fn restore(app: &tauri::AppHandle) {
    // Tests stay out of sight.
    if app
        .state::<Arc<notify::Notify>>()
        .note(serde_json::json!({"open": "main"}))
    {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Go where a click on a notification leads, or else to the main window.
fn answer(app: &tauri::AppHandle, tag: &str) {
    match app.state::<Arc<notify::Notify>>().clicked(tag) {
        Some(task) => drop(jump::follow(app, &task, true)),
        None => restore(app),
    }
}

/// Replace a settings file at once, so that no crash leaves half of it.
fn store(file: &Path, settings: &impl serde::Serialize) -> io::Result<()> {
    let temp = file.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec(settings)?)?;
    fs::rename(temp, file)
}

/// Take the data folder until the app quits. Another copy would put a second
/// island on top of the first, so it asks the running one to show itself, or
/// passes on which notification was clicked.
fn claim(data: &Path, background: bool, clicked: &str) -> io::Result<Option<fs::File>> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join("app.lock"))?;
    let signal = data.join("show");
    if let Err(e) = lock.try_lock() {
        if let fs::TryLockError::Error(e) = e {
            return Err(e);
        }
        if background {
            return Ok(None);
        }
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        // In one piece, because the other one may be looking.
        let temp = data.join("show.tmp");
        fs::write(&temp, clicked)?;
        fs::rename(temp, signal)?;
        return Ok(None);
    }
    // One that came while the last copy was quitting.
    let _ = fs::remove_file(signal);
    Ok(Some(lock))
}

/// What another copy has passed on since the last look.
fn asked(data: &Path) -> Option<String> {
    let signal = data.join("show");
    let clicked = fs::read_to_string(&signal).ok()?;
    fs::remove_file(signal).ok()?;
    Some(clicked)
}

fn install_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

    // Use the flat artwork at the taskbar's native size to keep the two bars distinct.
    let icon = match unsafe { GetSystemMetrics(SM_CXSMICON) } {
        16 => tauri::include_image!("icons/tray-16.png"),
        20 => tauri::include_image!("icons/tray-20.png"),
        24 => tauri::include_image!("icons/tray-24.png"),
        _ => tauri::include_image!("icons/tray-32.png"),
    };
    let menu = MenuBuilder::new(app)
        .text("open", "打开 AgentDesk")
        .item(&island::switch(app.handle())?)
        .item(&notify::menu(app.handle())?)
        .text("settings", "设置…")
        .separator()
        .text("quit", "退出 AgentDesk")
        .build()?;
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("AgentDesk · 单击打开，右键退出")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => restore(app),
            "settings" => {
                restore(app);
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.eval("window.dispatchEvent(new Event('open-settings'))");
                }
            }
            island::NAME => island::show(app, !app.state::<island::Island>().shown()),
            "quit" => app.exit(0),
            id => notify::pick(app, id),
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                restore(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        #[cfg(windows)]
        if !env::args_os().any(|arg| arg == "--smoke-test" || arg == "--ui-test") {
            use windows::{
                Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW},
                core::{HSTRING, w},
            };
            let message = HSTRING::from(format!(
                "启动失败。请检查数据目录是否存在且可写，并确认已安装 WebView2 Runtime。\n\n{e}"
            ));
            unsafe {
                let _ = MessageBoxW(None, &message, w!("AgentDesk"), MB_ICONERROR);
            }
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let mut data = None;
    let mut smoke = false;
    let mut skip_scan = false;
    let mut ui_test = false;
    let mut background = false;
    let mut clicked = String::new();
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            data = Some(PathBuf::from(args.next().ok_or("缺少数据目录")?));
        } else if arg == "--background" {
            background = true;
        } else if arg == "--no-scan" || arg == "--sample" {
            skip_scan = true;
        } else if arg == "--locate" {
            // Only jump.rs starts it like this.
            let log_or_pid = args.next().ok_or("缺少日志文件或进程号")?;
            return Ok(jump::report(&log_or_pid)?);
        } else if arg == "--clicked" {
            // Windows starts it like this for a link of ours. Whatever comes
            // after that is not from Windows.
            let link = args.next().unwrap_or_default();
            clicked = notify::from_link(&link.to_string_lossy());
            break;
        } else if arg == "--smoke-test" {
            smoke = true;
        } else if cfg!(debug_assertions) && arg == "--ui-test" {
            ui_test = true;
        } else {
            return Err(
                "agentdesk [--data-dir <目录>] [--background] [--no-scan] [--smoke-test]".into(),
            );
        }
    }
    if env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return Err("检测到 WebView2 数据目录覆盖".into());
    }
    let custom = data.is_some();
    let data = match data {
        Some(p) => p.canonicalize()?,
        None => {
            let p = if cfg!(debug_assertions) {
                env::current_exe()?.with_file_name("AgentDesk-data")
            } else {
                let base = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("缺少 LOCALAPPDATA")?);
                if !base.is_absolute() || !base.is_dir() {
                    return Err("用户数据目录无效".into());
                }
                base.join("AgentDesk")
            };
            fs::create_dir_all(&p)?;
            p.canonicalize()?
        }
    };
    let profile = data.join("webview");
    fs::create_dir_all(&profile)?;
    if profile.canonicalize()? != profile {
        return Err("WebView2 目录被重定向".into());
    }
    let probe = profile.join(format!(".write-{}", std::process::id()));
    drop(fs::File::create_new(&probe)?);
    fs::remove_file(probe)?;
    let test = smoke || ui_test;
    let lock = if test {
        None
    } else {
        claim(&data, background, &clicked)?
    };
    if lock.is_none() && !test {
        return Ok(());
    }
    let shared = data.clone();
    let notify = notify::Notify::load(&data, test);
    tauri::Builder::default()
        .manage(startup::Startup {
            test_dir: test.then(|| data.clone()),
            data_dir: custom.then(|| data.clone()),
        })
        .manage(Opening {
            background,
            test_dir: test.then(|| data.clone()),
            done: AtomicBool::new(false),
        })
        .manage(island::Island::load(&data))
        .manage(notify.clone())
        .manage(app::Desk::new(data, skip_scan || smoke, notify)?)
        .invoke_handler(tauri::generate_handler![
            opening,
            app::dashboard,
            app::live,
            app::week,
            app::cancel,
            app::update_source,
            startup::login_startup,
            island::island_settings,
            island::island_place,
            island::island_shape,
            island::island_drag,
            island::island_open,
            island::island_hide,
            jump::jump,
            handover::handover,
            handover::handover_open,
            handover::handover_copy,
            notify::notify_settings,
            notify::notify_test
        ])
        .setup(move |application| {
            let mut builder = WebviewWindowBuilder::new(
                application,
                "main",
                WebviewUrl::App("index.html".into()),
            )
            .title("AgentDesk")
            .data_directory(profile)
            .inner_size(1280., 860.)
            .min_inner_size(770., 600.)
            .visible(false);
            if smoke || ui_test {
                let handle = application.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(if ui_test { 120 } else { 30 }));
                    handle.exit(2);
                });
                builder = builder
                    .initialization_script(if ui_test {
                        ""
                    } else {
                        include_str!("smoke.js")
                    })
                    .on_document_title_changed(|window, title| {
                        if title == "agentdesk-smoke-ok" {
                            println!("agentdesk-smoke-ok");
                            window.app_handle().exit(0);
                        }
                    });
            }
            let window = builder.build()?;
            let late = window.clone();
            std::thread::spawn(move || {
                // Better an empty window than none.
                std::thread::sleep(Duration::from_secs(5));
                late.state::<Opening>().show(&late);
            });
            notify::start(application.handle());
            // User interface tests get the island too, but nothing shows it.
            if !smoke {
                island::apply(application.handle());
            }
            if !smoke && !ui_test {
                install_tray(application)?;
                let handle = application.handle().clone();
                std::thread::spawn(move || {
                    loop {
                        island::update(&handle);
                        notify::tick(&handle);
                        if let Some(tag) = asked(&shared) {
                            // To find a terminal can take seconds.
                            let handle = handle.clone();
                            std::thread::spawn(move || answer(&handle, &tag));
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                });
                let main = window.clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event
                        && main.hide().is_ok()
                    {
                        api.prevent_close();
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!("desktop/tauri.conf.json"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_copy_asks_the_first_to_show_itself() {
        let data = tempfile::tempdir().unwrap();
        let signal = data.path().join("show");
        fs::write(&signal, "").unwrap();
        let first = claim(data.path(), false, "").unwrap();
        assert!(first.is_some() && asked(data.path()).is_none());
        assert!(claim(data.path(), true, "").unwrap().is_none());
        assert_eq!(asked(data.path()), None);
        for clicked in ["", "0199-ab"] {
            assert!(claim(data.path(), false, clicked).unwrap().is_none());
            assert_eq!(asked(data.path()).as_deref(), Some(clicked));
            assert_eq!(asked(data.path()), None);
        }
        drop(first);
        assert!(claim(data.path(), false, "").unwrap().is_some());
    }
}

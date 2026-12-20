#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod picker;
use std::{env, fs, path::PathBuf, time::Duration};
use tauri::{WebviewUrl, WebviewWindowBuilder};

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
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            data = Some(PathBuf::from(args.next().ok_or("缺少数据目录")?));
        } else if arg == "--no-scan" || arg == "--sample" {
            skip_scan = true;
        } else if arg == "--smoke-test" {
            smoke = true;
        } else if cfg!(debug_assertions) && arg == "--ui-test" {
            ui_test = true;
        } else {
            return Err("agentdesk [--data-dir <目录>] [--no-scan] [--smoke-test]".into());
        }
    }
    if env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return Err("检测到 WebView2 数据目录覆盖".into());
    }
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
    tauri::Builder::default()
        .manage(app::Desk::new(data, skip_scan || smoke))
        .invoke_handler(tauri::generate_handler![
            app::dashboard,
            app::live,
            app::cancel,
            app::update_source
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
            .visible(!smoke && !ui_test);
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
                            let _ = window.close();
                        }
                    });
            }
            builder.build()?;
            Ok(())
        })
        .run(tauri::generate_context!("desktop/tauri.conf.json"))?;
    Ok(())
}

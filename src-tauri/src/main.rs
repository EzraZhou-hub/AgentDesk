use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{WebviewUrl, WebviewWindowBuilder, webview::PageLoadEvent};

fn overlaps(a: &Path, b: &Path) -> bool {
    // Canonical Windows paths can still differ in the case of individual components.
    #[cfg(windows)]
    let (a, b) = (
        PathBuf::from(a.to_string_lossy().to_lowercase()),
        PathBuf::from(b.to_string_lossy().to_lowercase()),
    );
    a.starts_with(&b) || b.starts_with(&a)
}

fn prepare(data: &Path, source: &Path) -> io::Result<PathBuf> {
    let source = source.canonicalize()?;
    let data = data.canonicalize()?;
    if !source.is_dir() || !data.is_dir() || overlaps(&source, &data) {
        return Err(io::Error::other("需要两个已存在且互不重叠的目录"));
    }
    let profile = data.join("webview");
    if !profile.try_exists()? {
        fs::create_dir(&profile)?;
    }
    let real = profile.canonicalize()?;
    if !real.is_dir() || real != profile || overlaps(&real, &source) {
        return Err(io::Error::other("webview 子目录无效或指向其他位置"));
    }
    let check = real.join(format!(".write-check-{}", std::process::id()));
    drop(fs::File::create_new(&check)?);
    fs::remove_file(check)?;
    Ok(real)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let smoke = args.len() == 5 && args[4] == "--smoke-test";
    if (args.len() != 4 && !smoke) || args[0] != "--data-dir" || args[2] != "--source" {
        return Err("agentdesk-probe --data-dir <目录> --source <目录> [--smoke-test]".into());
    }
    if env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return Err("检测到 WebView2 目录覆盖，已停止验证".into());
    }
    let profile = prepare(Path::new(&args[1]), Path::new(&args[3]))?;
    println!("WebView2 = {}", profile.display());
    tauri::Builder::default()
        .setup(move |app| {
            if smoke {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(25));
                    handle.exit(2);
                });
            }
            WebviewWindowBuilder::new(app, "probe", WebviewUrl::App("index.html".into()))
                .title("AgentDesk · 本地环境验证")
                .inner_size(500.0, 300.0)
                .visible(!smoke)
                .data_directory(profile)
                .on_page_load(move |window, page| {
                    if smoke && page.event() == PageLoadEvent::Finished {
                        let window = window.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(2));
                            println!("page-loaded");
                            let _ = window.close();
                        });
                    }
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_both_directions_before_writing() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(prepare(data, data).is_err());
        assert!(prepare(data, &data.join("probe")).is_err());
        assert!(prepare(&data.join("probe"), data).is_err());
        assert!(prepare(&data.join("Cargo.toml"), data).is_err());
        assert!(!overlaps(Path::new("sample"), Path::new("sample-2")));
    }
}

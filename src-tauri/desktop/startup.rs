//! Current user's Startup shortcut. Test runs always use an isolated folder.
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use tauri::State;
use windows::{
    Win32::{System::Com::*, UI::Shell::*},
    core::{HSTRING, Interface},
};

pub struct Startup {
    pub test_dir: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
}

fn startup_dir() -> windows::core::Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None)?;
        let dir = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(dir?.into())
    }
}

fn shortcut(
    dir: &Path,
    args: &str,
    enabled: Option<bool>,
) -> Result<bool, Box<dyn std::error::Error>> {
    let file = dir.join("AgentDesk Login.lnk");
    let exe = env::current_exe()?;
    let path = HSTRING::from(file.as_os_str());
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
    let persist: IPersistFile = link.cast()?;
    if file.try_exists()? {
        let mut target = vec![0; 32768];
        let mut arguments = vec![0; 32768];
        unsafe {
            persist.Load(&path, STGM_READ)?;
            link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
            link.GetArguments(&mut arguments)?;
        }
        let decode = |s: &[u16]| String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap());
        if !decode(&target).eq_ignore_ascii_case(&exe.to_string_lossy())
            || decode(&arguments) != args
        {
            return Err("启动目录中已有其他版本的 AgentDesk 启动项，请先在原版本中关闭。".into());
        }
        if enabled == Some(false) {
            fs::remove_file(file)?;
            return Ok(false);
        }
        return Ok(true);
    }
    if enabled == Some(true) {
        unsafe {
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetArguments(&HSTRING::from(args))?;
            persist.Save(&path, true)?;
        }
        return shortcut(dir, args, None);
    }
    Ok(false)
}

/// What the shell wants of the threads that call it.
pub struct Apartment;

impl Apartment {
    pub fn enter() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

impl Startup {
    /// What it takes for another copy to use the same data.
    fn arguments(&self) -> Result<String, &'static str> {
        let Some(data) = &self.data_dir else {
            return Ok(String::new());
        };
        let path = data.to_str().ok_or("无法识别数据目录")?;
        let end = if path.ends_with('\\') { "\\" } else { "" };
        Ok(format!(" --data-dir \"{path}{end}\""))
    }

    /// What Windows runs for a link of ours.
    pub fn command(&self) -> Result<String, String> {
        let exe = env::current_exe().map_err(|e| e.to_string())?;
        let arguments = self.arguments()?;
        Ok(format!("\"{}\"{arguments} --clicked \"%1\"", exe.display()))
    }

    fn update(&self, enabled: Option<bool>) -> Result<bool, String> {
        let _apartment = Apartment::enter().map_err(|e| e.to_string())?;
        let dir = match &self.test_dir {
            Some(path) => path.clone(),
            None => startup_dir().map_err(|e| e.to_string())?,
        };
        let args = format!("--background{}", self.arguments()?);
        shortcut(&dir, &args, enabled).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn login_startup(
    startup: State<'_, Startup>,
    enabled: Option<bool>,
) -> Result<bool, String> {
    std::thread::scope(|s| s.spawn(|| startup.update(enabled)).join())
        .map_err(|_| "无法访问启动目录".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_uses_a_checked_shortcut_and_keeps_other_profiles_intact() {
        let dir = tempfile::tempdir().unwrap();
        let mut startup = Startup {
            test_dir: Some(dir.path().into()),
            data_dir: Some(dir.path().join("用户 数据")),
        };
        let command = startup.command().unwrap();
        assert!(
            command.ends_with("用户 数据\" --clicked \"%1\""),
            "{command}"
        );
        assert!(!startup.update(None).unwrap());
        assert!(startup.update(Some(true)).unwrap());
        assert!(startup.update(None).unwrap());
        let data = startup.data_dir.take();
        let exe = env::current_exe().unwrap();
        let command = format!("\"{}\" --clicked \"%1\"", exe.display());
        assert_eq!(startup.command().unwrap(), command);
        assert!(startup.update(Some(false)).is_err());
        startup.data_dir = data;
        assert!(!startup.update(Some(false)).unwrap());
        assert!(!startup.update(None).unwrap());
    }
}

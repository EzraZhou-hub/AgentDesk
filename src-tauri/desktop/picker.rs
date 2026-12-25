use std::path::PathBuf;

#[cfg(windows)]
pub fn pick() -> Result<Option<PathBuf>, String> {
    use windows::{
        Win32::{System::Com::*, UI::Shell::*},
        core::{HRESULT, w},
    };
    // The dialog owns a COM apartment on this dedicated thread.
    std::thread::spawn(|| -> windows::core::Result<Option<PathBuf>> {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(w!("选择 Claude Code 或 Codex 的日志目录"))?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            if let Err(e) = dialog.Show(None) {
                if e.code() == HRESULT::from_win32(1223) {
                    return Ok(None);
                }
                return Err(e);
            }
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let result = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            Ok(Some(PathBuf::from(result?)))
        }
    })
    .join()
    .map_err(|_| "目录选择器异常退出".to_string())?
    .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn pick() -> Result<Option<PathBuf>, String> {
    Err("此版本的目录选择器仅支持 Windows".into())
}

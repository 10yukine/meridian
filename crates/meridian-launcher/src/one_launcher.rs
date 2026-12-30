//! One launcher at a time on a PC: two would write over each other's profiles and downloads.
use std::{
    fs::{File, TryLockError},
    path::Path,
};

/// The launcher window's class, which [`show_running`] finds it by: the game's window has the
/// same title.
pub const WINDOW_CLASS: &str = "MeridianLauncher";

/// Another launcher holds the lock.
#[derive(Debug)]
pub struct Running;

/// Takes `<root>/launcher.lock`, held for as long as the returned file is; the system lets go of
/// a crashed launcher's. A lock that fails for another reason never keeps the player out.
pub fn lock(root: &Path) -> Result<Option<File>, Running> {
    let path = root.join("launcher.lock");
    let file = File::options().write(true).create(true).truncate(false).open(&path);
    match file.map(|file| (file.try_lock(), file)) {
        Ok((Ok(()), file)) => Ok(Some(file)),
        Ok((Err(TryLockError::WouldBlock), _)) => Err(Running),
        Ok((Err(TryLockError::Error(error)), _)) | Err(error) => {
            eprintln!("Meridian: cannot lock {}: {error}", path.display());
            Ok(None)
        }
    }
}

/// The running launcher's window, restored and in front.
#[cfg(windows)]
pub fn show_running() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let class: Vec<u16> = WINDOW_CLASS.encode_utf16().chain([0]).collect();
    // SAFETY: `class` is NUL-terminated and outlives the call, and the handle Windows gives back
    // only goes back to Windows, which checks it.
    unsafe {
        let window = FindWindowW(class.as_ptr(), std::ptr::null());
        if window.is_null() {
            return;
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launcher_waits_until_the_first_is_gone() {
        let temp = crate::launch::NamedVanillaTestRoot::new();
        let first = lock(temp.path()).unwrap();
        assert!(first.is_some());
        assert!(lock(temp.path()).is_err());
        drop(first);
        assert!(lock(temp.path()).is_ok_and(|file| file.is_some()));
    }
}

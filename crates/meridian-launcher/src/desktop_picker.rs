//! Windows' Open dialog. Native skin choices use a bounded in-memory receipt (including cancel).
//! Dropped skin PNGs and other imports retain the existing files shared with Android's readers.
use std::path::{Path, PathBuf};

const PICKED_SKIN: &str = "picked-skin.png";

/// The Open dialog over the window `owner`, filtered to `extensions` (like `["png"]`; empty:
/// every file). Blocks until the player chooses or cancels: call it off the UI thread.
#[cfg(windows)]
pub fn open_dialog(owner: isize, title: &str, extensions: &[&str]) -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    // "Name\0*.a;*.b\0All files\0*.*\0\0"
    let patterns = if extensions.is_empty() {
        "*.*".to_owned()
    } else {
        extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
    };
    let mut filter: Vec<u16> = Vec::new();
    let mut pairs = vec![(if extensions.is_empty() { "All files" } else { "Supported files" }, patterns.as_str())];
    if !extensions.is_empty() {
        pairs.push(("All files", "*.*"));
    }
    for part in pairs.into_iter().flat_map(|(name, pattern)| [name, pattern]) {
        filter.extend(part.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    let title = wide(title);
    let mut file = vec![0u16; 32_768];
    // SAFETY: a zeroed OPENFILENAMEW is the documented way to start; every pointer set below
    // outlives the (blocking) call.
    let chosen = unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as _;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file.as_mut_ptr();
        ofn.nMaxFile = file.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut ofn) != 0
    };
    if !chosen {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(OsString::from_wide(&file[..end])))
}

#[cfg(not(windows))]
pub fn open_dialog(_owner: isize, _title: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

/// Copies `src` to `root/dest`, through `dest.part` so the launcher never reads half a file;
/// at most `max_bytes`. `.name` gets the file's name when `with_name`.
fn stage(src: &Path, root: &Path, dest: &str, max_bytes: u64, with_name: bool) -> std::io::Result<()> {
    use std::io::Read;
    let part = root.join(format!("{dest}.part"));
    let copied = (|| {
        let mut out = std::fs::File::create(&part)?;
        let n = std::io::copy(&mut std::fs::File::open(src)?.take(max_bytes + 1), &mut out)?;
        if n > max_bytes {
            return Err(std::io::Error::other("too big"));
        }
        Ok(())
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    if with_name {
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        std::fs::write(root.join(format!("{dest}.name")), name)?;
    }
    std::fs::rename(&part, root.join(dest))
}

/// Stages a skin PNG where `Backend::take_picked_skin` reads it (a picked or a dropped file).
pub fn stage_skin(src: &Path, root: &Path) -> std::io::Result<()> {
    stage(src, root, PICKED_SKIN, crate::account::skins::MAX_PNG as u64, false)
}

/// The window the player just clicked in: the dialog opens over it.
fn foreground_window() -> isize {
    #[cfg(windows)]
    // SAFETY: no arguments; returns a handle or null.
    return unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } as isize;
    #[cfg(not(windows))]
    0
}

// Separate the native picker from intentionally dropped files. The result belongs to the
// launcher ticket that opened the dialog; cancellation works even with a full disk.
static SKIN_PICKER_RESULT: std::sync::Mutex<Option<Result<Option<Vec<u8>>, String>>> = std::sync::Mutex::new(None);

pub(super) fn take_skin_picker_result() -> Option<Result<Option<Vec<u8>>, String>> {
    SKIN_PICKER_RESULT.lock().unwrap().take()
}

/// The skin picker: read a bounded PNG or return cancellation from the Open dialog worker.
pub fn pick_skin(_root: PathBuf) -> bool {
    let owner = foreground_window();
    cfg!(windows)
        && std::thread::Builder::new()
        .name("Meridian skin picker".into())
        .spawn(move || {
            use std::io::Read;
            let result = match open_dialog(owner, "Choose a skin", &["png"]) {
                None => Ok(None),
                Some(path) => (|| {
                    let max = crate::account::skins::MAX_PNG as u64;
                    let mut png = Vec::new();
                    std::fs::File::open(path).and_then(|file| file.take(max + 1).read_to_end(&mut png))
                        .map_err(|e| format!("Could not read the file: {e}"))?;
                    if png.len() as u64 > max { return Err("Choose a 64x64 PNG skin.".into()); }
                    Ok(Some(png))
                })(),
            };
            *SKIN_PICKER_RESULT.lock().unwrap() = Some(result);
        })
        .is_ok()
}

/// The import picker: the Open dialog on a worker thread, the choice staged as `dest` (its name
/// in `dest.name`), or `dest.cancelled` when the player cancels or the file can't be copied.
pub fn pick_import(root: PathBuf, dest: String, max_bytes: u64) -> bool {
    if !cfg!(windows) || dest.is_empty() || dest.contains(['/', '\\']) || dest.contains("..") || max_bytes == 0 {
        return false;
    }
    let owner = foreground_window();
    std::thread::Builder::new()
        .name("Meridian import picker".into())
        .spawn(move || {
            let cover = dest == crate::profile_art::PICKED_FILE;
            let staged = open_dialog(owner, if cover { "Choose cover" } else { "Choose a file" },
                if cover { &["png", "jpg", "jpeg", "webp"] } else { &[] })
                .map(|path| stage(&path, &root, &dest, max_bytes, true));
            if !matches!(staged, Some(Ok(()))) {
                if let Some(Err(e)) = staged {
                    eprintln!("Meridian: import not staged: {e}");
                    if cover {
                        // The artwork decoder already understands error receipts.
                        // Do not silently treat a rejected upload as user cancellation.
                        let _ = std::fs::remove_file(root.join(format!("{dest}.part")));
                        let _ = std::fs::remove_file(root.join(format!("{dest}.name")));
                        let error = if e.to_string() == "too big" {
                            "Image must be no larger than 2 MiB.".to_owned()
                        } else { format!("Could not import image: {e}") };
                        if std::fs::write(root.join(format!("{dest}.error")), error).is_ok() { return; }
                    }
                }
                let _ = std::fs::write(root.join(format!("{dest}.cancelled")), b"");
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::stage;

    #[test]
    fn staging_leaves_the_file_and_its_name_or_nothing() {
        let dir = std::env::temp_dir().join(format!("meridian-stage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("My World.zip");
        std::fs::write(&src, [7u8; 10]).unwrap();
        stage(&src, &dir, "picked-import.bin", 10, true).unwrap();
        assert_eq!(std::fs::read(dir.join("picked-import.bin")).unwrap().len(), 10);
        assert_eq!(std::fs::read_to_string(dir.join("picked-import.bin.name")).unwrap(), "My World.zip");
        assert!(!dir.join("picked-import.bin.part").exists());
        // One byte over the limit: an error, and no half file.
        std::fs::remove_file(dir.join("picked-import.bin")).unwrap();
        assert!(stage(&src, &dir, "picked-import.bin", 9, true).is_err());
        assert!(!dir.join("picked-import.bin").exists());
        assert!(!dir.join("picked-import.bin.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

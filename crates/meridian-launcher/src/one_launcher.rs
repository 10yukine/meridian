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

/// The running launcher's window, restored and in front. False without one: it is closing.
#[cfg(windows)]
pub fn show_running() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let class: Vec<u16> = WINDOW_CLASS.encode_utf16().chain([0]).collect();
    // SAFETY: `class` is NUL-terminated and outlives the call, and the handle Windows gives back
    // only goes back to Windows, which checks it.
    unsafe {
        let window = FindWindowW(class.as_ptr(), std::ptr::null());
        if window.is_null() {
            return false;
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
    true
}

/// What the launcher's window shows until the launcher can draw: its dark page and Meridian's icon.
/// The very first start compiles the shaders before that, for 4 s with Vulkan and over 10 s with
/// DirectX 12. `scale` is the display's.
#[cfg(windows)]
pub fn show_start(window: isize, scale: f64, mark: &[([[f32; 2]; 4], u32)]) {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DC_BRUSH,
            DEFAULT_CHARSET, DT_CENTER, DT_SINGLELINE, DeleteDC, DeleteObject, DrawTextW, FillRect,
            GetDC, GetStockObject, HALFTONE, NULL_PEN, Polygon, ReleaseDC, SRCCOPY, SelectObject,
            SetBkMode, SetDCBrushColor, SetStretchBltMode, SetTextColor, StretchBlt, TRANSPARENT,
        },
        UI::WindowsAndMessaging::{DisableProcessWindowsGhosting, GetClientRect},
    };
    let window = window as windows_sys::Win32::Foundation::HWND;
    let icon_size = (96.0 * scale) as i32;
    let mut inside = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `window` is the caller's own window on this thread, `inside` outlives the calls, and
    // everything made here is given back here.
    unsafe {
        // Without this, Windows covers a window that is busy for 5 s with a white "not responding" one.
        DisableProcessWindowsGhosting();
        let dc = GetDC(window);
        if dc.is_null() {
            return;
        }
        if GetClientRect(window, &mut inside) == 0 { ReleaseDC(window, dc); return; }
        let page = CreateSolidBrush(0x0012_1212);
        FillRect(dc, &inside, page);
        // The taskbar ICO has an opaque tile. Reuse the launcher's actual North Star paths
        // on this surface instead, antialiasing just the small mark before GPU startup.
        let src = 384;
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, src, src);
        let y = (inside.bottom - icon_size - (32.0 * scale) as i32) / 2;
        if !mem.is_null() && !bitmap.is_null() {
            let old = SelectObject(mem, bitmap);
            let tile = RECT { left: 0, top: 0, right: src, bottom: src };
            FillRect(mem, &tile, page);
            SelectObject(mem, GetStockObject(NULL_PEN));
            SelectObject(mem, GetStockObject(DC_BRUSH));
            for &(corners, rgb) in mark {
                SetDCBrushColor(mem, rgb.swap_bytes() >> 8);
                let points = corners.map(|[x, y]| POINT {
                    x: (x * src as f32).round() as i32, y: (y * src as f32).round() as i32,
                });
                Polygon(mem, points.as_ptr(), 4);
            }
            let mode = SetStretchBltMode(dc, HALFTONE);
            StretchBlt(dc, (inside.right - icon_size) / 2, y, icon_size, icon_size, mem, 0, 0, src, src, SRCCOPY);
            SetStretchBltMode(dc, mode);
            SelectObject(mem, old);
        }
        if !bitmap.is_null() { DeleteObject(bitmap); }
        if !mem.is_null() { DeleteDC(mem); }
        DeleteObject(page);
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain([0]).collect();
        let font = CreateFontW(-(22.0 * scale) as i32, 0, 0, 0, 600, 0, 0, 0,
            u32::from(DEFAULT_CHARSET), 0, 0, 0, 0, face.as_ptr());
        if !font.is_null() {
            let old = SelectObject(dc, font);
            let name: Vec<u16> = "Meridian".encode_utf16().collect();
            let mut label = RECT { top: y + icon_size + (5.0 * scale) as i32, ..inside };
            let mode = SetBkMode(dc, TRANSPARENT as i32);
            let ink = SetTextColor(dc, 0x00f2_f2f2);
            DrawTextW(dc, name.as_ptr(), name.len() as i32, &mut label, DT_CENTER | DT_SINGLELINE);
            SetTextColor(dc, ink);
            SetBkMode(dc, mode);
            SelectObject(dc, old);
            DeleteObject(font);
        }
        ReleaseDC(window, dc);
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

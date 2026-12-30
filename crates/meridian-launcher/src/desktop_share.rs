//! Windows Share copies a local canonical URL only. No network or external app.

#[cfg(any(windows, test))]
fn unicode_clipboard_text(url: &str) -> Vec<u8> {
    url.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
pub fn copy_link(owner: isize, url: &str) -> bool {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{OpenClipboard, CloseClipboard, EmptyClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
    };
    // Independently enforce the release/verified-route gate and canonical encoding.
    if owner == 0 || !crate::profile_recipe::desktop_links_enabled()
        || crate::profile_recipe::ProfileRecipe::from_share_url(url).is_err()
    { return false; }
    let bytes = unicode_clipboard_text(url);
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if handle.is_null() { return false; }
        let dest = GlobalLock(handle);
        if dest.is_null() { GlobalFree(handle); return false; }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast::<u8>(), bytes.len());
        GlobalUnlock(handle);
        if OpenClipboard(owner as _) == 0 { GlobalFree(handle); return false; }
        let copied = EmptyClipboard() != 0 && !SetClipboardData(13, handle).is_null(); // CF_UNICODETEXT
        CloseClipboard();
        if !copied { GlobalFree(handle); } // clipboard owns allocation on success
        copied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_text_has_exactly_one_terminator_and_no_caption() {
        let url = "https://playmeridian.dev/share/p/abc";
        let text = unicode_clipboard_text(url);
        let chars: Vec<_> = text.chunks_exact(2).map(|b| u16::from_le_bytes([b[0],b[1]])).collect();
        assert_eq!(chars.last(), Some(&0));
        assert_eq!(String::from_utf16(&chars[..chars.len()-1]).unwrap(), url);
    }
}

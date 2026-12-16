//! Event-driven Win32 Unicode text clipboard reader and writer.

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT_ID: u32 = 13;

/// Reads current `CF_UNICODETEXT` from the Windows clipboard, truncated to 180 chars.
pub fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    if unsafe { OpenClipboard(Some(hwnd)) }.is_err() {
        return None;
    }

    let result = unsafe {
        GetClipboardData(CF_UNICODETEXT_ID).ok().and_then(|handle| {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 512 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice)
                .replace(['\r', '\n', '\t'], " ")
                .trim()
                .to_string();
            let _ = GlobalUnlock(hglobal);
            if text.is_empty() {
                None
            } else {
                Some(text.chars().take(180).collect())
            }
        })
    };

    let _ = unsafe { CloseClipboard() };
    result
}

/// Copies `text` back onto the Windows clipboard as `CF_UNICODETEXT`.
pub fn write_clipboard_text(hwnd: HWND, text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    let Ok(hmem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) }) else {
        return false;
    };
    let dst = unsafe { GlobalLock(hmem) } as *mut u16;
    if dst.is_null() {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        let _ = GlobalUnlock(hmem);
    }

    if unsafe { OpenClipboard(Some(hwnd)) }.is_err() {
        return false;
    }
    let _ = unsafe { EmptyClipboard() };
    let ok = unsafe { SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(hmem.0))) }.is_ok();
    let _ = unsafe { CloseClipboard() };
    ok
}

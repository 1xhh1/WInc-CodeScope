//! One explicit copy gesture. Never read the user's clipboard or start a shell.
#[cfg(windows)]
pub fn write(text: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    };
    if text.is_empty() || text.contains('\0') {
        return false;
    }
    const CF_UNICODETEXT: u32 = 13;
    let utf16: Vec<u16> = text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: Everything below runs synchronously on this thread. Use an
    // invisible message-only STATIC window as the clipboard owner. The system
    // takes ownership of the movable handle only if SetClipboardData succeeds.
    unsafe {
        let owner = CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        );
        if owner.is_null() {
            return false;
        }
        let mem = GlobalAlloc(GMEM_MOVEABLE, utf16.len() * 2);
        let mut ok = false;
        if !mem.is_null() {
            let ptr = GlobalLock(mem).cast::<u16>();
            if !ptr.is_null() {
                ptr.copy_from_nonoverlapping(utf16.as_ptr(), utf16.len());
                GlobalUnlock(mem);
                if OpenClipboard(owner) != 0 {
                    ok = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, mem).is_null();
                    CloseClipboard();
                }
            }
            if !ok {
                GlobalFree(mem);
            }
        }
        DestroyWindow(owner);
        ok
    }
}
#[cfg(not(windows))]
pub fn write(_: &str) -> bool {
    false
}

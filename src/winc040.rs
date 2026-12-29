//! Compatibility for Winc 0.4.0 on Windows. Its workspace-scoped openFile
//! sets editor.active without bringing the document into editor.tabs().
//! Use the running editor's local, single-instance file:line:column opener.
//! No executable launch, global file grant, or openFile retry on failure.
use crate::{index::Index, source::Place};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::ptr::null;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::ERROR_NO_DATA;
use windows_sys::Win32::System::Pipes::{
    GetNamedPipeServerProcessId, PIPE_NOWAIT, SetNamedPipeHandleState,
};

pub fn unavailable(lang: crate::locale::Lang) -> &'static str {
    lang.text(
        "Winc 0.4.0 did not accept the jump. Use Ctrl+P to find the file.",
        "Winc 0.4.0 未接收跳转，可按 Ctrl+P 搜索文件",
    )
}

const TIMEOUT: Duration = Duration::from_secs(2);

fn server(pipe: &impl AsRawHandle) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: borrowed live handle and a writable DWORD. Non-pipes fail closed.
    let ok = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) };
    (ok != 0 && pid != 0).then_some(pid)
}

fn connect() -> Option<File> {
    // Winc creates our stdio pipes. Only send a path to that same process,
    // even with multiple instances or a conflicting pipe name.
    let host = server(&io::stdout()).or_else(|| server(&io::stdin()))?;
    let user = std::env::var("USERNAME").ok()?;
    if user.is_empty() || user.contains(['\\', '/', ':']) {
        return None;
    }
    for role in [host.to_string(), "app".to_owned()] {
        let name = format!(r"\\.\pipe\winc-{user}-{role}");
        let Ok(file) = File::options()
            .read(true)
            .write(true)
            .security_qos_flags(0)
            .open(name)
        else {
            continue;
        };
        if server(&file) != Some(host) {
            continue;
        }
        // SAFETY: the client handle stays open, mode is valid and both
        // optional parameters are unused. Never block the stdio event loop.
        let ok =
            unsafe { SetNamedPipeHandleState(file.as_raw_handle(), &PIPE_NOWAIT, null(), null()) };
        if ok != 0 {
            return Some(file);
        }
    }
    None
}

// Winc's "winc-open 1" framing (instance.rs): one UTF-8 path, zero-based
// line and character column, all NUL terminated, following a u64 byte count.
fn frame(path: &str, line: usize, column: usize) -> Option<Vec<u8>> {
    let (l, c) = (line.checked_sub(1)?, column.checked_sub(1)?);
    if path.is_empty() || path.contains('\0') || l > u32::MAX as usize || c > u32::MAX as usize {
        return None;
    }
    let body = format!("winc-open 1\n{path}\0{l}\0{c}\0");
    let mut bytes = (body.len() as u64).to_le_bytes().to_vec();
    bytes.extend(body.as_bytes());
    // Winc's input buffer is 4096 bytes. Never split or resend a request.
    (bytes.len() <= 4096).then_some(bytes)
}

pub struct Jump {
    pub target: Place,
    pub due: Instant,
    pipe: File,
    deadline: Instant,
    reply: Vec<u8>,
}
impl Jump {
    pub fn send(index: &Index, p: &Place) -> Result<Self, &'static str> {
        let invalid = index.lang.text(
            "Check workspace access, file location and size.",
            "请检查工作区授权、文件位置和大小",
        );
        let file = index.jump_path(&p.path).ok_or(invalid)?;
        let bytes = frame(file.to_str().ok_or(invalid)?, p.line, p.column).ok_or(invalid)?;
        let mut pipe = connect().ok_or(unavailable(index.lang))?;
        if pipe.write(&bytes).ok() != Some(bytes.len()) {
            return Err(unavailable(index.lang));
        }
        let now = Instant::now();
        Ok(Self {
            target: p.clone(),
            due: now + Duration::from_millis(12),
            pipe,
            deadline: now + TIMEOUT,
            reply: vec![],
        })
    }

    /// Some(true) means accepted. Failure must never retry the original RPC.
    pub fn poll(&mut self, now: Instant) -> Option<bool> {
        let mut buf = [0; 8];
        match self.pipe.read(&mut buf) {
            // Rust may map ERROR_NO_DATA on a nonblocking pipe to EOF.
            Ok(0) => (),
            Ok(n) => self.reply.extend_from_slice(&buf[..n]),
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => (),
            Err(_) => return Some(false),
        }
        if self.reply == b"ok\n" {
            return Some(true);
        }
        if !b"ok\n".starts_with(&self.reply) || now >= self.deadline {
            return Some(false);
        }
        self.due = now + Duration::from_millis(35);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_target_uses_byte_length_and_zero_based_character_positions() {
        let bytes = frame(r"D:\代码\a.c", 134, 6).unwrap();
        assert_eq!(
            &bytes[8..],
            "winc-open 1\nD:\\代码\\a.c\0"
                .as_bytes()
                .iter()
                .chain(b"133\0")
                .chain(b"5\0")
                .copied()
                .collect::<Vec<_>>()
        );
        assert_eq!(
            u64::from_le_bytes(bytes[..8].try_into().unwrap()),
            (bytes.len() - 8) as u64
        );
        assert!(frame("a.c\0b.c", 1, 1).is_none());
        assert!(frame("a.c", 0, 1).is_none());
        assert!(frame("a.c", 1, 0).is_none());
        assert!(frame(&"x".repeat(4096), 1, 1).is_none());
    }
}

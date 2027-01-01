#[macro_use]
mod locale;
mod app;
mod c_macros;
mod clipboard;
mod diagram;
mod index;
mod model;
mod preproc;
mod source;
mod symbols;
mod ui;
#[cfg(windows)]
mod winc040;

use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Instant;

fn read(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut size = None;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("Content-Length")
        {
            size = v.trim().parse::<usize>().ok();
        }
    }
    let size = size
        .filter(|n| *n <= 64 * 1024 * 1024)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid frame length"))?;
    let mut buf = vec![0; size];
    input.read_exact(&mut buf)?;
    Ok(Some(serde_json::from_slice(&buf)?))
}

fn main() -> io::Result<()> {
    let (tx, rx) = sync_channel(8);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(Some(message)) = read(&mut input) {
            if tx.send(message).is_err() {
                break;
            }
        }
    });
    let mut app = app::App::default();
    app.editor_colors = std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--editor-colors");
    let mut out = io::stdout().lock();
    loop {
        let message = if let Some(deadline) = app.wake_at() {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                None
            } else {
                match rx.recv_timeout(wait) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(_) => break,
                }
            }
        } else if let Ok(m) = rx.recv() {
            Some(m)
        } else {
            break;
        };
        if let Some(m) = message {
            if m["method"] == "winc/exit" {
                break;
            }
            app.receive(&m);
        }
        app.tick();
        for msg in app.outbox.drain(..) {
            let body = serde_json::to_vec(&msg)?;
            write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
            out.write_all(&body)?;
        }
        out.flush()?;
    }
    app.save_project();
    Ok(())
}

#[cfg(test)]
mod tests;

//! Minimal ANSI terminal control for the live view.

use std::io::Write;

/// Can this terminal interpret ANSI escape sequences? On Windows this tries to switch them on
/// for the console; elsewhere it is assumed.
pub fn supports_ansi() -> bool {
    #[cfg(windows)]
    {
        enable_windows_vt()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(windows)]
fn enable_windows_vt() -> bool {
    use windows::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_OUTPUT_HANDLE,
    };
    // SAFETY: plain console API calls with a handle obtained from GetStdHandle; `mode` is a
    // valid out-pointer for the duration of the call.
    unsafe {
        let Ok(handle) = GetStdHandle(STD_OUTPUT_HANDLE) else {
            return false;
        };
        let mut mode = Default::default();
        if GetConsoleMode(handle, &mut mode).is_err() {
            return false;
        }
        SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING).is_ok()
    }
}

/// Switches to the alternate screen and hides the cursor; the `Drop` impl restores both, also
/// when unwinding from a panic.
pub struct AltScreen;

impl AltScreen {
    pub fn enter() -> Self {
        write_out("\x1b[?1049h\x1b[?25l");
        Self
    }
}

impl Drop for AltScreen {
    fn drop(&mut self) {
        write_out("\x1b[?25h\x1b[?1049l");
    }
}

/// Replace the screen contents with `frame` without clearing first (no flicker).
pub fn draw(frame: &str) {
    let mut out = String::from("\x1b[H");
    for line in frame.lines() {
        out.push_str(line);
        out.push_str("\x1b[K\r\n");
    }
    out.push_str("\x1b[J");
    write_out(&out);
}

fn write_out(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(s.as_bytes());
    let _ = stdout.flush();
}

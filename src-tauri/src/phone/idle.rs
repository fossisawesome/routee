//! How long since the last keyboard or mouse input, so routee knows whether you're away.
//!
//! - Windows: `GetLastInputInfo`.
//! - macOS: `HIDIdleTime` from `ioreg`.
//! - Linux: `xprintidle` when it's installed (X11).
//!
//! Kept to the millisecond: the ringer compares the last input with when an item appeared.
//!
//! When it can't be read this returns `None`, and the caller counts you as away, so the
//! "unanswered for N minutes" timer alone decides. Locking the screen isn't detected on its
//! own; a locked PC counts as away once its idle time passes the limit.

use std::time::Duration;

#[cfg(windows)]
pub fn idle() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `info` is a valid, correctly sized LASTINPUTINFO that lives for the call.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    // SAFETY: no arguments; reads the system tick count.
    let now = unsafe { GetTickCount() };
    Some(Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime))))
}

#[cfg(target_os = "macos")]
pub fn idle() -> Option<Duration> {
    let out = std::process::Command::new("ioreg").args(["-c", "IOHIDSystem", "-d", "4"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|l| l.contains("\"HIDIdleTime\""))?;
    let ns: u64 = line.rsplit('=').next()?.trim().parse().ok()?;
    Some(Duration::from_nanos(ns))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn idle() -> Option<Duration> {
    let out = std::process::Command::new("xprintidle").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let ms: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn reads_idle_time_on_windows() {
        let d = super::idle().expect("GetLastInputInfo works in a desktop session");
        assert!(d.as_secs() < 60 * 60 * 24 * 365);
    }
}

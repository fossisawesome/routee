//! How long since the last keyboard or mouse input, so routee knows whether you're away.
//!
//! - Windows: `GetLastInputInfo`.
//! - macOS: `HIDIdleTime` from `ioreg`.
//! - Linux: `xprintidle` when it's installed (X11).
//!
//! Kept to the millisecond: the ringer compares the last input with when an item appeared.
//!
//! When it can't be read this returns `None`, and the caller counts you as away, so the
//! "unanswered for N minutes" timer alone decides.
//!
//! A locked screen counts as away at once, where it can be seen (`locked`): Windows only. On
//! macOS and Linux a locked PC counts as away once its idle time passes the limit.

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

/// Whether the screen is locked. While it is, the input desktop belongs to the secure desktop
/// (the lock screen, or a UAC prompt) and a normal process can't open it for switching.
#[cfg(windows)]
pub fn locked() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_SWITCHDESKTOP};
    // SAFETY: plain calls; the handle is closed right away if one was returned.
    unsafe {
        let desk = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if desk.is_null() {
            return true;
        }
        CloseDesktop(desk);
    }
    false
}

#[cfg(not(windows))]
pub fn locked() -> bool {
    false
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
    fn reading_the_lock_state_does_not_crash() {
        let _ = super::locked();
    }

    #[test]
    #[cfg(windows)]
    fn reads_idle_time_on_windows() {
        let d = super::idle().expect("GetLastInputInfo works in a desktop session");
        assert!(d.as_secs() < 60 * 60 * 24 * 365);
    }
}

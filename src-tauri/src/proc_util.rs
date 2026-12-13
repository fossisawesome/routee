//! Spawning external CLIs on Windows without console windows, and killing process trees.

use std::path::PathBuf;
use tokio::process::{Child, Command};

/// Resolves a program name or path. npm installs `.cmd` shims on Windows; `which` finds those too.
pub fn resolve_program(name_or_path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(name_or_path);
    if p.is_absolute() && p.exists() {
        return Some(p);
    }
    if let Ok(found) = which::which(name_or_path) {
        return Some(found);
    }
    // Common install locations that may not be on the GUI app's PATH.
    let home = dirs::home_dir()?;
    let candidates = [
        home.join(".local").join("bin").join(format!("{name_or_path}.exe")),
        home.join(".claude").join("local").join(format!("{name_or_path}.exe")),
        home.join("AppData").join("Roaming").join("npm").join(format!("{name_or_path}.cmd")),
        home.join(".bun").join("bin").join(format!("{name_or_path}.exe")),
    ];
    candidates.into_iter().find(|c| c.exists())
}

/// A command for `program` with no console window. Rust escapes arguments for `.cmd`
/// shims itself and refuses ones it cannot escape safely, so prompts go via stdin or files.
/// The first line-ish of a CLI's `--version`, or None when it isn't installed or doesn't answer.
pub async fn version(path: &str) -> Option<String> {
    let bin = resolve_program(path)?;
    let mut cmd = command(&bin);
    cmd.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let o = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn command(program: &PathBuf) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    // Its own group, so that what it starts can be ended with it.
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.kill_on_drop(true);
    cmd
}

/// Starts a command whose process, and what it starts, must not outlive routee.
pub fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let child = cmd.spawn()?;
    #[cfg(windows)]
    if let Some(process) = child.raw_handle() {
        adopt(process);
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let mut groups = GROUPS.lock().unwrap();
        // SAFETY: signal 0 only asks whether the group still has a process in it.
        groups.retain(|&g| unsafe { libc::kill(-g, 0) } == 0);
        groups.push(pid as i32);
    }
    Ok(child)
}

#[cfg(unix)]
static GROUPS: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

/// Ends everything still running, as routee quits. Windows does this itself (the job object); a
/// routee that crashes on macOS or Linux still leaves its children behind.
pub fn kill_all() {
    #[cfg(unix)]
    for group in GROUPS.lock().unwrap().drain(..) {
        // SAFETY: sends a signal; a group that is gone is an error we ignore.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

/// Puts a process in a job whose members Windows ends when the job's last handle closes. This
/// process holds the only one and never closes it, so that is when routee goes, however it goes.
#[cfg(windows)]
fn adopt(process: std::os::windows::io::RawHandle) {
    use windows_sys::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    // SAFETY: an unnamed job with default security; `info` is the struct that class takes.
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), std::mem::size_of_val(&info) as u32);
        job as usize
    });
    // SAFETY: both handles are open. A refusal leaves the process as it was before this.
    unsafe { AssignProcessToJobObject(job as _, process as _) };
}

/// Kills a process and everything it started.
pub async fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut c = command(&PathBuf::from("taskkill"));
        c.args(["/PID", &pid.to_string(), "/T", "/F"]);
        let _ = c.output().await;
    }
    #[cfg(not(windows))]
    {
        // The group first (everything it started), then the process itself if it leads none.
        // SAFETY: sends signals; targets that are gone are errors we ignore.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

/// Removes ANSI escape sequences from CLI output.
pub fn strip_ansi(s: &str) -> String {
    let re = regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07").unwrap();
    re.replace_all(s, "").into_owned()
}

#[cfg(test)]
mod tests {
    /// Runs itself as a second process that starts a long `ping` through `cmd` (as npm's shims
    /// start a CLI) and exits without cleaning up, as the app does when it quits.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_child_does_not_outlive_the_process_that_started_it() {
        use std::process::Stdio;
        if std::env::var_os("ROUTEE_TEST_PARENT").is_some() {
            let mut c = super::command(&"cmd".into());
            c.args(["/c", "ping", "-n", "30", "127.0.0.1"]).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(false);
            super::spawn(&mut c).unwrap();
            // Long enough for `cmd` to have started `ping`.
            std::thread::sleep(std::time::Duration::from_secs(2));
            std::process::exit(0);
        }
        let began = std::time::Instant::now();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["a_child_does_not_outlive"])
            .env("ROUTEE_TEST_PARENT", "1")
            .output()
            .unwrap();
        assert!(out.status.success());
        // `ping` holds the pipe read here, so one left running makes this take its 30 s.
        assert!(began.elapsed().as_secs() < 15, "a child of the child was left running");
    }

    /// `sh` starts a long `sleep` which holds the pipe: ending routee's group must end both.
    #[cfg(unix)]
    #[tokio::test]
    async fn quitting_ends_a_childs_children() {
        use std::process::Stdio;
        let mut c = super::command(&"sh".into());
        c.args(["-c", "sleep 30; true"]).stdout(Stdio::piped());
        let child = super::spawn(&mut c).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        super::kill_all();
        let out = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait_with_output()).await;
        assert!(out.is_ok(), "the sleep was left running");
    }

    #[test]
    fn strips_colour_codes() {
        assert_eq!(super::strip_ansi("\x1b[32mok\x1b[0m done"), "ok done");
    }
}

/// Terminal emulators to try, with the args that precede the command to run.
#[cfg(not(windows))]
const TERMINALS: &[(&str, &[&str])] = &[
    ("x-terminal-emulator", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("kgx", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("tilix", &["-e"]),
    ("alacritty", &["-e"]),
    ("kitty", &[]),
    ("wezterm", &["start", "--"]),
    ("foot", &[]),
    ("xterm", &["-e"]),
];

/// First installed terminal emulator and its leading args. `avail` says whether a program exists.
#[cfg(not(windows))]
pub fn pick_terminal(avail: impl Fn(&str) -> bool) -> Option<(&'static str, &'static [&'static str])> {
    TERMINALS.iter().find(|(n, _)| avail(n)).map(|(n, a)| (*n, *a))
}

/// A command that runs `program` in a visible terminal window (Linux/macOS-less unix).
#[cfg(not(windows))]
pub fn terminal_command(program: &std::path::Path) -> std::io::Result<std::process::Command> {
    let (term, pre) = pick_terminal(|n| which::which(n).is_ok()).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal emulator found (install one such as xterm or gnome-terminal)")
    })?;
    let mut c = std::process::Command::new(term);
    c.args(pre).arg(program);
    Ok(c)
}

#[cfg(all(test, not(windows)))]
mod terminal_tests {
    use super::*;

    #[test]
    fn falls_back_when_x_terminal_emulator_is_missing() {
        let t = pick_terminal(|n| n == "konsole" || n == "xterm").unwrap();
        assert_eq!(t, ("konsole", &["-e"][..]));
        assert!(pick_terminal(|_| false).is_none());
    }
}

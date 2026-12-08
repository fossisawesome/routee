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
        home.join(".opencode").join("bin").join(format!("{name_or_path}.exe")),
        home.join("AppData").join("Roaming").join("npm").join(format!("{name_or_path}.cmd")),
        home.join(".bun").join("bin").join(format!("{name_or_path}.exe")),
    ];
    candidates.into_iter().find(|c| c.exists())
}

/// A command for `program` with no console window. Rust escapes arguments for `.cmd`
/// shims itself and refuses ones it cannot escape safely, so prompts go via stdin or files.
pub fn command(program: &PathBuf) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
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
    Ok(child)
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
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output().await;
    }
}

/// Removes ANSI escape sequences from CLI output.
pub fn strip_ansi(s: &str) -> String {
    let re = regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*\x07").unwrap();
    re.replace_all(s, "").into_owned()
}

#[cfg(test)]
mod tests {
    /// Runs itself as a second process that starts a long `ping` and exits without cleaning up,
    /// as the app does when it quits.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_child_does_not_outlive_the_process_that_started_it() {
        use std::process::Stdio;
        if std::env::var_os("ROUTEE_TEST_PARENT").is_some() {
            let mut c = super::command(&"ping".into());
            c.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(false);
            let child = super::spawn(&mut c).unwrap();
            println!("child={}", child.id().unwrap());
            std::process::exit(0);
        }
        let began = std::time::Instant::now();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["a_child_does_not_outlive", "--nocapture"])
            .env("ROUTEE_TEST_PARENT", "1")
            .output()
            .unwrap();
        // The child holds the pipe read here, so a child left running makes this take its 30 s.
        assert!(began.elapsed().as_secs() < 15, "the child was left running");
        let text = String::from_utf8_lossy(&out.stdout);
        let pid: String = text.split("child=").nth(1).expect("the child's id").chars().take_while(char::is_ascii_digit).collect();
        // Windows takes a moment to end what was in a closed job.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let list = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
        assert!(!String::from_utf8_lossy(&list.stdout).contains("PING.EXE"), "ping {pid} is still running");
    }

    #[test]
    fn strips_colour_codes() {
        assert_eq!(super::strip_ansi("\x1b[32mok\x1b[0m done"), "ok done");
    }
}

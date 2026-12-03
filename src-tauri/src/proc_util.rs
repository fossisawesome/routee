//! Spawning external CLIs on Windows without console windows, and killing process trees.

use std::path::PathBuf;
use tokio::process::Command;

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
    #[test]
    fn strips_colour_codes() {
        assert_eq!(super::strip_ansi("\x1b[32mok\x1b[0m done"), "ok done");
    }
}

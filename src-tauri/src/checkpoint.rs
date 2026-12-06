//! Checkpoints: before each turn in a trusted folder, routee snapshots the folder into a shadow
//! git repository (security spec, "Recovery"). Rewinding a session puts the files back as they
//! were before a chosen prompt.
//!
//! - The shadow repository lives in `~/.routee/checkpoints/<folder hash>`, with the project
//!   folder as its work tree. It never touches the project's own `.git`.
//! - Untracked files are included (`git add -A`), and the project's `.gitignore` is honoured.
//!   Also left out: `.git`, `node_modules`, `target`, and secret-shaped files (`.env*`, `*.pem`,
//!   `*.key`), so a rewind neither copies them into the shadow repository nor changes them.
//! - Rewinding first snapshots the current state, so a rewind can itself be undone.
//! - It needs `git` on the PATH. Without it, no snapshots are made and the turn goes on.

use std::path::{Path, PathBuf};
use std::process::Command;

const EXCLUDES: &str = ".git/\nnode_modules/\ntarget/\n.env\n.env.*\n*.pem\n*.key\n";

fn shadow_dir(home: &Path, cwd: &str) -> PathBuf {
    let canon = std::fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
    let d = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, canon.to_string_lossy().to_lowercase().as_bytes());
    let hex: String = d.as_ref().iter().take(8).map(|b| format!("{b:02x}")).collect();
    home.join("checkpoints").join(hex)
}

#[cfg(windows)]
fn no_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn no_window(_: &mut Command) {}

fn git(shadow: &Path, cwd: &str) -> Command {
    let mut c = Command::new("git");
    c.arg("--git-dir").arg(shadow).arg("--work-tree").arg(cwd);
    c.args([
        "-c", "user.name=routee", "-c", "user.email=routee@localhost", "-c", "core.autocrlf=false",
        "-c", "core.quotepath=off", "-c", "commit.gpgsign=false", "-c", "core.fsmonitor=false",
        "-c", "gc.auto=0",
    ]);
    c.current_dir(cwd);
    no_window(&mut c);
    c
}

fn run(mut c: Command) -> anyhow::Result<String> {
    let out = c.output().map_err(|e| anyhow::anyhow!("could not run git: {e}"))?;
    anyhow::ensure!(out.status.success(), "git: {}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Snapshots `cwd` and returns the commit id.
pub fn snapshot(home: &Path, cwd: &str, label: &str) -> anyhow::Result<String> {
    let shadow = shadow_dir(home, cwd);
    if !shadow.join("HEAD").exists() {
        std::fs::create_dir_all(&shadow)?;
        let mut c = Command::new("git");
        c.arg("init").arg("--bare").arg("--quiet").arg(&shadow);
        no_window(&mut c);
        run(c)?;
    }
    std::fs::create_dir_all(shadow.join("info"))?;
    std::fs::write(shadow.join("info").join("exclude"), EXCLUDES)?;
    let mut add = git(&shadow, cwd);
    add.args(["add", "-A", "--ignore-errors"]);
    run(add)?;
    let mut commit = git(&shadow, cwd);
    commit.args(["commit", "--quiet", "--allow-empty", "--no-verify", "-m", label]);
    run(commit)?;
    let mut head = git(&shadow, cwd);
    head.args(["rev-parse", "HEAD"]);
    run(head)
}

/// A relative path from git that stays inside the folder.
fn safe_rel(p: &str) -> bool {
    !p.is_empty() && !Path::new(p).is_absolute() && !p.split(|c| c == '/' || c == char::from(92u8)).any(|c| c == ".." || c.is_empty())
}

/// Puts `cwd` back as it was at `commit`: files changed or deleted since come back, and files
/// added since are removed. The state just before is snapshotted first, and its id returned.
pub fn rewind(home: &Path, cwd: &str, commit: &str) -> anyhow::Result<String> {
    anyhow::ensure!(commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()), "not a checkpoint id");
    let shadow = shadow_dir(home, cwd);
    anyhow::ensure!(shadow.join("HEAD").exists(), "there are no checkpoints for this folder");
    let mut known = git(&shadow, cwd);
    known.args(["cat-file", "-e", &format!("{commit}^{{commit}}")]);
    run(known).map_err(|_| anyhow::anyhow!("that checkpoint no longer exists"))?;

    let before = snapshot(home, cwd, "before rewind")?;
    let mut added = git(&shadow, cwd);
    added.args(["diff", "--name-only", "-z", "--diff-filter=A", commit, &before]);
    let names = run(added)?;
    for rel in names.split('\0').filter(|s| !s.is_empty()) {
        if safe_rel(rel) {
            let _ = std::fs::remove_file(Path::new(cwd).join(rel));
        }
    }
    let mut restore = git(&shadow, cwd);
    restore.args(["checkout", "--force", commit, "--", "."]);
    run(restore)?;
    Ok(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn have_git() -> bool {
        Command::new("git").arg("--version").output().is_ok()
    }

    #[test]
    fn rewind_restores_edits_deletions_and_removes_new_files() {
        if !have_git() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("routee-cp-{}", uuid::Uuid::new_v4()));
        let home = tmp.join("home");
        let proj = tmp.join("proj");
        std::fs::create_dir_all(proj.join("src")).unwrap();
        std::fs::write(proj.join("a.txt"), "one").unwrap();
        std::fs::write(proj.join("src").join("b.txt"), "bee").unwrap();
        std::fs::write(proj.join(".env"), "KEY=1").unwrap();
        let cwd = proj.to_string_lossy().to_string();

        let first = snapshot(&home, &cwd, "turn 1").unwrap();
        std::fs::write(proj.join("a.txt"), "changed").unwrap();
        std::fs::remove_file(proj.join("src").join("b.txt")).unwrap();
        std::fs::write(proj.join("new.txt"), "new").unwrap();
        std::fs::write(proj.join(".env"), "KEY=2").unwrap();
        let second = snapshot(&home, &cwd, "turn 2").unwrap();
        assert_ne!(first, second);

        let undo = rewind(&home, &cwd, &first).unwrap();
        assert_eq!(std::fs::read_to_string(proj.join("a.txt")).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(proj.join("src").join("b.txt")).unwrap(), "bee");
        assert!(!proj.join("new.txt").exists());
        // Secret files are neither snapshotted nor touched.
        assert_eq!(std::fs::read_to_string(proj.join(".env")).unwrap(), "KEY=2");
        // The rewind can itself be undone.
        rewind(&home, &cwd, &undo).unwrap();
        assert_eq!(std::fs::read_to_string(proj.join("a.txt")).unwrap(), "changed");
        assert!(proj.join("new.txt").exists());
        // The project's own git folder was never created.
        assert!(!proj.join(".git").exists());
        assert!(rewind(&home, &cwd, "zzzzzzzz").is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn paths_that_climb_out_are_refused() {
        assert!(safe_rel("src/a.txt"));
        assert!(!safe_rel("../a.txt"));
        assert!(!safe_rel("/etc/passwd"));
        assert!(!safe_rel("a/../../b"));
    }
}

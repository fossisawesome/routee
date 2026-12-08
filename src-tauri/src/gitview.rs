//! The chat's "Changes" panel: what differs from the remote in a folder. Only ever reads, and the
//! caller must not ask about a folder that isn't trusted: a repository's own git config can run
//! programs.

use serde::Serialize;
use std::path::Path;
use std::process::{Command, Stdio};

const MAX_FILES: usize = 300;
const MAX_FILE_LINES: usize = 2000;
const MAX_LINES: usize = 20_000;
const MAX_UNTRACKED_BYTES: u64 = 512 * 1024;
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Serialize, Default, Debug)]
pub struct GitView {
    /// "ok", "no_folder", "untrusted", "no_git", "not_repo" or "error".
    pub state: &'static str,
    pub message: String,
    /// What the folder is compared with.
    pub base: String,
    pub files: Vec<File>,
    /// Changed files left off the list.
    pub more: usize,
}

#[derive(Serialize, Debug)]
pub struct File {
    pub path: String,
    /// The old name of a renamed file.
    pub from: Option<String>,
    /// "modified", "new", "deleted" or "renamed".
    pub kind: &'static str,
    pub add: usize,
    pub del: usize,
    /// Why some or all of the contents are missing: "binary", "large" or "link".
    pub note: Option<&'static str>,
    /// The changed lines, one group per place in the file.
    pub hunks: Vec<Vec<Line>>,
}

#[derive(Serialize, Debug)]
pub struct Line {
    pub n: usize,
    pub add: bool,
    pub text: String,
}

impl GitView {
    pub fn state(state: &'static str) -> Self {
        GitView { state, ..Default::default() }
    }
}

fn git(cwd: &str) -> Command {
    let mut c = Command::new("git");
    c.args([
        "--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false", "-c", "core.quotepath=off",
        "-c", "core.bigFileThreshold=1m",
    ]);
    c.current_dir(cwd).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn run(cwd: &str, args: &[&str]) -> Result<String, String> {
    let out = git(cwd).args(args).output().map_err(|e| format!("could not run git: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn line(cwd: &str, args: &[&str]) -> Option<String> {
    run(cwd, args).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The commit to compare with and what to call it: where this branch and its remote branch (or the
/// remote's default branch) last agreed, else the last commit.
fn base(cwd: &str) -> (String, String) {
    if line(cwd, &["rev-parse", "--verify", "-q", "HEAD"]).is_none() {
        return (EMPTY_TREE.into(), "nothing committed yet".into());
    }
    let remote = [
        line(cwd, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]),
        line(cwd, &["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"]),
        Some("origin/main".into()),
        Some("origin/master".into()),
    ];
    for name in remote.into_iter().flatten() {
        if let Some(commit) = line(cwd, &["merge-base", "HEAD", &name]) {
            return (commit, name);
        }
    }
    ("HEAD".into(), "the last commit".into())
}

pub fn changes(cwd: &str) -> GitView {
    if !Path::new(cwd).is_dir() {
        return GitView::state("no_folder");
    }
    match git(cwd).args(["rev-parse", "--is-inside-work-tree"]).output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return GitView::state("no_git"),
        Err(e) => return failed(e.to_string()),
        Ok(o) if !o.status.success() => {
            let why = String::from_utf8_lossy(&o.stderr).trim().to_string();
            return if why.contains("not a git repository") { GitView::state("not_repo") } else { failed(why) };
        }
        Ok(o) if String::from_utf8_lossy(&o.stdout).trim() != "true" => return GitView::state("not_repo"),
        Ok(_) => {}
    }
    read(cwd).unwrap_or_else(failed)
}

fn failed(message: String) -> GitView {
    GitView { message, ..GitView::state("error") }
}

fn read(cwd: &str) -> Result<GitView, String> {
    let (commit, name) = base(cwd);
    let diff = |extra: &[&str]| {
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--ignore-submodules=all", "--relative", "-M"];
        args.extend_from_slice(extra);
        args.extend_from_slice(&[&commit, "--", "."]);
        run(cwd, &args)
    };
    let listed = diff(&["--name-status", "-z"])?;
    let patch = diff(&["-U0", "--src-prefix=a/", "--dst-prefix=b/"])?;
    let mut sections = sections(&patch).into_iter();
    let mut view = GitView { base: name, ..GitView::state("ok") };
    let mut budget = MAX_LINES;

    let mut fields = listed.split('\0').filter(|s| !s.is_empty());
    while let Some(status) = fields.next() {
        let from = if status.starts_with(['R', 'C']) { fields.next() } else { None };
        let Some(path) = fields.next() else { break };
        // A file that became a link (or back) is two sections: the old one removed, the new added.
        let parts: Vec<&str> = sections.by_ref().take(if status.starts_with('T') { 2 } else { 1 }).flatten().collect();
        if view.files.len() == MAX_FILES {
            view.more += 1;
            continue;
        }
        let mut file = File {
            path: path.into(),
            from: from.filter(|_| status.starts_with('R')).map(String::from),
            kind: match status.chars().next() {
                Some('A') | Some('C') => "new",
                Some('D') => "deleted",
                Some('R') => "renamed",
                _ => "modified",
            },
            add: 0,
            del: 0,
            note: None,
            hunks: vec![],
        };
        parse(&parts, &mut file, &mut budget);
        view.files.push(file);
    }

    let untracked = run(cwd, &["ls-files", "--others", "--exclude-standard", "-z", "--", "."])?;
    for path in untracked.split('\0').filter(|s| !s.is_empty()) {
        if view.files.len() == MAX_FILES {
            view.more += 1;
            continue;
        }
        view.files.push(new_file(cwd, path, &mut budget));
    }
    view.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(view)
}

/// The patch cut into one list of lines per file.
fn sections(patch: &str) -> Vec<Vec<&str>> {
    let mut out: Vec<Vec<&str>> = vec![];
    for l in patch.lines() {
        if l.starts_with("diff --git ") {
            out.push(vec![]);
        } else if let Some(s) = out.last_mut() {
            s.push(l);
        }
    }
    out
}

fn parse(lines: &[&str], file: &mut File, budget: &mut usize) {
    // The next line's number in the old and the new file.
    let (mut old, mut new) = (0usize, 0usize);
    let mut shown = 0;
    let mut in_hunk = false;
    for l in lines {
        if let Some(h) = l.strip_prefix("@@ -") {
            let start = |s: &str| s.split([' ', ',']).next().and_then(|n| n.parse().ok()).unwrap_or(0);
            old = start(h);
            new = h.split_once('+').map_or(0, |(_, s)| start(s));
            in_hunk = true;
            file.hunks.push(vec![]);
            continue;
        }
        if l.starts_with("Binary files ") {
            file.note = Some("binary");
        }
        // A type change's second half has headers again before its hunk.
        if l.starts_with("index ") || l.starts_with("new file mode") {
            in_hunk = false;
        }
        if !in_hunk {
            continue;
        }
        let (add, n) = match l.bytes().next() {
            Some(b'+') => {
                file.add += 1;
                new += 1;
                (true, new - 1)
            }
            Some(b'-') => {
                file.del += 1;
                old += 1;
                (false, old - 1)
            }
            _ => continue,
        };
        if shown == MAX_FILE_LINES || *budget == 0 {
            file.note = Some("large");
            continue;
        }
        shown += 1;
        *budget -= 1;
        if let Some(h) = file.hunks.last_mut() {
            h.push(Line { n, add, text: l[1..].to_string() });
        }
    }
    file.hunks.retain(|h| !h.is_empty());
}

/// A file git doesn't track yet: all of it is new.
fn new_file(cwd: &str, path: &str, budget: &mut usize) -> File {
    let mut file = File { path: path.into(), from: None, kind: "new", add: 0, del: 0, note: None, hunks: vec![] };
    let full = Path::new(cwd).join(path);
    // A link is not followed: it may point anywhere on this computer.
    let Ok(meta) = std::fs::symlink_metadata(&full) else { return file };
    if !meta.is_file() {
        file.note = Some("link");
        return file;
    }
    if meta.len() > MAX_UNTRACKED_BYTES {
        file.note = Some("large");
        return file;
    }
    let Ok(bytes) = std::fs::read(&full) else { return file };
    if bytes.contains(&0) {
        file.note = Some("binary");
        return file;
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut hunk = vec![];
    for (i, l) in text.lines().enumerate() {
        file.add += 1;
        if i >= MAX_FILE_LINES || *budget == 0 {
            file.note = Some("large");
            continue;
        }
        *budget -= 1;
        hunk.push(Line { n: i + 1, add: true, text: l.to_string() });
    }
    if !hunk.is_empty() {
        file.hunks.push(hunk);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("routee-gitview-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
        fn s(&self) -> &str {
            self.0.to_str().unwrap()
        }
        fn write(&self, name: &str, text: &str) {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn git(&self, args: &[&str]) {
            let ok = git(self.s())
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(ok.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ok.stderr));
        }
        fn commit(&self, msg: &str) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-qm", msg]);
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(v: &GitView) -> Vec<(&str, &str)> {
        v.files.iter().map(|f| (f.path.as_str(), f.kind)).collect()
    }

    #[test]
    fn shows_what_the_remote_lacks_and_nothing_it_alone_has() {
        let t = Temp::new("remote");
        t.git(&["init", "-q"]);
        t.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
        t.git(&["config", "core.autocrlf", "false"]);
        t.write("a.txt", "one\ntwo\nthree\n");
        t.write("gone.txt", "bye\n");
        t.commit("start");
        // A remote branch that moved on by itself, without a real remote.
        t.git(&["checkout", "-qb", "theirs"]);
        t.write("theirs.txt", "x\n");
        t.commit("theirs");
        t.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        t.git(&["checkout", "-q", "main"]);
        t.write("committed.txt", "new\n");
        t.commit("unpushed");
        t.write("a.txt", "one\nTWO\nthree\n");
        std::fs::remove_file(t.0.join("gone.txt")).unwrap();
        t.write("untracked.txt", "u\n");

        let v = changes(t.s());
        assert_eq!((v.state, v.base.as_str()), ("ok", "origin/main"));
        assert_eq!(names(&v), [("a.txt", "modified"), ("committed.txt", "new"), ("gone.txt", "deleted"), ("untracked.txt", "new")]);
        let a = &v.files[0];
        assert_eq!((a.add, a.del, a.hunks.len()), (1, 1, 1));
        let lines: Vec<_> = a.hunks[0].iter().map(|l| (l.add, l.n, l.text.as_str())).collect();
        assert_eq!(lines, [(false, 2, "two"), (true, 2, "TWO")]);
    }

    #[test]
    fn without_a_remote_it_compares_with_the_last_commit_and_only_in_the_folder() {
        let t = Temp::new("local");
        t.git(&["init", "-q"]);
        t.write("top.txt", "a\n");
        t.write("sub/in.txt", "a\n");
        t.commit("start");
        t.write("top.txt", "b\n");
        t.write("sub/in.txt", "b\n");
        t.write("sub/bin", "a\0b");

        let v = changes(t.0.join("sub").to_str().unwrap());
        assert_eq!(v.base, "the last commit");
        assert_eq!(names(&v), [("bin", "new"), ("in.txt", "modified")]);
        assert_eq!(v.files[0].note, Some("binary"));
    }

    #[test]
    fn a_new_repository_is_all_new_and_a_plain_folder_is_not_one() {
        let t = Temp::new("fresh");
        assert_eq!(changes(t.s()).state, "not_repo");
        t.git(&["init", "-q"]);
        t.write("a.txt", "a\n");
        let v = changes(t.s());
        assert_eq!((v.base.as_str(), names(&v)), ("nothing committed yet", vec![("a.txt", "new")]));
        assert_eq!(changes("").state, "no_folder");
    }
}

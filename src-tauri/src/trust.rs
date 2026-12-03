//! Folder trust. A project folder is untrusted until the user says otherwise, and in an untrusted
//! folder nothing the folder itself contains may run: no hooks, MCP servers, plugins or project
//! instructions, and no commands or edits. Runners there only read and plan.
//!
//! Trust is kept in routee's own config (never in the project), as canonical paths, and covers
//! the folder and everything below it.

use crate::config::Config;
use std::path::{Path, PathBuf};

/// The real, absolute form of `p`: symlinks resolved, and on Windows without the `\\?\` prefix
/// so it compares with paths written the ordinary way. None when the folder doesn't exist.
pub fn canonical(p: &str) -> Option<PathBuf> {
    if p.trim().is_empty() {
        return None;
    }
    let c = std::fs::canonicalize(p).ok()?;
    Some(strip_verbatim(c))
}

pub(crate) fn strip_verbatim(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    p
}

/// Windows paths compare without regard to case; elsewhere they compare exactly.
pub(crate) fn key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

pub(crate) fn covers(root: &Path, p: &Path) -> bool {
    let (r, p) = (key(root), key(p));
    p == r || p.starts_with(&format!("{r}/"))
}

/// The trusted entry that covers `cwd`, if any.
pub fn trusted_by(cfg: &Config, cwd: &str) -> Option<String> {
    let dir = canonical(cwd)?;
    cfg.trusted_folders
        .iter()
        .find(|t| canonical(t).is_some_and(|root| covers(&root, &dir)))
        .cloned()
}

pub fn is_trusted(cfg: &Config, cwd: &str) -> bool {
    trusted_by(cfg, cwd).is_some()
}

/// Folders too broad to trust in one go: a drive or filesystem root, the home folder, or a
/// folder that contains the home folder. Trusting one would trust every project under it.
fn too_broad(dir: &Path) -> bool {
    if dir.parent().is_none() {
        return true;
    }
    match dirs::home_dir().and_then(|h| canonical(&h.to_string_lossy())) {
        Some(home) => covers(dir, &home),
        None => false,
    }
}

/// Adds `cwd` to the trusted folders. Returns the canonical path that was stored.
pub fn trust(cfg: &mut Config, cwd: &str) -> Result<String, String> {
    let dir = canonical(cwd).ok_or_else(|| format!("folder not found: {cwd}"))?;
    if too_broad(&dir) {
        return Err(format!(
            "{} is too broad to trust: it would trust every project under it. Trust the project folder itself.",
            dir.display()
        ));
    }
    let s = dir.to_string_lossy().into_owned();
    if !cfg.trusted_folders.iter().any(|t| canonical(t).is_some_and(|c| key(&c) == key(&dir))) {
        cfg.trusted_folders.push(s.clone());
    }
    Ok(s)
}

/// Removes whichever entries make `cwd` trusted, so it is untrusted afterwards.
/// Returns the entries removed (an entry for a parent folder untrusts its other projects too).
pub fn untrust(cfg: &mut Config, cwd: &str) -> Vec<String> {
    let dir = canonical(cwd).unwrap_or_else(|| PathBuf::from(cwd));
    let mut removed = vec![];
    cfg.trusted_folders.retain(|t| {
        let root = canonical(t).unwrap_or_else(|| PathBuf::from(t));
        if covers(&root, &dir) {
            removed.push(t.clone());
            false
        } else {
            true
        }
    });
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("routee-trust-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("proj").join("sub")).unwrap();
        std::fs::create_dir_all(d.join("proj-other")).unwrap();
        d
    }

    #[test]
    fn untrusted_by_default_and_trust_covers_subfolders() {
        let d = tmp();
        let proj = d.join("proj").to_string_lossy().into_owned();
        let sub = d.join("proj").join("sub").to_string_lossy().into_owned();
        let other = d.join("proj-other").to_string_lossy().into_owned();
        let mut cfg = Config::default();
        assert!(!is_trusted(&cfg, &proj));
        trust(&mut cfg, &proj).unwrap();
        assert!(is_trusted(&cfg, &proj));
        assert!(is_trusted(&cfg, &sub));
        // A sibling whose name merely starts with the trusted name is not covered.
        assert!(!is_trusted(&cfg, &other));
        // Trusting twice stores it once.
        trust(&mut cfg, &proj).unwrap();
        assert_eq!(cfg.trusted_folders.len(), 1);
    }

    #[test]
    fn dot_dot_and_missing_folders_are_not_trusted() {
        let d = tmp();
        let proj = d.join("proj").to_string_lossy().into_owned();
        let mut cfg = Config::default();
        trust(&mut cfg, &proj).unwrap();
        // `proj/..` is the parent, which is not trusted.
        assert!(!is_trusted(&cfg, &d.join("proj").join("..").to_string_lossy()));
        assert!(!is_trusted(&cfg, &d.join("proj").join("missing").to_string_lossy()));
        assert!(!is_trusted(&cfg, ""));
    }

    #[test]
    fn untrust_removes_the_covering_entry() {
        let d = tmp();
        let proj = d.join("proj").to_string_lossy().into_owned();
        let sub = d.join("proj").join("sub").to_string_lossy().into_owned();
        let mut cfg = Config::default();
        trust(&mut cfg, &proj).unwrap();
        assert_eq!(untrust(&mut cfg, &sub).len(), 1);
        assert!(!is_trusted(&cfg, &proj));
    }

    #[test]
    fn home_and_roots_are_too_broad() {
        let mut cfg = Config::default();
        let home = dirs::home_dir().unwrap().to_string_lossy().into_owned();
        assert!(trust(&mut cfg, &home).is_err());
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        assert!(trust(&mut cfg, root).is_err());
        assert!(cfg.trusted_folders.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_and_slashes_do_not_matter() {
        let d = tmp();
        let proj = d.join("proj").to_string_lossy().into_owned();
        let mut cfg = Config::default();
        trust(&mut cfg, &proj).unwrap();
        assert!(is_trusted(&cfg, &proj.to_uppercase()));
        assert!(is_trusted(&cfg, &proj.replace('\\', "/")));
    }
}

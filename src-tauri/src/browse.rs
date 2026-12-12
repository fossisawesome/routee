//! Directory listings for routee's own file picker (src/components/PathPicker.svelte). Read-only: it
//! names what is in a folder and nothing else. Saving still goes through the system's dialog (lib.rs),
//! so the page never names a path to write.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// More than this in one folder is cut off; the picker's search narrows it down.
const MAX: usize = 5000;

#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub hidden: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Root {
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Debug)]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// Cut off at `MAX`.
    pub truncated: bool,
    pub roots: Vec<Root>,
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[cfg(windows)]
fn is_hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    name.starts_with('.') || meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

/// The places worth jumping to: the user's folders, then the drives.
pub fn roots() -> Vec<Root> {
    let mut out = Vec::new();
    let mut add = |name: &str, p: Option<PathBuf>| {
        if let Some(p) = p.filter(|p| p.is_dir()) {
            out.push(Root { name: name.into(), path: text(&p) });
        }
    };
    add("Home", dirs::home_dir());
    add("Desktop", dirs::desktop_dir());
    add("Documents", dirs::document_dir());
    add("Downloads", dirs::download_dir());
    #[cfg(windows)]
    // Not A: and B:, which can make a reader spin up.
    for letter in 'C'..='Z' {
        let drive = PathBuf::from(format!("{letter}:\\"));
        if drive.exists() {
            out.push(Root { name: format!("{letter}:"), path: text(&drive) });
        }
    }
    #[cfg(not(windows))]
    add("Computer", Some(PathBuf::from("/")));
    out
}

/// Lists a folder: folders first, then files, each by name without regard to case. No path means the
/// home folder. A path to a file lists the folder it is in.
pub fn list(path: Option<&str>) -> Result<Listing, String> {
    let roots = roots();
    let mut dir = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => dirs::home_dir().or_else(|| roots.first().map(|r| PathBuf::from(&r.path))).ok_or("No home folder")?,
    };
    if !dir.is_absolute() {
        return Err(format!("{} isn't a full path", dir.display()));
    }
    if dir.is_file() {
        dir = dir.parent().map(Path::to_path_buf).unwrap_or(dir);
    }
    let read = std::fs::read_dir(&dir).map_err(|e| format!("Can't open {}: {e}", dir.display()))?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut truncated = false;
    for item in read.flatten() {
        if entries.len() >= MAX {
            truncated = true;
            break;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        // Follows links, so a link to a folder opens like one. A broken one is skipped.
        let Ok(meta) = std::fs::metadata(item.path()) else { continue };
        entries.push(Entry { hidden: is_hidden(&name, &meta), dir: meta.is_dir(), path: text(&item.path()), name });
    }
    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(Listing { parent: dir.parent().map(text), path: text(&dir), entries, truncated, roots })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("routee-browse-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn folders_come_first_then_files_by_name_without_case() {
        let d = scratch("order");
        std::fs::create_dir(d.join("b")).unwrap();
        std::fs::create_dir(d.join("A")).unwrap();
        std::fs::write(d.join("c.txt"), "").unwrap();
        std::fs::write(d.join("B.txt"), "").unwrap();
        let l = list(Some(&text(&d))).unwrap();
        let names: Vec<_> = l.entries.iter().map(|e| (e.name.as_str(), e.dir)).collect();
        assert_eq!(names, [("A", true), ("b", true), ("B.txt", false), ("c.txt", false)]);
        assert_eq!(l.parent, d.parent().map(text));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn dot_files_are_marked_hidden() {
        let d = scratch("hidden");
        std::fs::write(d.join(".env"), "").unwrap();
        std::fs::write(d.join("a.txt"), "").unwrap();
        let l = list(Some(&text(&d))).unwrap();
        let hidden: Vec<_> = l.entries.iter().map(|e| (e.name.as_str(), e.hidden)).collect();
        assert_eq!(hidden, [(".env", true), ("a.txt", false)]);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_file_lists_the_folder_it_is_in() {
        let d = scratch("file");
        std::fs::write(d.join("x.txt"), "").unwrap();
        let l = list(Some(&text(&d.join("x.txt")))).unwrap();
        assert_eq!(l.path, text(&d));
        assert_eq!(l.entries.len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_relative_or_missing_path_is_an_error() {
        assert!(list(Some("some/where")).is_err());
        let d = scratch("gone");
        std::fs::remove_dir_all(&d).unwrap();
        assert!(list(Some(&text(&d))).is_err());
    }

    #[test]
    fn no_path_means_home() {
        let l = list(None).unwrap();
        assert_eq!(Some(l.path), dirs::home_dir().map(|h| text(&h)));
        assert!(!l.roots.is_empty());
    }
}

//! Files the phone uploads to go with a prompt. The phone never names a PC path: each upload is
//! written under routee's own folder with a name made safe here, and a send refers to it by id.
//! The limits are the desktop's (images 10 MB, text files 256 KB) with a cap on what one phone
//! holds.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_FILES: usize = 8;
pub const MAX_TOTAL: u64 = 20 * 1024 * 1024;
pub const MAX_TEXT: u64 = 256 * 1024;
pub const MAX_IMAGE: u64 = 10 * 1024 * 1024;
const NAME_CHARS: usize = 80;

struct Held {
    path: PathBuf,
    size: u64,
    got: u64,
    image: bool,
    done: bool,
}

/// One phone's uploads.
pub struct Uploads {
    root: PathBuf,
    files: HashMap<String, Held>,
}

/// The last part of `name`, with only letters, digits and `._ -` left, no leading dots, cut to
/// 80 characters; "file" when nothing is left.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let kept: String = last.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') { c } else { '_' }).collect();
    let kept = kept.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    // Keep the end, which has the extension.
    let skip = kept.chars().count().saturating_sub(NAME_CHARS);
    let kept: String = kept.chars().skip(skip).collect();
    if kept.is_empty() { "file".into() } else { kept }
}

fn is_image(name: &str) -> bool {
    matches!(name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
}

/// Whether the bytes begin the way their kind of image does.
fn looks_like_image(name: &str, head: &[u8]) -> bool {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => head.starts_with(&[0x89, b'P', b'N', b'G']),
        Some("jpg" | "jpeg") => head.starts_with(&[0xFF, 0xD8, 0xFF]),
        Some("gif") => head.starts_with(b"GIF8"),
        Some("webp") => head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP",
        _ => false,
    }
}

impl Uploads {
    pub fn new(root: &Path) -> Self {
        Uploads { root: root.to_path_buf(), files: HashMap::new() }
    }

    /// Begins an upload and returns its id.
    pub fn start(&mut self, name: &str, size: u64) -> Result<String, String> {
        let name = safe_name(name);
        let image = is_image(&name);
        if size == 0 {
            return Err("That file is empty.".into());
        }
        if image && size > MAX_IMAGE {
            return Err("Images can be up to 10 MB.".into());
        }
        if !image && size > MAX_TEXT {
            return Err("Only images (png, jpg, gif, webp) and text files up to 256 KB can be attached.".into());
        }
        if self.files.len() >= MAX_FILES {
            return Err("That's as many files as one prompt takes.".into());
        }
        if self.files.values().map(|f| f.size).sum::<u64>() + size > MAX_TOTAL {
            return Err("That's more than one prompt takes in all.".into());
        }
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let id = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
        let path = self.root.join(format!("{id}-{name}"));
        std::fs::File::create(&path).map_err(|e| e.to_string())?;
        self.files.insert(id.clone(), Held { path, size, got: 0, image, done: false });
        Ok(id)
    }

    /// Adds the next bytes. A file that grows past what it said is dropped.
    pub fn chunk(&mut self, id: &str, bytes: &[u8]) -> Result<(), String> {
        let Some(f) = self.files.get_mut(id).filter(|f| !f.done) else {
            return Err("That upload isn't open.".into());
        };
        if f.got + bytes.len() as u64 > f.size {
            self.drop_one(id);
            return Err("That file is bigger than it said.".into());
        }
        let wrote = std::fs::OpenOptions::new().append(true).open(&f.path).and_then(|mut file| file.write_all(bytes));
        match wrote {
            Ok(()) => {
                f.got += bytes.len() as u64;
                Ok(())
            }
            Err(e) => {
                self.drop_one(id);
                Err(e.to_string())
            }
        }
    }

    /// Checks what arrived. A file that fails is removed.
    pub fn finish(&mut self, id: &str) -> Result<(), String> {
        let Some(f) = self.files.get(id).filter(|f| !f.done) else {
            return Err("That upload isn't open.".into());
        };
        let bytes = std::fs::read(&f.path).map_err(|e| e.to_string())?;
        let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ok = if bytes.len() as u64 != f.size {
            Err("That file didn't arrive whole.")
        } else if f.image && !looks_like_image(&name, &bytes) {
            Err("That isn't the kind of image its name says.")
        } else if !f.image && std::str::from_utf8(&bytes).is_err() {
            Err("Only images (png, jpg, gif, webp) and text files can be attached.")
        } else {
            Ok(())
        };
        match ok {
            Ok(()) => {
                if let Some(f) = self.files.get_mut(id) {
                    f.done = true;
                }
                Ok(())
            }
            Err(why) => {
                self.drop_one(id);
                Err(why.into())
            }
        }
    }

    /// Where a finished upload is, for the engine.
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        self.files.get(id).filter(|f| f.done).map(|f| f.path.clone())
    }

    /// Forgets an upload and deletes its file.
    pub fn drop_one(&mut self, id: &str) {
        if let Some(f) = self.files.remove(id) {
            let _ = std::fs::remove_file(f.path);
        }
    }

    /// Forgets uploads whose files something else deletes (a send took them).
    pub fn release(&mut self, ids: &[String]) {
        for id in ids {
            self.files.remove(id);
        }
    }

    /// Deletes everything this phone uploaded.
    pub fn clear(&mut self) {
        let ids: Vec<String> = self.files.keys().cloned().collect();
        for id in ids {
            self.drop_one(&id);
        }
    }
}

/// Removes every leftover under `root`: from a run that ended with uploads still held.
pub fn wipe(root: &Path) {
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("routee-upload-test-{tag}-{}", uuid::Uuid::new_v4().simple()));
        d
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3, 4];

    fn upload(u: &mut Uploads, name: &str, bytes: &[u8]) -> Result<String, String> {
        let id = u.start(name, bytes.len() as u64)?;
        for part in bytes.chunks(3) {
            u.chunk(&id, part)?;
        }
        u.finish(&id)?;
        Ok(id)
    }

    #[test]
    fn names_are_made_safe_and_stay_inside_the_folder() {
        assert_eq!(safe_name("..\\..\\evil.png"), "evil.png");
        assert_eq!(safe_name("/etc/passwd"), "passwd");
        assert_eq!(safe_name("a<b>:c?.txt"), "a_b__c_.txt");
        assert_eq!(safe_name("...."), "file");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name(" .hidden "), "hidden");
        let long = format!("{}.png", "x".repeat(500));
        let short = safe_name(&long);
        assert!(short.chars().count() <= 80 && short.ends_with(".png"), "{short}");
        let root = dir("names");
        let mut u = Uploads::new(&root);
        let id = upload(&mut u, "..\\..\\con.png", PNG).unwrap();
        let p = u.path(&id).unwrap();
        assert!(p.starts_with(&root) && p.file_name().unwrap().to_string_lossy().ends_with("-con.png"), "{p:?}");
        u.clear();
        wipe(&root);
    }

    #[test]
    fn a_good_upload_is_kept_until_it_is_dropped_or_cleared() {
        let root = dir("good");
        let mut u = Uploads::new(&root);
        let text = upload(&mut u, "notes.txt", b"hello there").unwrap();
        let image = upload(&mut u, "a.PNG", PNG).unwrap();
        assert_eq!(std::fs::read(u.path(&text).unwrap()).unwrap(), b"hello there");
        let p = u.path(&image).unwrap();
        u.drop_one(&image);
        assert!(!p.exists() && u.path(&image).is_none());
        let kept = u.path(&text).unwrap();
        u.clear();
        assert!(!kept.exists());
        wipe(&root);
    }

    #[test]
    fn what_arrives_must_match_what_was_said() {
        let root = dir("bad");
        let mut u = Uploads::new(&root);
        // Shorter than it said.
        let id = u.start("a.txt", 10).unwrap();
        u.chunk(&id, b"abc").unwrap();
        let p = u.files[&id].path.clone();
        assert_eq!(u.finish(&id), Err("That file didn't arrive whole.".into()));
        assert!(!p.exists());
        // Longer than it said.
        let id = u.start("a.txt", 2).unwrap();
        assert_eq!(u.chunk(&id, b"abc"), Err("That file is bigger than it said.".into()));
        assert_eq!(u.chunk(&id, b"a"), Err("That upload isn't open.".into()));
        // An image that isn't, and text that isn't.
        assert_eq!(upload(&mut u, "x.png", b"not a picture"), Err("That isn't the kind of image its name says.".into()));
        assert_eq!(upload(&mut u, "x.txt", &[0xFF, 0xFE, 0x00, 0x80]), Err("Only images (png, jpg, gif, webp) and text files can be attached.".into()));
        // Unknown ids, and chunks after the end.
        assert_eq!(u.chunk("nope", b"a"), Err("That upload isn't open.".into()));
        let id = upload(&mut u, "ok.txt", b"fine").unwrap();
        assert_eq!(u.chunk(&id, b"more"), Err("That upload isn't open.".into()));
        assert_eq!(u.finish(&id), Err("That upload isn't open.".into()));
        // Not finished: not for the engine.
        let open = u.start("open.txt", 4).unwrap();
        assert!(u.path(&open).is_none());
        u.clear();
        wipe(&root);
    }

    #[test]
    fn the_desktops_limits_and_a_cap_per_phone_hold() {
        let root = dir("caps");
        let mut u = Uploads::new(&root);
        assert_eq!(u.start("a.txt", 0), Err("That file is empty.".into()));
        assert!(u.start("big.png", MAX_IMAGE + 1).is_err());
        assert!(u.start("big.txt", MAX_TEXT + 1).is_err());
        assert!(u.start("movie.mp4", MAX_TEXT + 1).is_err());
        let held: Vec<_> = (0..MAX_FILES).map(|i| u.start(&format!("{i}.txt"), 5).unwrap()).collect();
        assert_eq!(u.start("one-more.txt", 5), Err("That's as many files as one prompt takes.".into()));
        u.drop_one(&held[0]);
        assert!(u.start("again.txt", 5).is_ok());
        u.clear();
        // Three big images are over the total.
        assert!(u.start("1.png", MAX_IMAGE).is_ok() && u.start("2.png", MAX_IMAGE).is_ok());
        assert_eq!(u.start("3.png", 1), Err("That's more than one prompt takes in all.".into()));
        u.clear();
        wipe(&root);
    }

    #[test]
    fn a_released_upload_is_left_for_the_turn_to_delete() {
        let root = dir("release");
        let mut u = Uploads::new(&root);
        let id = upload(&mut u, "a.txt", b"hi").unwrap();
        let p = u.path(&id).unwrap();
        u.release(&[id.clone()]);
        assert!(u.path(&id).is_none() && p.exists());
        u.clear();
        assert!(p.exists());
        wipe(&root);
        assert!(!p.exists());
    }
}

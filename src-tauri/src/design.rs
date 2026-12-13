//! routee design: a canvas of HTML artboards that people and agents work on together.
//!
//! Everything lives in plain files under `<project>/.routee/design/`, so any agent can use it:
//! Claude through the `mcp__routee__design_*` tools, other models by editing the files directly.
//!
//! ```text
//! .routee/design/
//!   canvas.json        artboards (id, name, file, x, y, w, h) and comments
//!   tokens.css         shared design tokens (CSS variables), inlined into every artboard
//!   boards/<id>.html   one artboard each: a full document or a body fragment
//! ```

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Artboard {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Comment {
    pub id: String,
    pub artboard: String,
    /// Position inside the artboard, in artboard pixels.
    pub x: f64,
    pub y: f64,
    pub text: String,
    #[serde(default = "you")]
    pub author: String,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default)]
    pub reply: String,
    #[serde(default)]
    pub created: i64,
}

fn you() -> String {
    "you".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Canvas {
    #[serde(default)]
    pub artboards: Vec<Artboard>,
    #[serde(default)]
    pub comments: Vec<Comment>,
}

pub const DEFAULT_TOKENS: &str = r#"/* Shared design tokens. Every artboard gets this file inlined, so use var(--...) in boards. */
:root {
  --bg: #ffffff;
  --surface: #f6f7f9;
  --border: #e3e6ea;
  --text: #15181d;
  --muted: #5d6673;
  --accent: #e8743b;
  --accent-text: #ffffff;
  --ok: #2f9e6a;
  --warn: #c98a12;
  --danger: #d4483b;
  --radius: 8px;
  --space: 8px;
  --font: ui-sans-serif, system-ui, "Segoe UI", Roboto, sans-serif;
  --mono: ui-monospace, "Cascadia Code", Consolas, monospace;
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--text); font: 15px/1.5 var(--font); }
"#;

pub fn dir(cwd: &str) -> PathBuf {
    Path::new(cwd).join(".routee").join("design")
}

fn canvas_path(cwd: &str) -> PathBuf {
    dir(cwd).join("canvas.json")
}

fn tokens_path(cwd: &str) -> PathBuf {
    dir(cwd).join("tokens.css")
}

fn board_path(cwd: &str, id: &str) -> PathBuf {
    dir(cwd).join("boards").join(format!("{id}.html"))
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Ids are short slugs, so they are safe in file names.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').chars().take(40).collect::<String>();
    if s.is_empty() { "board".into() } else { s }
}

fn unique_id(c: &Canvas, base: &str) -> String {
    let base = slug(base);
    if !c.artboards.iter().any(|a| a.id == base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !c.artboards.iter().any(|a| &a.id == id)).unwrap()
}

/// Loads the canvas, creating the folder on first use. Older `.routee/designs/*.html`
/// mockups are imported as artboards the first time.
pub fn load(cwd: &str) -> Result<Canvas> {
    let p = canvas_path(cwd);
    if p.exists() {
        let text = std::fs::read_to_string(&p)?;
        let mut c: Canvas = serde_json::from_str(&text).context("canvas.json is not valid")?;
        // Agents editing files by hand may leave a board without a file or vice versa.
        c.artboards.retain(|a| valid_id(&a.id));
        return Ok(c);
    }
    let mut c = Canvas::default();
    let legacy = Path::new(cwd).join(".routee").join("designs");
    if let Ok(rd) = std::fs::read_dir(&legacy) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("html") {
                continue;
            }
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("board").to_string();
            if let Ok(html) = std::fs::read_to_string(&path) {
                let _ = write_board(cwd, &mut c, None, &name, 1280.0, 800.0, &html);
            }
        }
    }
    Ok(c)
}

pub fn save(cwd: &str, c: &Canvas) -> Result<()> {
    std::fs::create_dir_all(dir(cwd).join("boards"))?;
    if !tokens_path(cwd).exists() {
        std::fs::write(tokens_path(cwd), DEFAULT_TOKENS)?;
    }
    crate::config::write_whole(&canvas_path(cwd), &serde_json::to_vec_pretty(c)?)?;
    Ok(())
}

pub fn tokens(cwd: &str) -> String {
    std::fs::read_to_string(tokens_path(cwd)).unwrap_or_else(|_| DEFAULT_TOKENS.to_string())
}

pub fn set_tokens(cwd: &str, css: &str) -> Result<()> {
    let c = load(cwd)?;
    save(cwd, &c)?;
    std::fs::write(tokens_path(cwd), css)?;
    Ok(())
}

pub fn read_board(cwd: &str, id: &str) -> Result<String> {
    if !valid_id(id) {
        bail!("bad artboard id {id:?}");
    }
    std::fs::read_to_string(board_path(cwd, id)).with_context(|| format!("no artboard {id}"))
}

/// Creates an artboard, or replaces one when `id` names an existing board.
/// New boards are placed to the right of the rightmost board.
pub fn write_board(cwd: &str, c: &mut Canvas, id: Option<&str>, name: &str, w: f64, h: f64, html: &str) -> Result<String> {
    let w = w.clamp(120.0, 4000.0);
    let h = h.clamp(120.0, 8000.0);
    let existing = id.and_then(|id| c.artboards.iter_mut().find(|a| a.id == id));
    let id = match existing {
        Some(a) => {
            if !name.trim().is_empty() {
                a.name = name.trim().to_string();
            }
            a.w = w;
            a.h = h;
            a.id.clone()
        }
        None => {
            let id = match id {
                Some(i) if valid_id(i) => i.to_string(),
                _ => unique_id(c, if name.trim().is_empty() { "board" } else { name }),
            };
            let x = c.artboards.iter().map(|a| a.x + a.w).fold(0.0_f64, f64::max);
            let x = if c.artboards.is_empty() { 0.0 } else { x + 80.0 };
            c.artboards.push(Artboard { id: id.clone(), name: name.trim().to_string(), x, y: 0.0, w, h, note: String::new() });
            id
        }
    };
    save(cwd, c)?;
    std::fs::write(board_path(cwd, &id), html)?;
    Ok(id)
}

/// Replaces `old` with `new` in an artboard. `old` must occur exactly once.
pub fn edit_board(cwd: &str, id: &str, old: &str, new: &str) -> Result<()> {
    let html = read_board(cwd, id)?;
    match html.matches(old).count() {
        0 => bail!("old text not found in {id}"),
        1 => {}
        n => bail!("old text occurs {n} times in {id}; include more context"),
    }
    std::fs::write(board_path(cwd, id), html.replacen(old, new, 1))?;
    Ok(())
}

pub fn duplicate(cwd: &str, c: &mut Canvas, id: &str, name: &str) -> Result<String> {
    let src = c.artboards.iter().find(|a| a.id == id).cloned().ok_or_else(|| anyhow!("no artboard {id}"))?;
    let html = read_board(cwd, id)?;
    let name = if name.trim().is_empty() { format!("{} variant", src.name) } else { name.to_string() };
    let new_id = unique_id(c, &name);
    // Variants go below the source so they read as alternatives to it.
    let below = c
        .artboards
        .iter()
        .filter(|a| (a.x - src.x).abs() < 1.0)
        .map(|a| a.y + a.h)
        .fold(src.y + src.h, f64::max);
    c.artboards.push(Artboard { id: new_id.clone(), name, x: src.x, y: below + 80.0, w: src.w, h: src.h, note: String::new() });
    save(cwd, c)?;
    std::fs::write(board_path(cwd, &new_id), html)?;
    Ok(new_id)
}

pub fn remove(cwd: &str, c: &mut Canvas, id: &str) -> Result<()> {
    c.artboards.retain(|a| a.id != id);
    c.comments.retain(|m| m.artboard != id);
    save(cwd, c)?;
    if valid_id(id) {
        let _ = std::fs::remove_file(board_path(cwd, id));
    }
    Ok(())
}

pub fn add_comment(cwd: &str, c: &mut Canvas, artboard: &str, x: f64, y: f64, text: &str) -> Result<String> {
    if !c.artboards.iter().any(|a| a.id == artboard) {
        bail!("no artboard {artboard}");
    }
    let id = format!("c{}", c.comments.iter().filter_map(|m| m.id.trim_start_matches('c').parse::<u32>().ok()).max().unwrap_or(0) + 1);
    c.comments.push(Comment {
        id: id.clone(),
        artboard: artboard.into(),
        x,
        y,
        text: text.trim().into(),
        author: you(),
        resolved: false,
        reply: String::new(),
        created: now(),
    });
    save(cwd, c)?;
    Ok(id)
}

pub fn resolve_comment(cwd: &str, c: &mut Canvas, id: &str, reply: &str, resolved: bool) -> Result<()> {
    let m = c.comments.iter_mut().find(|m| m.id == id).ok_or_else(|| anyhow!("no comment {id}"))?;
    m.resolved = resolved;
    if !reply.trim().is_empty() {
        m.reply = reply.trim().into();
    }
    save(cwd, c)
}

/// A full HTML document for the preview frame, with the tokens inlined first so the
/// board's own styles can override them.
pub fn render(cwd: &str, id: &str) -> Result<String> {
    let html = read_board(cwd, id)?;
    let style = format!("<style data-routee-tokens>\n{}\n</style>", tokens(cwd));
    let lower = html.to_ascii_lowercase();
    Ok(if let Some(i) = lower.find("<head>") {
        let at = i + "<head>".len();
        format!("{}{}{}", &html[..at], style, &html[at..])
    } else if let Some(i) = lower.find("<html") {
        let at = html[i..].find('>').map(|j| i + j + 1).unwrap_or(i);
        format!("{}<head>{}</head>{}", &html[..at], style, &html[at..])
    } else {
        format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\">{style}</head><body>{html}</body></html>")
    })
}

/// Latest change time of anything in the design folder, for live reload.
pub fn stamp(cwd: &str) -> u64 {
    fn walk(p: &Path, best: &mut u64) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let Ok(m) = e.metadata() else { continue };
                if m.is_dir() {
                    walk(&e.path(), best);
                } else if let Ok(t) = m.modified() {
                    let ms = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
                    *best = (*best).max(ms);
                }
            }
        }
    }
    let mut best = 0;
    walk(&dir(cwd), &mut best);
    best
}

/// The canvas as text, for agents.
pub fn overview(cwd: &str) -> Result<String> {
    let c = load(cwd)?;
    let mut out = format!("Design folder: {}\n\nArtboards ({}):\n", dir(cwd).display(), c.artboards.len());
    if c.artboards.is_empty() {
        out.push_str("  (none yet)\n");
    }
    for a in &c.artboards {
        out.push_str(&format!("  - {} \"{}\" {}x{} at ({}, {}) · file boards/{}.html\n", a.id, a.name, a.w, a.h, a.x, a.y, a.id));
    }
    let open: Vec<&Comment> = c.comments.iter().filter(|m| !m.resolved).collect();
    out.push_str(&format!("\nOpen comments ({}):\n", open.len()));
    if open.is_empty() {
        out.push_str("  (none)\n");
    }
    for m in open {
        out.push_str(&format!("  - {} on {} at ({:.0}, {:.0}): {}\n", m.id, m.artboard, m.x, m.y, m.text));
    }
    out.push_str("\nTokens (tokens.css, inlined into every artboard):\n");
    out.push_str(&tokens(cwd));
    Ok(out)
}

/// Instructions for whichever agent the router picks. Claude gets the MCP tools; other agents
/// get the file layout and edit files directly.
pub fn agent_brief(cwd: &str, selected: Option<&str>, request: &str) -> Result<String> {
    let c = load(cwd)?;
    save(cwd, &c)?;
    let mut s = String::from(
        "[routee design] You are working on the routee design canvas for this project.\n\
         It is a set of HTML artboards under .routee/design/:\n\
         - canvas.json lists artboards {id, name, x, y, w, h, note} and comments {id, artboard, x, y, text, resolved, reply}\n\
         - tokens.css holds shared CSS variables; it is inlined into every artboard, so style with var(--...)\n\
         - boards/<id>.html is one artboard (a full document or a body fragment)\n\
         If you have the mcp__routee__design_* tools, use them (design_overview, design_read, design_write, design_edit, \
         design_duplicate, design_tokens, design_resolve_comment). Otherwise edit those files directly and keep canvas.json valid.\n\
         Rules for artboards: inline <style> only; no JavaScript, external fonts, images or network requests; \
         real, specific copy; accessible markup (real buttons and labels, 4.5:1 contrast); lay out for the artboard's width.\n\
         When you address a comment, resolve it with a one-line reply.\n\n",
    );
    s.push_str(&overview(cwd)?);
    if let Some(id) = selected.filter(|id| c.artboards.iter().any(|a| &a.id == id)) {
        s.push_str(&format!("\nThe user has artboard `{id}` selected; the request is about it unless it says otherwise.\n"));
    }
    s.push_str("\nRequest:\n");
    s.push_str(request);
    s.push_str("\n\nWhen done, reply with one or two lines saying what changed.");
    Ok(s)
}

const REQUEST_MARK: &str = "\nRequest:\n";
const TAIL_MARK: &str = "\n\nWhen done,";

/// Splits a design brief made by `agent_brief` into (everything before the request,
/// the request, everything after it). None for ordinary prompts.
pub fn split_brief(prompt: &str) -> Option<(String, String, String)> {
    if !prompt.starts_with("[routee design]") {
        return None;
    }
    let start = prompt.find(REQUEST_MARK)? + REQUEST_MARK.len();
    let end = prompt.rfind(TAIL_MARK).filter(|e| *e >= start)?;
    Some((prompt[..start].to_string(), prompt[start..end].to_string(), prompt[end..].to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> String {
        let d = std::env::temp_dir().join(format!("routee-design-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn create_edit_duplicate_and_comment() {
        let cwd = tmp();
        let mut c = load(&cwd).unwrap();
        let a = write_board(&cwd, &mut c, None, "Settings Page", 1440.0, 900.0, "<h1>Settings</h1>").unwrap();
        assert_eq!(a, "settings-page");
        let b = write_board(&cwd, &mut c, None, "Settings Page", 390.0, 844.0, "<h1>Mobile</h1>").unwrap();
        assert_eq!(b, "settings-page-2");
        // The second board sits to the right of the first.
        assert_eq!(c.artboards[1].x, 1440.0 + 80.0);

        edit_board(&cwd, &a, "Settings", "Preferences").unwrap();
        assert_eq!(read_board(&cwd, &a).unwrap(), "<h1>Preferences</h1>");
        assert!(edit_board(&cwd, &a, "missing", "x").is_err());

        let v = duplicate(&cwd, &mut c, &a, "").unwrap();
        assert_eq!(v, "settings-page-variant");
        let src = c.artboards.iter().find(|x| x.id == a).unwrap().clone();
        let var = c.artboards.iter().find(|x| x.id == v).unwrap();
        assert_eq!(var.x, src.x);
        assert!(var.y > src.y + src.h);

        let m = add_comment(&cwd, &mut c, &a, 10.0, 20.0, "make the title bigger").unwrap();
        assert_eq!(m, "c1");
        resolve_comment(&cwd, &mut c, &m, "title is now 32px", true).unwrap();

        let back = load(&cwd).unwrap();
        assert_eq!(back.artboards.len(), 3);
        assert!(back.comments[0].resolved);
        assert!(overview(&cwd).unwrap().contains("settings-page \"Settings Page\" 1440x900"));
        assert!(tokens_path(&cwd).exists());

        remove(&cwd, &mut c, &a).unwrap();
        assert!(load(&cwd).unwrap().comments.is_empty());
    }

    #[test]
    fn render_inlines_tokens() {
        let cwd = tmp();
        let mut c = load(&cwd).unwrap();
        let a = write_board(&cwd, &mut c, None, "frag", 600.0, 400.0, "<p>hi</p>").unwrap();
        let r = render(&cwd, &a).unwrap();
        assert!(r.starts_with("<!DOCTYPE html>") && r.contains("--accent") && r.contains("<body><p>hi</p></body>"));
        let b = write_board(&cwd, &mut c, None, "doc", 600.0, 400.0, "<!doctype html><html><head><title>x</title></head><body></body></html>").unwrap();
        let r = render(&cwd, &b).unwrap();
        assert!(r.find("data-routee-tokens").unwrap() < r.find("<title>").unwrap());
    }

    #[test]
    fn brief_round_trips_the_request() {
        let cwd = tmp();
        let b = agent_brief(&cwd, None, "/opus add an empty state").unwrap();
        let (head, req, tail) = split_brief(&b).unwrap();
        assert_eq!(req, "/opus add an empty state");
        assert_eq!(format!("{head}{req}{tail}"), b);
        assert!(split_brief("plain prompt").is_none());
    }

    #[test]
    fn ids_are_safe() {
        assert!(valid_id("a-1"));
        assert!(!valid_id("../x"));
        assert!(!valid_id("A"));
        assert_eq!(slug("  Hello, World!! "), "hello-world");
        assert_eq!(slug("!!!"), "board");
    }

    #[test]
    fn legacy_mockups_are_imported() {
        let cwd = tmp();
        let legacy = Path::new(&cwd).join(".routee").join("designs");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("login.html"), "<p>login</p>").unwrap();
        let c = load(&cwd).unwrap();
        assert_eq!(c.artboards.len(), 1);
        assert_eq!(read_board(&cwd, "login").unwrap(), "<p>login</p>");
    }
}

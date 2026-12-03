//! Themes: five built in, plus any `~/.routee/themes/<name>.toml` the user writes.

use crate::config::routee_home;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub bg: String,
    pub panel: String,
    pub border: String,
    pub fg: String,
    pub dim: String,
    pub accent: String,
    pub accent2: String,
    pub ok: String,
    pub warn: String,
    pub err: String,
    pub font: String,
    #[serde(skip_deserializing)]
    pub builtin: bool,
}

impl Default for Theme {
    fn default() -> Self {
        builtin()[0].clone()
    }
}

#[allow(clippy::too_many_arguments)]
fn t(name: &str, bg: &str, panel: &str, border: &str, fg: &str, dim: &str, accent: &str, accent2: &str, ok: &str, warn: &str, err: &str) -> Theme {
    Theme {
        name: name.into(),
        bg: bg.into(),
        panel: panel.into(),
        border: border.into(),
        fg: fg.into(),
        dim: dim.into(),
        accent: accent.into(),
        accent2: accent2.into(),
        ok: ok.into(),
        warn: warn.into(),
        err: err.into(),
        font: "\"JetBrains Mono\", \"Cascadia Mono\", Consolas, ui-monospace, monospace".into(),
        builtin: true,
    }
}

pub fn builtin() -> Vec<Theme> {
    vec![
        t("ember", "#0d0f12", "#12151a", "#2a2f38", "#d6dae0", "#8b93a1", "#e5a54b", "#c49bff", "#7ec27e", "#e5a54b", "#e06c6c"),
        t("glacier", "#0b1117", "#101a23", "#22313f", "#d3e1ec", "#8aa0b2", "#5fb3c9", "#9db7ff", "#6fcf97", "#f2c46d", "#ef7a7a"),
        t("moss", "#0f120e", "#151a13", "#2b3327", "#dbe3d3", "#94a089", "#a7c957", "#e9c46a", "#a7c957", "#e9c46a", "#e76f51"),
        t("paper", "#f4f1ea", "#ebe6dc", "#cfc7b8", "#1d1f23", "#5c6470", "#9a5200", "#5b3fb0", "#2f7a35", "#8a5a00", "#b3261e"),
        t("mono", "#000000", "#0a0a0a", "#333333", "#e6e6e6", "#9a9a9a", "#ffffff", "#bdbdbd", "#e6e6e6", "#ffffff", "#ffffff"),
    ]
}

pub fn themes_dir() -> PathBuf {
    routee_home().join("themes")
}

fn safe_name(n: &str) -> String {
    n.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

/// Keeps only values that are plain colours, so a theme file cannot inject CSS.
fn valid_colour(c: &str) -> bool {
    let c = c.trim();
    (c.starts_with('#') && (c.len() == 4 || c.len() == 7 || c.len() == 9) && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
        || ((c.starts_with("rgb(") || c.starts_with("rgba(") || c.starts_with("hsl(")) && c.ends_with(')')
            && c.chars().all(|x| x.is_ascii_alphanumeric() || " ,.%()#".contains(x)))
}

fn sanitize(mut th: Theme, fallback: &Theme) -> Theme {
    macro_rules! fix {
        ($($f:ident),*) => { $( if !valid_colour(&th.$f) { th.$f = fallback.$f.clone(); } )* };
    }
    fix!(bg, panel, border, fg, dim, accent, accent2, ok, warn, err);
    if th.font.trim().is_empty() || th.font.contains([';', '{', '}', '<', '>']) {
        th.font = fallback.font.clone();
    }
    th
}

pub fn list() -> Vec<Theme> {
    let mut out = builtin();
    let base = out[0].clone();
    if let Ok(rd) = std::fs::read_dir(themes_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("toml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let Ok(mut th) = toml::from_str::<Theme>(&text) else { continue };
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("custom").to_string();
            if th.name.is_empty() || th.name == base.name {
                th.name = stem;
            }
            th.builtin = false;
            let th = sanitize(th, &base);
            out.retain(|x| x.name != th.name);
            out.push(th);
        }
    }
    out
}

/// Saves a theme as `~/.routee/themes/<name>.toml`.
pub fn save(th: &Theme) -> anyhow::Result<PathBuf> {
    let name = safe_name(&th.name);
    anyhow::ensure!(!name.is_empty(), "theme needs a name");
    std::fs::create_dir_all(themes_dir())?;
    let mut copy = sanitize(th.clone(), &builtin()[0]);
    copy.name = name.clone();
    let path = themes_dir().join(format!("{name}.toml"));
    std::fs::write(&path, toml::to_string_pretty(&copy)?)?;
    Ok(path)
}

/// Latest modification time in the themes folder, polled to reload themes live.
pub fn dir_stamp() -> u128 {
    std::fs::read_dir(themes_dir())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok()?.modified().ok())
                .filter_map(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_colours_are_replaced() {
        let base = builtin()[0].clone();
        let th = Theme { accent: "red;} body{display:none".into(), ..base.clone() };
        assert_eq!(sanitize(th, &base).accent, base.accent);
    }

    #[test]
    fn colour_forms() {
        assert!(valid_colour("#abc"));
        assert!(valid_colour("#aabbcc"));
        assert!(valid_colour("rgb(1, 2, 3)"));
        assert!(!valid_colour("url(x)"));
    }

    #[test]
    fn partial_toml_fills_from_defaults() {
        let th: Theme = toml::from_str("name = \"x\"\naccent = \"#ff0000\"").unwrap();
        assert_eq!(th.bg, "#0d0f12");
        assert_eq!(th.accent, "#ff0000");
    }
}

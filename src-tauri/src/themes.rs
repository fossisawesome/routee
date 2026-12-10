//! Themes: the built-in ones (wisteria first, the default),  plus any `~/.routee/themes/<name>.toml` the user writes.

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
    /// Cards and grouped lists.
    pub surface: String,
    /// UI text.
    pub font: String,
    /// Code, diffs, paths and model ids.
    pub mono: String,
    /// Big numbers and counters (dot-matrix).
    pub display: String,
    #[serde(skip_deserializing)]
    pub builtin: bool,
}

pub const SANS: &str = "-apple-system, \"SF Pro Text\", \"Segoe UI Variable\", \"Segoe UI\", Inter, system-ui, sans-serif";
pub const MONO: &str = "\"JetBrains Mono\", \"Cascadia Mono\", Consolas, ui-monospace, monospace";
pub const DISPLAY: &str = "\"Doto\", \"JetBrains Mono\", \"Cascadia Mono\", Consolas, ui-monospace, monospace";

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
        surface: panel.into(),
        font: SANS.into(),
        mono: MONO.into(),
        display: DISPLAY.into(),
        builtin: true,
    }
}

/// Like `t`, with a `surface` of its own (cards and grouped lists).
#[allow(clippy::too_many_arguments)]
fn ts(name: &str, bg: &str, panel: &str, surface: &str, border: &str, fg: &str, dim: &str, accent: &str, accent2: &str, ok: &str, warn: &str, err: &str) -> Theme {
    Theme { surface: surface.into(), ..t(name, bg, panel, border, fg, dim, accent, accent2, ok, warn, err) }
}

pub fn builtin() -> Vec<Theme> {
    vec![
        ts("wisteria", "#081a15", "#0b211a", "#102a22", "#1f4036", "#e6ede4", "#8fa89c", "#c9a7f0", "#f3e9ff", "#6fcb8e", "#e8b84f", "#f27d72"),
        ts("wisteria-light", "#f3f5ee", "#eaeee3", "#ffffff", "#cbd5c8", "#10291f", "#52695d", "#7340b3", "#0f3b2e", "#1c7540", "#875800", "#b5302a"),
        ts("caput-mortuum", "#1a0e11", "#221317", "#2b191d", "#4a2e33", "#f3e7e2", "#b2979a", "#86e3d3", "#f7ece6", "#9ccb6b", "#e9b35c", "#ff7f73"),
        ts("caput-mortuum-light", "#f7f0ec", "#efe5e0", "#ffffff", "#d9c8c3", "#2b1216", "#74585b", "#0a6f63", "#431c22", "#4a6f14", "#8a5600", "#b92a28"),
        ts("baker-miller", "#160a0e", "#1d0e13", "#261319", "#45242e", "#f8e9ea", "#b5959c", "#ff91af", "#fff6f4", "#7cc994", "#e5b95a", "#ff5a3d"),
        ts("baker-miller-light", "#fff4f3", "#fbe8e8", "#ffffff", "#ebcbd0", "#3a0a18", "#7b5560", "#b0245a", "#4a0d1e", "#23733f", "#865700", "#a63a00"),
        ts("eigengrau", "#16161d", "#1b1b23", "#22222b", "#353541", "#f4f0ec", "#9d9ba6", "#f2a20c", "#f4f0ec", "#74c08a", "#d9d36a", "#f0716b"),
        ts("eigengrau-light", "#f4f0ec", "#ebe6e1", "#ffffff", "#d3ccc6", "#16161d", "#625f68", "#935400", "#16161d", "#2b7540", "#6e6500", "#b3302c"),
        ts("yinmn", "#0b1124", "#10182f", "#16203b", "#2a3860", "#ebeef8", "#97a2c4", "#f6ee8e", "#a9bcff", "#6fcb9a", "#f0a95b", "#ff7e86"),
        ts("yinmn-light", "#f5f6fa", "#ebeef6", "#ffffff", "#cbd3e6", "#141e3f", "#56618a", "#2e4fa0", "#7a6a00", "#1c7350", "#9a4f00", "#b82b3c"),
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
    fix!(bg, panel, border, fg, dim, accent, accent2, ok, warn, err, surface);
    let bad_font = |f: &str| f.trim().is_empty() || f.contains([';', '{', '}', '<', '>']);
    if bad_font(&th.font) {
        th.font = SANS.into();
    }
    if bad_font(&th.mono) {
        th.mono = MONO.into();
    }
    if bad_font(&th.display) {
        th.display = DISPLAY.into();
    }
    th
}

fn is_monospace(font: &str) -> bool {
    const NAMES: &[&str] = &[
        "mono", "consolas", "courier", "iosevka", "menlo", "monaco", "fira code", "source code", "hack",
        "cascadia code", "inconsolata", "jetbrains", "code new roman", "victor", "hasklig", "terminus",
    ];
    let f = font.to_ascii_lowercase();
    NAMES.iter().any(|n| f.contains(n))
}

/// Reads a theme file. Keys it leaves out are filled in: `surface` from its own `panel`, fonts
/// from the defaults. Files from before the `mono` key set a monospace `font` (built-in themes
/// were all mono): that font becomes the code font, and UI text uses the sans default.
pub fn parse(text: &str) -> Option<Theme> {
    let table: toml::Table = toml::from_str(text).ok()?;
    let mut th: Theme = toml::from_str(text).ok()?;
    let has = |k: &str| table.contains_key(k);
    if !has("surface") {
        th.surface = th.panel.clone();
    }
    if !has("mono") {
        if has("font") && is_monospace(&th.font) {
            th.mono = std::mem::replace(&mut th.font, SANS.into());
        } else {
            th.mono = MONO.into();
        }
    }
    if !has("font") {
        th.font = SANS.into();
    }
    if !has("display") {
        th.display = DISPLAY.into();
    }
    Some(th)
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
            let Some(mut th) = parse(&text) else { continue };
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
        assert_eq!(th.bg, "#081a15");
        assert_eq!(th.accent, "#ff0000");
    }

    const OLD: &str = "name = \"old\"\nbg = \"#101010\"\npanel = \"#181818\"\nborder = \"#303030\"\nfg = \"#eeeeee\"\ndim = \"#999999\"\naccent = \"#ff8800\"\naccent2 = \"#88aaff\"\nok = \"#55cc55\"\nwarn = \"#ffcc00\"\nerr = \"#ff5555\"\nfont = \"Consolas, monospace\"\n";

    #[test]
    fn legacy_mono_font_moves_to_mono_key() {
        let th = parse(OLD).unwrap();
        assert_eq!(th.mono, "Consolas, monospace");
        assert_eq!(th.font, SANS);
        assert_eq!(th.bg, "#101010");
        assert_eq!(th.accent, "#ff8800");
    }

    #[test]
    fn a_sans_font_in_an_old_file_is_kept() {
        let th = parse(&OLD.replace("Consolas, monospace", "Inter, sans-serif")).unwrap();
        assert_eq!(th.font, "Inter, sans-serif");
        assert_eq!(th.mono, MONO);
    }

    #[test]
    fn missing_new_keys_filled() {
        let th = parse(OLD).unwrap();
        assert_eq!(th.surface, "#181818", "surface comes from the theme's own panel");
        assert_eq!(th.display, DISPLAY);
    }

    #[test]
    fn wisteria_is_the_default_and_each_palette_has_a_light_twin() {
        let b = builtin();
        assert_eq!(b[0].name, "wisteria");
        assert_eq!(b[0].accent, "#c9a7f0");
        assert_eq!(Theme::default().name, "wisteria");
        for id in ["wisteria", "caput-mortuum", "baker-miller", "eigengrau", "yinmn"] {
            assert!(b.iter().any(|t| t.name == id), "{id}");
            assert!(b.iter().any(|t| t.name == format!("{id}-light")), "{id}-light");
        }
        assert!(b.iter().all(|t| t.name != "nothing"));
    }

    #[test]
    fn theme_names_are_unique() {
        let b = builtin();
        for (i, t) in b.iter().enumerate() {
            assert!(b[i + 1..].iter().all(|u| u.name != t.name), "{} twice", t.name);
        }
    }

    #[test]
    fn new_keys_are_sanitised() {
        let base = builtin()[0].clone();
        let th = Theme { surface: "red;}".into(), mono: "x{".into(), display: "<y>".into(), ..base.clone() };
        let th = sanitize(th, &base);
        assert_eq!(th.surface, base.surface);
        assert_eq!(th.mono, MONO);
        assert_eq!(th.display, DISPLAY);
    }

    fn lum(hex: &str) -> f32 {
        let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
        let ch = |v: u32| {
            let c = v as f32 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch((n >> 16) & 255) + 0.7152 * ch((n >> 8) & 255) + 0.0722 * ch(n & 255)
    }
    fn contrast(a: &str, b: &str) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn common_monospace_fonts_are_recognised() {
        for f in ["Iosevka", "Menlo", "Fira Code", "Source Code Pro", "Hack", "Monaco", "SF Mono", "Cascadia Code", "Inconsolata"] {
            assert!(is_monospace(f), "{f}");
        }
        for f in ["Inter", "Segoe UI", "Helvetica Neue", "system-ui"] {
            assert!(!is_monospace(f), "{f}");
        }
    }

    #[test]
    fn text_contrast_ok() {
        for t in builtin() {
            assert!(contrast(&t.fg, &t.bg) >= 4.5, "{} fg/bg", t.name);
            assert!(contrast(&t.dim, &t.bg) >= 4.5, "{} dim/bg {}", t.name, contrast(&t.dim, &t.bg));
            assert!(contrast(&t.dim, &t.surface) >= 4.5, "{} dim/surface {}", t.name, contrast(&t.dim, &t.surface));
            assert!(contrast(&t.border, &t.bg) >= 1.3, "{} border/bg {}", t.name, contrast(&t.border, &t.bg));
        }
    }

    #[test]
    fn saved_theme_round_trips_all_keys() {
        let n = builtin().last().unwrap().clone();
        let back = parse(&toml::to_string_pretty(&n).unwrap()).unwrap();
        assert_eq!(back.surface, n.surface);
        assert_eq!(back.mono, n.mono);
        assert_eq!(back.display, n.display);
        assert_eq!(back.font, n.font);
    }
}

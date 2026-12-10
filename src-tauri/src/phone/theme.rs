//! The desktop theme as the phone gets it: colours only, each `#rrggbb`, so the Android app
//! can parse them without a CSS parser. A colour the phone can't use falls back to the
//! default theme's (wisteria), which is also what an unpaired phone shows.

use crate::themes::{self, Theme};
use routee_phone_core::proto::Msg;

/// `#rgb`, `#rrggbb` or `#rrggbbaa` as `#rrggbb` (alpha dropped); anything else is `None`.
fn hex6(c: &str) -> Option<String> {
    let c = c.trim();
    let h = c.strip_prefix('#')?;
    if !h.chars().all(|x| x.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        3 => Some(format!("#{}", h.chars().flat_map(|x| [x, x]).collect::<String>().to_ascii_lowercase())),
        6 | 8 => Some(format!("#{}", h[..6].to_ascii_lowercase())),
        _ => None,
    }
}

fn fallback() -> Theme {
    themes::builtin().into_iter().next().unwrap_or_default()
}

/// The theme named `name` from the built-in and custom themes, or the default if it's gone.
pub fn resolve(name: &str) -> Theme {
    themes::list().into_iter().find(|t| t.name == name).unwrap_or_else(fallback)
}

/// The message that carries `t` to a phone.
pub fn message(t: &Theme) -> Msg {
    let n = fallback();
    let c = |mine: &str, base: &str| hex6(mine).or_else(|| hex6(base)).unwrap_or_else(|| "#000000".into());
    Msg::Theme {
        name: t.name.clone(),
        bg: c(&t.bg, &n.bg),
        surface: c(&t.surface, &n.surface),
        border: c(&t.border, &n.border),
        fg: c(&t.fg, &n.fg),
        dim: c(&t.dim, &n.dim),
        accent: c(&t.accent, &n.accent),
        accent2: c(&t.accent2, &n.accent2),
        ok: c(&t.ok, &n.ok),
        warn: c(&t.warn, &n.warn),
        err: c(&t.err, &n.err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_travel_as_six_digit_hex() {
        assert_eq!(hex6("#ABC").as_deref(), Some("#aabbcc"));
        assert_eq!(hex6(" #112233 ").as_deref(), Some("#112233"));
        assert_eq!(hex6("#11223344").as_deref(), Some("#112233"));
        assert_eq!(hex6("rgb(1, 2, 3)"), None);
        assert_eq!(hex6("#12345"), None);
    }

    #[test]
    fn a_colour_the_phone_cant_parse_falls_back_to_the_default() {
        let mut t = resolve("paper");
        t.accent = "rgb(200, 10, 10)".into();
        let Msg::Theme { name, accent, bg, .. } = message(&t) else { panic!("not a theme message") };
        assert_eq!(name, "paper");
        assert_eq!(Some(accent), hex6(&fallback().accent));
        assert_eq!(Some(bg), hex6(&t.bg));
    }

    #[test]
    fn a_missing_theme_resolves_to_the_default() {
        assert_eq!(resolve("no-such-theme-anywhere").name, "wisteria");
    }
}

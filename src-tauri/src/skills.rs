//! Skills: folders with a SKILL.md. routee gathers them from `~/.routee/skills` and
//! `~/.claude/skills` and hands the enabled ones to Claude as a plugin via `--plugin-dir`,
//! so every account sees the same skills whatever its config dir.

use crate::config::{routee_home, Config};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: String,
    /// "routee" or "claude".
    pub source: String,
    pub enabled: bool,
}

pub fn routee_skills_dir() -> PathBuf {
    routee_home().join("skills")
}

pub fn claude_skills_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".claude").join("skills")
}

/// Reads `name` and `description` from YAML frontmatter between `---` lines.
pub fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(|l| l.trim()) != Some("---") {
        return (None, None);
    }
    let (mut name, mut desc) = (None, None);
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            match k.trim() {
                "name" => name = Some(v),
                "description" => desc = Some(v),
                _ => {}
            }
        }
    }
    (name, desc)
}

fn scan(dir: &Path, source: &str, cfg: &Config, out: &mut Vec<Skill>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let md = p.join("SKILL.md");
        if !md.exists() {
            continue;
        }
        let folder = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let (name, desc) = parse_frontmatter(&std::fs::read_to_string(&md).unwrap_or_default());
        let name = name.filter(|n| !n.is_empty()).unwrap_or(folder);
        if out.iter().any(|s| s.name == name) {
            continue;
        }
        out.push(Skill {
            enabled: !cfg.skills.disabled.contains(&name),
            name,
            description: desc.unwrap_or_default(),
            path: p.to_string_lossy().into_owned(),
            source: source.into(),
        });
    }
}

pub fn list(cfg: &Config) -> Vec<Skill> {
    let mut out = vec![];
    scan(&routee_skills_dir(), "routee", cfg, &mut out);
    scan(&claude_skills_dir(), "claude", cfg, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)?.flatten() {
        let from = e.path();
        let to = dst.join(e.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub fn plugin_dir() -> PathBuf {
    routee_home().join("plugin")
}

/// Rebuilds the routee plugin from enabled skills. `include_claude` is false when the account
/// already reads `~/.claude/skills` itself (the default account), to avoid duplicates.
/// Returns the plugin dir, or None when there is nothing to load.
pub fn sync_plugin(cfg: &Config, include_claude: bool) -> Option<PathBuf> {
    let skills: Vec<Skill> = list(cfg)
        .into_iter()
        .filter(|s| s.enabled && (include_claude || s.source == "routee"))
        .collect();
    let base = plugin_dir().join(if include_claude { "all" } else { "own" });
    let _ = std::fs::remove_dir_all(&base);
    if skills.is_empty() {
        return None;
    }
    let manifest_dir = base.join(".claude-plugin");
    std::fs::create_dir_all(&manifest_dir).ok()?;
    let manifest = serde_json::json!({
        "name": "routee",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Skills managed by routee"
    });
    std::fs::write(manifest_dir.join("plugin.json"), serde_json::to_vec_pretty(&manifest).ok()?).ok()?;
    for s in &skills {
        let safe: String = s.name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if safe.is_empty() {
            continue;
        }
        let _ = copy_dir(Path::new(&s.path), &base.join("skills").join(safe));
    }
    Some(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_is_read() {
        let (n, d) = parse_frontmatter("---\nname: review\ndescription: \"code review checklist\"\n---\nbody");
        assert_eq!(n.as_deref(), Some("review"));
        assert_eq!(d.as_deref(), Some("code review checklist"));
    }

    #[test]
    fn no_frontmatter() {
        assert_eq!(parse_frontmatter("# title"), (None, None));
    }
}

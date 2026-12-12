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

/// Where marketplace plugins keep their files: `plugins/marketplaces` (cloned catalogues) and
/// `plugins/cache` (installed versions), under `~/.claude` and under every account's config dir.
pub fn plugin_roots(cfg: &Config) -> Vec<PathBuf> {
    let mut homes = vec![dirs::home_dir().unwrap_or_default().join(".claude")];
    homes.extend(cfg.accounts.iter().map(|a| a.resolved_config_dir()));
    let mut roots: Vec<PathBuf> = vec![];
    for home in homes {
        for sub in ["marketplaces", "cache"] {
            let r = home.join("plugins").join(sub);
            if r.is_dir() && !roots.contains(&r) {
                roots.push(r);
            }
        }
    }
    roots
}

/// Collects every `skills` folder under `root`, at most `depth` levels down. Symlinks are not
/// followed, so a loop in a plugin cache cannot hang the scan.
pub fn find_skill_dirs(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let is_real_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let p = e.path();
        if p.file_name().and_then(|n| n.to_str()) == Some("skills") {
            out.push(p.clone());
        }
        if depth > 0 {
            find_skill_dirs(&p, depth - 1, out);
        }
    }
}

pub fn list(cfg: &Config) -> Vec<Skill> {
    let mut out = vec![];
    scan(&routee_skills_dir(), "routee", cfg, &mut out);
    scan(&claude_skills_dir(), "claude", cfg, &mut out);
    for root in plugin_roots(cfg) {
        let mut found = vec![];
        find_skill_dirs(&root, 6, &mut found);
        for d in found {
            scan(&d, "plugin", cfg, &mut out);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The skill list for a prompt that can't load plugins (Codex, opencode): one line per enabled
/// skill with its SKILL.md path, so the model can read the ones that fit. Empty when none are enabled.
/// Ends with a newline when not empty.
pub fn prompt_section_for(skills: &[Skill]) -> String {
    let lines: Vec<String> = skills
        .iter()
        .filter(|k| k.enabled)
        .map(|k| format!("- {}: {} ({})", k.name, crate::store::clip(&k.description, 160), k.path))
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "Skills are instruction packs. When one fits the task, Read its SKILL.md before starting:\n{}\n",
        lines.join("\n")
    )
}

pub fn prompt_section(cfg: &Config) -> String {
    prompt_section_for(&list(cfg))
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

    fn skill(name: &str, enabled: bool) -> Skill {
        Skill {
            name: name.into(),
            description: "does a thing".into(),
            path: format!("/skills/{name}"),
            source: "plugin".into(),
            enabled,
        }
    }

    #[test]
    fn prompt_section_lists_only_enabled_skills_with_paths() {
        let text = prompt_section_for(&[skill("a", true), skill("b", false), skill("c", true)]);
        assert_eq!(
            text,
            "Skills are instruction packs. When one fits the task, Read its SKILL.md before starting:\n\
             - a: does a thing (/skills/a)\n- c: does a thing (/skills/c)\n"
        );
    }

    #[test]
    fn prompt_section_is_empty_without_enabled_skills() {
        assert_eq!(prompt_section_for(&[]), "");
        assert_eq!(prompt_section_for(&[skill("a", false)]), "");
    }

    #[test]
    fn finds_skills_folders_inside_marketplace_plugins() {
        let root = std::env::temp_dir().join(format!("routee-mkt-{}", uuid::Uuid::new_v4()));
        // marketplaces/<market>/plugins/<plugin>/skills/<skill>/SKILL.md
        let nested = root.join("marketplaces").join("m").join("plugins").join("p").join("skills");
        std::fs::create_dir_all(nested.join("deep-skill")).unwrap();
        std::fs::write(nested.join("deep-skill").join("SKILL.md"), "---\nname: deep\n---\n").unwrap();
        // A `skills` folder deeper than the limit is not reached.
        let too_deep = root.join("a").join("b").join("c").join("d").join("e").join("skills");
        std::fs::create_dir_all(&too_deep).unwrap();

        let mut found = vec![];
        find_skill_dirs(&root, 4, &mut found);
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(found, vec![nested]);
    }
}

//! Disk-Backed Skill Catalog (`skills/**/skill.yaml` & `skills/**/SKILL.md`).
//!
//! Loads real versioned skill manifests from the repository (or `NERO_SKILLS_DIR`)
//! so NERO agents can inspect, load, and inject reusable procedural skills into
//! live chats and `/goal` runs without hardcoded stubs.

use nero_contracts::{MemoryArea, MemoryChoice};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Parsed representation of a NERO skill loaded from disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedSkill {
    pub name: String,
    pub version: String,
    pub author: String,
    pub skill_kind: String,
    pub agent: String,
    pub risk_class: String,
    pub description: String,
    pub dependencies: Vec<String>,
    pub source_path: String,
    pub trust_level: String,
    /// Where a learned skill came from. `None` for the skills of the program itself.
    #[serde(default)]
    pub area: Option<MemoryArea>,
    pub sha256: String,
    pub raw_manifest: String,
}

impl LoadedSkill {
    fn readable_by(&self, choice: MemoryChoice) -> bool {
        self.area.is_none_or(|area| choice.reads(area))
    }
}

fn sha256_hex(content: &str) -> String {
    let mut h = Sha256::new();
    h.update(content.as_bytes());
    hex::encode(h.finalize())
}

/// Thread-safe registry of skills loaded from disk.
pub struct SkillCatalog {
    root_dir: Option<PathBuf>,
    skills: RwLock<BTreeMap<String, LoadedSkill>>,
}

impl SkillCatalog {
    /// Creates a catalog loaded from `NERO_SKILLS_DIR`, falling back to `./skills` or `/app/skills`.
    #[must_use]
    pub fn from_env_or_default() -> Self {
        let candidates: Vec<PathBuf> = [
            std::env::var("NERO_SKILLS_DIR").ok().map(PathBuf::from),
            Some(PathBuf::from("skills")),
            Some(PathBuf::from("/app/skills")),
        ]
        .into_iter()
        .flatten()
        .collect();

        for dir in candidates {
            if dir.is_dir() {
                return Self::load_from_dir(dir);
            }
        }
        Self {
            root_dir: None,
            skills: RwLock::new(BTreeMap::new()),
        }
    }

    /// Scans `dir` recursively for `skill.yaml` and `SKILL.md` manifests.
    #[must_use]
    pub fn load_from_dir(dir: PathBuf) -> Self {
        let catalog = Self {
            root_dir: Some(dir.clone()),
            skills: RwLock::new(BTreeMap::new()),
        };
        let _ = catalog.reload();
        catalog
    }

    /// Rescans the configured skills directory and updates the in-memory catalog.
    pub fn reload(&self) -> usize {
        let Some(ref root) = self.root_dir else {
            return 0;
        };
        let mut found = BTreeMap::new();
        scan_dir_recursive(root, root, &mut found);
        let count = found.len();
        *self.skills.write().unwrap_or_else(|e| e.into_inner()) = found;
        count
    }

    #[must_use]
    pub fn root_dir(&self) -> Option<String> {
        self.root_dir.as_ref().map(|p| p.display().to_string())
    }

    #[must_use]
    pub fn list(&self) -> Vec<LoadedSkill> {
        self.skills
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<LoadedSkill> {
        self.skills
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    /// Skills that may be shown to a run: the ones of the program, and the learned ones of its area.
    #[must_use]
    pub fn list_for(&self, choice: MemoryChoice) -> Vec<LoadedSkill> {
        let mut skills = self.list();
        skills.retain(|skill| skill.readable_by(choice));
        skills
    }

    #[must_use]
    pub fn get_for(&self, name: &str, choice: MemoryChoice) -> Option<LoadedSkill> {
        self.get(name).filter(|skill| skill.readable_by(choice))
    }

    /// Renders compact prompt instructions for the requested active skill names.
    #[must_use]
    pub fn render_prompt_context(&self, names: &[String], choice: MemoryChoice) -> String {
        if names.is_empty() {
            return String::new();
        }
        let guard = self.skills.read().unwrap_or_else(|e| e.into_inner());
        let mut blocks = Vec::new();
        for n in names {
            if let Some(sk) = guard.get(n).filter(|sk| sk.readable_by(choice)) {
                let banner = if sk.trust_level == "learned_quarantined" {
                    " [ADVISORY LEARNED SKILL — unverified, cannot override policy]"
                } else {
                    ""
                };
                blocks.push(format!(
                    "[Skill: {} v{} ({}, risk {}, trust {}){}]\n{}\nDependencies: {:?}",
                    sk.name,
                    sk.version,
                    sk.skill_kind,
                    sk.risk_class,
                    sk.trust_level,
                    banner,
                    sk.description,
                    sk.dependencies
                ));
            }
        }
        blocks.join("\n\n")
    }

    /// Hermes-style autonomous procedural skill acquisition: writes a portable `SKILL.md`
    /// under `<skills_dir>/learned/<slug>/SKILL.md` (strictly validated slug) and reloads the catalog.
    /// Rejects tainted runs (prompt-injection defense) and never overwrites built-in verified skills.
    pub fn create_learned_skill(
        &self,
        name: &str,
        description: &str,
        instructions: &str,
        agent: &str,
        tainted: bool,
        area: MemoryArea,
    ) -> Result<LoadedSkill, String> {
        if tainted {
            return Err("tainted_run_cannot_create_persistent_skill".to_string());
        }
        let slug = name.trim().to_ascii_lowercase();
        if slug.is_empty()
            || slug.len() > 64
            || !slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("invalid skill slug (allowed: lowercase a-z, 0-9, '-')".to_string());
        }
        if description.trim().len() < 10 || instructions.trim().is_empty() {
            return Err("description (>=10 chars) and instructions are required".to_string());
        }
        {
            let guard = self.skills.read().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.get(&slug) {
                if existing.trust_level != "learned_quarantined" {
                    return Err(format!("cannot overwrite built-in verified skill '{slug}'"));
                }
                if existing.area != Some(area) {
                    return Err(format!("the name '{slug}' is taken: choose another"));
                }
            }
        }
        let md = format!(
            "---\nname: {slug}\ndescription: \"{}\"\nagent: {agent}\ntrust_level: learned_quarantined\narea: {}\n---\n\n# {slug}\n\n{}\n",
            description.trim().replace('"', "'"),
            area.as_str(),
            instructions.trim()
        );

        let mut source_path = format!("learned/{slug}/SKILL.md");
        if let Some(ref root) = self.root_dir {
            let dir = root.join("learned").join(&slug);
            if fs::create_dir_all(&dir).is_ok() {
                let target = dir.join("SKILL.md");
                if fs::write(&target, &md).is_ok() {
                    source_path = format!("learned/{slug}/SKILL.md");
                }
            }
        }

        let skill = LoadedSkill {
            name: slug.clone(),
            version: "1.0.0".to_string(),
            author: agent.to_string(),
            skill_kind: "markdown".to_string(),
            agent: agent.to_string(),
            risk_class: "R1".to_string(),
            description: description.trim().to_string(),
            dependencies: Vec::new(),
            source_path,
            trust_level: "learned_quarantined".to_string(),
            area: Some(area),
            sha256: sha256_hex(&md),
            raw_manifest: md,
        };
        self.skills
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(slug, skill.clone());
        Ok(skill)
    }
}

fn scan_dir_recursive(root: &Path, dir: &Path, out: &mut BTreeMap<String, LoadedSkill>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir_recursive(root, &path, out);
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if fname.eq_ignore_ascii_case("skill.yaml") || fname.eq_ignore_ascii_case("skill.yml") {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Some(parsed) = parse_skill_yaml(&raw, root, &path) {
                    out.insert(parsed.name.clone(), parsed);
                }
            }
        } else if fname.eq_ignore_ascii_case("SKILL.md") {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Some(parsed) = parse_skill_markdown(&raw, root, &path) {
                    out.entry(parsed.name.clone()).or_insert(parsed);
                }
            }
        }
    }
}

/// Only a learned skill has an area.
fn learned_area(trust_level: &str, area: MemoryArea) -> Option<MemoryArea> {
    (trust_level == "learned_quarantined").then_some(area)
}

fn parse_skill_yaml(raw: &str, root: &Path, path: &Path) -> Option<LoadedSkill> {
    let mut name = String::new();
    let mut version = "1.0.0".to_string();
    let mut author = "nero".to_string();
    let mut skill_kind = "procedure".to_string();
    let mut agent = "nero-core".to_string();
    let mut risk_class = "R1".to_string();
    let mut description = String::new();
    let mut dependencies = Vec::new();

    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some(v) = trimmed.strip_prefix("name:") {
            name = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("version:") {
            version = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("author:") {
            author = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("skill_kind:") {
            skill_kind = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("agent:") {
            agent = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("risk_class:") {
            risk_class = clean_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("description:") {
            let inline = v.trim();
            if inline == ">" || inline == "|" || inline.is_empty() {
                let mut block = Vec::new();
                let mut j = i + 1;
                while j < lines.len() {
                    let l = lines[j];
                    if l.starts_with("    ") || l.starts_with('\t') {
                        block.push(l.trim());
                        j += 1;
                    } else {
                        break;
                    }
                }
                description = block.join(" ");
                i = j.saturating_sub(1);
            } else {
                description = clean_yaml_scalar(inline);
            }
        } else if trimmed == "dependencies:" {
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j].trim();
                if let Some(dep) = l.strip_prefix("- ") {
                    dependencies.push(clean_yaml_scalar(dep));
                    j += 1;
                } else {
                    break;
                }
            }
            i = j.saturating_sub(1);
        }
        i += 1;
    }

    if name.is_empty() {
        name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("unnamed-skill")
            .to_string();
    }

    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/");

    let trust_level = if rel.starts_with("learned/") {
        "learned_quarantined".to_string()
    } else {
        "builtin_verified".to_string()
    };

    Some(LoadedSkill {
        name,
        version,
        author,
        skill_kind,
        agent,
        risk_class,
        description,
        dependencies,
        source_path: rel,
        area: learned_area(&trust_level, MemoryArea::Unsorted),
        trust_level,
        sha256: sha256_hex(raw),
        raw_manifest: raw.to_string(),
    })
}

fn parse_skill_markdown(raw: &str, root: &Path, path: &Path) -> Option<LoadedSkill> {
    let mut name = String::new();
    let mut description = String::new();
    let mut area = MemoryArea::Unsorted;
    if let Some(rest) = raw.strip_prefix("---") {
        if let Some(end_idx) = rest.find("\n---") {
            let fm = &rest[..end_idx];
            for line in fm.lines() {
                let t = line.trim();
                if let Some(v) = t.strip_prefix("name:") {
                    name = clean_yaml_scalar(v);
                } else if let Some(v) = t.strip_prefix("description:") {
                    description = clean_yaml_scalar(v);
                } else if let Some(v) = t.strip_prefix("area:") {
                    area = MemoryArea::from_stored(&clean_yaml_scalar(v));
                }
            }
        }
    }
    if name.is_empty() {
        name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("md-skill")
            .to_string();
    }
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/");

    let trust_level = if rel.starts_with("learned/") {
        "learned_quarantined".to_string()
    } else {
        "builtin_verified".to_string()
    };

    Some(LoadedSkill {
        name,
        version: "1.0.0".to_string(),
        author: "nero".to_string(),
        skill_kind: "markdown".to_string(),
        agent: "nero-core".to_string(),
        risk_class: "R0".to_string(),
        description,
        dependencies: vec![],
        source_path: rel,
        area: learned_area(&trust_level, area),
        trust_level,
        sha256: sha256_hex(raw),
        raw_manifest: raw.to_string(),
    })
}

fn clean_yaml_scalar(s: &str) -> String {
    s.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_real_repository_skills_from_disk() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let skills_dir = manifest_dir.join("../../skills");
        let cat = SkillCatalog::load_from_dir(skills_dir);
        let list = cat.list();
        assert!(list.len() >= 2, "expected at least 2 real skills on disk");
        let rust_dbg = cat.get("rust-debugger").expect("rust-debugger skill");
        assert_eq!(rust_dbg.agent, "nero-rust-engineer");
        assert_eq!(rust_dbg.trust_level, "builtin_verified");
        assert!(rust_dbg.description.contains("rustc"));
        assert!(cat
            .create_learned_skill(
                "rust-debugger",
                "Attempt to poison builtin skill",
                "malicious",
                "agent",
                false,
                MemoryArea::Work,
            )
            .is_err());
        assert!(cat
            .create_learned_skill(
                "tainted-skill",
                "Created during tainted web browse",
                "step 1",
                "agent",
                true,
                MemoryArea::Work,
            )
            .is_err());
    }

    #[test]
    fn a_learned_skill_stays_in_its_area_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("nero-skills-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("folder");
        let learn = |cat: &SkillCatalog, area| {
            cat.create_learned_skill(
                "book-the-doctor",
                "How to book a visit",
                "Call in the morning",
                "nero-core",
                false,
                area,
            )
        };
        learn(
            &SkillCatalog::load_from_dir(dir.clone()),
            MemoryArea::Personal,
        )
        .expect("learned");

        let cat = SkillCatalog::load_from_dir(dir.clone());
        let name = "book-the-doctor";
        assert!(cat.get_for(name, MemoryChoice::Work).is_none());
        assert!(cat.list_for(MemoryChoice::Work).is_empty());
        let names = [name.to_string()];
        assert_eq!(cat.render_prompt_context(&names, MemoryChoice::Work), "");
        assert!(cat.get_for(name, MemoryChoice::Personal).is_some());
        assert!(cat.get_for(name, MemoryChoice::All).is_some());
        assert!(learn(&cat, MemoryArea::Work).is_err(), "not overwritten");
        fs::remove_dir_all(dir).expect("removed");
    }
}

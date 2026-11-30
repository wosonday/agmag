//! Skill catalog, URI validation, and resource reads.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{Value, json};

/// Maximum size of a skill file during scanning or a resource read.
const MAX_SKILL_BYTES: u64 = 1024 * 1024;
const INDEX_URI: &str = "skill://index.json";

/// Embedded protocol skills: (directory name, `SKILL.md` text). A disk skill with the same name is shadowed.
pub const BUILTIN_SKILLS: [(&str, &str); 3] = [
    (
        "agm-worker-protocol",
        include_str!("../assets/skills/agm-worker-protocol/SKILL.md"),
    ),
    (
        "agm-reviewer-protocol",
        include_str!("../assets/skills/agm-reviewer-protocol/SKILL.md"),
    ),
    (
        "agm-branch-ready-protocol",
        include_str!("../assets/skills/agm-branch-ready-protocol/SKILL.md"),
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub skill_md: PathBuf,
    /// Embedded `SKILL.md` text of a built-in skill; `None` when the skill lives on disk.
    pub builtin: Option<&'static str>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub skills: Vec<Skill>,
    pub shadowed: Vec<Skill>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrontMatter {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillUri {
    Index,
    File { name: String, rel: Vec<String> },
}

#[derive(Debug, thiserror::Error)]
pub enum ResourceError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Io(String),
}

#[derive(Debug)]
pub struct ResourceContent {
    pub uri: String,
    pub mime_type: String,
    pub text: String,
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` — every accepted byte is ASCII, so byte length is char length.
pub fn valid_skill_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn unquote(s: &str) -> String {
    if let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        out
    } else if let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        s.to_string()
    }
}

/// Reads top-level `name:`/`description:` from a `---` delimited block. Unclosed or absent blocks give `None`s.
pub fn parse_front_matter(text: &str) -> FrontMatter {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    if lines.first().copied() != Some("---") {
        return FrontMatter::default();
    }
    let Some(end) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| **line == "---")
        .map(|(i, _)| i)
    else {
        return FrontMatter::default();
    };

    let mut out = FrontMatter::default();
    let mut i = 1;
    while i < end {
        let line = lines[i];
        if line.starts_with(' ') || line.starts_with('\t') {
            i += 1;
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once(':') else {
            i += 1;
            continue;
        };
        let key = raw_key.trim();
        if key != "name" && key != "description" {
            i += 1;
            continue;
        }
        let value = raw_value.trim();
        if matches!(value, ">" | ">-" | "|" | "|-") {
            let mut parts: Vec<&str> = Vec::new();
            i += 1;
            while i < end {
                let Some(stripped) = lines[i].strip_prefix(' ') else {
                    break;
                };
                let part = stripped.trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                i += 1;
            }
            if key == "name" {
                out.name = Some(parts.join(" "));
            } else {
                out.description = Some(parts.join(" "));
            }
        } else {
            let parsed = unquote(value);
            if key == "name" {
                out.name = Some(parsed);
            } else {
                out.description = Some(parsed);
            }
            i += 1;
        }
    }
    out
}

/// Whitespace-collapsed description, capped at 160 chars plus `…`.
pub fn short_description(s: &str) -> String {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, c) in collapsed.chars().enumerate() {
        if i == 160 {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// Scans the direct children of each root, in path order; one level only, first name wins.
pub fn scan(paths: &[String]) -> Catalog {
    let mut cat = Catalog::default();
    let mut winners: BTreeMap<String, PathBuf> = BTreeMap::new();

    for path in paths {
        let root = Path::new(path);
        if !root.is_absolute() {
            cat.warnings.push(format!("skipped relative path {path}"));
            continue;
        }
        if !root.is_dir() {
            cat.warnings.push(format!("missing {path}"));
            continue;
        }
        let Ok(read_dir) = fs::read_dir(root) else {
            cat.warnings.push(format!("cannot read {path}"));
            continue;
        };
        let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
        children.sort_by_key(|entry| entry.file_name());

        for entry in children {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let skill_md = dir.join("SKILL.md");
            let Ok(meta) = fs::metadata(&skill_md) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if meta.len() > MAX_SKILL_BYTES {
                cat.warnings.push(format!(
                    "SKILL.md in {} exceeds 1 MiB, skipped",
                    dir.display()
                ));
                continue;
            }
            let Ok(text) = fs::read_to_string(&skill_md) else {
                cat.warnings
                    .push(format!("cannot read {}", skill_md.display()));
                continue;
            };

            let fm = parse_front_matter(&text);
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let name = match fm.name.as_deref().filter(|n| valid_skill_name(n)) {
                Some(n) => n.to_string(),
                None if valid_skill_name(&dir_name) => dir_name,
                None => {
                    cat.warnings
                        .push(format!("skipped {} with invalid name", dir.display()));
                    continue;
                }
            };
            let skill = Skill {
                name: name.clone(),
                description: fm.description.unwrap_or_default(),
                dir: dir.clone(),
                skill_md,
                builtin: None,
            };
            match winners.get(&name) {
                Some(first) => {
                    cat.warnings.push(format!(
                        "{name} in {} is shadowed by {}",
                        dir.display(),
                        first.display()
                    ));
                    cat.shadowed.push(skill);
                }
                None => {
                    winners.insert(name, dir);
                    cat.skills.push(skill);
                }
            }
        }
    }
    cat.skills.sort_by(|a, b| a.name.cmp(&b.name));
    cat
}

/// The embedded `agm-*` skills, with empty `dir`/`skill_md` until `materialize_builtins` runs.
pub fn builtin_skills() -> Vec<Skill> {
    BUILTIN_SKILLS
        .iter()
        .map(|(name, text)| Skill {
            name: (*name).to_string(),
            description: parse_front_matter(text).description.unwrap_or_default(),
            dir: PathBuf::new(),
            skill_md: PathBuf::new(),
            builtin: Some(text),
        })
        .collect()
}

/// Scans the configured roots and, when enabled, adds the embedded `agm-*` skills (shadowing disk copies).
pub fn catalog(cfg: &crate::config::SkillsCfg) -> Catalog {
    let mut cat = scan(&cfg.paths);
    if !cfg.builtin {
        return cat;
    }
    for skill in builtin_skills() {
        if let Some(index) = cat.skills.iter().position(|s| s.name == skill.name) {
            let disk = cat.skills.remove(index);
            cat.warnings.push(format!(
                "{} in {} is shadowed by built-in",
                disk.name,
                disk.dir.display()
            ));
            cat.shadowed.push(disk);
        }
        cat.skills.push(skill);
    }
    cat.skills.sort_by(|a, b| a.name.cmp(&b.name));
    cat
}

/// Writes each built-in to `<root>/<name>/SKILL.md` (only when missing or different) and points it there.
pub fn materialize_builtins(cat: &mut Catalog, root: &Path) -> anyhow::Result<()> {
    materialize_builtins_where(cat, root, |_| true)
}

/// Like [`materialize_builtins`], but only for built-ins whose name passes `wanted`, so resolving a
/// disk skill never writes (or fails on) `AGM_HOME`.
pub fn materialize_builtins_where(
    cat: &mut Catalog,
    root: &Path,
    wanted: impl Fn(&str) -> bool,
) -> anyhow::Result<()> {
    for skill in cat.skills.iter_mut() {
        let Some(text) = skill.builtin else {
            continue;
        };
        if !wanted(&skill.name) {
            continue;
        }
        let dir = root.join(&skill.name);
        let target = dir.join("SKILL.md");
        if fs::read_to_string(&target).ok().as_deref() != Some(text) {
            fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
            fs::write(&target, text).with_context(|| format!("write {}", target.display()))?;
        }
        skill.dir = dir;
        skill.skill_md = target;
    }
    Ok(())
}

/// Validates URI syntax without consulting the catalog or filesystem.
pub fn parse_uri(uri: &str) -> Result<SkillUri, ResourceError> {
    if uri == INDEX_URI {
        return Ok(SkillUri::Index);
    }
    let invalid = || ResourceError::Invalid(format!("invalid skill URI: {uri:?}"));
    let (raw_name, path) = uri
        .strip_prefix("skill://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(invalid)?;
    let name = decode_segment(raw_name).ok_or_else(invalid)?;
    if !valid_skill_name(&name) {
        return Err(invalid());
    }
    let rel: Vec<_> = path
        .split('/')
        .map(decode_segment)
        .collect::<Option<_>>()
        .ok_or_else(invalid)?;
    let parts: Vec<&str> = rel.iter().map(String::as_str).collect();
    if !matches!(parts.as_slice(), ["SKILL.md"] | ["references", _, ..]) {
        return Err(invalid());
    }
    Ok(SkillUri::File { name, rel })
}

/// Decodes one URI component, rejecting anything that could escape a skill directory once decoded.
fn decode_segment(raw: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while !rest.is_empty() {
        if rest[0] == b'%' {
            let hex = rest.get(1..3)?;
            bytes.push(hex_val(hex[0])? << 4 | hex_val(hex[1])?);
            rest = &rest[3..];
        } else {
            let end = rest.iter().position(|&b| b == b'%').unwrap_or(rest.len());
            bytes.extend_from_slice(&rest[..end]);
            rest = &rest[end..];
        }
    }
    let text = String::from_utf8(bytes).ok()?;
    if matches!(text.as_str(), "" | "." | "..")
        || text
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '?' | '#' | '\0') || c < ' ')
    {
        return None;
    }
    Some(text)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Returns catalog metadata or reads a UTF-8 file contained in the selected skill.
pub fn read_resource(cat: &Catalog, uri: &str) -> Result<ResourceContent, ResourceError> {
    let SkillUri::File { name, rel } = parse_uri(uri)? else {
        return Ok(ResourceContent {
            uri: uri.to_owned(),
            mime_type: "application/json".into(),
            text: index_json(cat).to_string(),
        });
    };
    let skill = cat
        .skills
        .iter()
        .find(|skill| skill.name == name)
        .ok_or_else(|| ResourceError::NotFound(format!("unknown skill: {name}")))?;
    if let Some(text) = skill.builtin {
        if rel.as_slice() != ["SKILL.md"] {
            return Err(ResourceError::NotFound(format!(
                "built-in skill {name} has no references"
            )));
        }
        return Ok(ResourceContent {
            uri: uri.to_owned(),
            mime_type: "text/markdown".into(),
            text: text.to_owned(),
        });
    }
    let resource_io = |error: io::Error| {
        let message = format!("{uri}: {error}");
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
                ResourceError::NotFound(message)
            }
            _ => ResourceError::Io(message),
        }
    };
    let dir = skill.dir.canonicalize().map_err(resource_io)?;
    let mut target = dir.clone();
    for segment in &rel {
        target = target.join(segment).canonicalize().map_err(resource_io)?;
        if !target.starts_with(&dir) {
            return Err(ResourceError::Invalid(
                "path escapes the skill directory".into(),
            ));
        }
    }

    let metadata = target.metadata().map_err(resource_io)?;
    if !metadata.is_file() {
        return Err(ResourceError::Invalid(format!(
            "{uri}: expected a regular file"
        )));
    }
    let too_large = || ResourceError::Invalid(format!("{uri}: file exceeds 1 MiB"));
    if metadata.len() > MAX_SKILL_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    fs::File::open(&target)
        .map_err(resource_io)?
        .take(MAX_SKILL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(resource_io)?;
    if bytes.len() as u64 > MAX_SKILL_BYTES {
        return Err(too_large());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| ResourceError::Invalid(format!("{uri}: file is not UTF-8")))?;
    let mime_type = match rel
        .last()
        .and_then(|segment| Path::new(segment).extension())
        .and_then(|extension| extension.to_str())
    {
        Some("md") => "text/markdown",
        Some("json") => "application/json",
        _ => "text/plain",
    };
    Ok(ResourceContent {
        uri: uri.to_owned(),
        mime_type: mime_type.into(),
        text,
    })
}

fn skill_uri(skill: &Skill) -> String {
    format!("skill://{}/SKILL.md", skill.name)
}

/// Lists the index followed by each skill's metadata.
pub fn list_resources(cat: &Catalog) -> Vec<Value> {
    let mut resources = vec![json!({
        "uri": INDEX_URI,
        "name": "skill-index",
        "description": "Catalog of all skills (JSON)",
        "mimeType": "application/json",
    })];
    resources.extend(cat.skills.iter().map(|skill| {
        json!({
            "uri": skill_uri(skill),
            "name": skill.name,
            "description": short_description(&skill.description),
            "mimeType": "text/markdown",
        })
    }));
    resources
}

/// Builds the full catalog index, including each skill's source directory.
pub fn index_json(cat: &Catalog) -> Value {
    let skills: Vec<_> = cat
        .skills
        .iter()
        .map(|skill| {
            json!({
                "uri": skill_uri(skill),
                "name": skill.name,
                "description": skill.description.split_whitespace().collect::<Vec<_>>().join(" "),
                "dir": skill.dir.to_string_lossy(),
                "builtin": skill.builtin.is_some(),
            })
        })
        .collect();
    json!({ "skills": skills })
}

/// Resolves comma-separated names in input order, reporting all unknown names together.
pub fn resolve(cat: &Catalog, csv: &str) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let mut seen = BTreeSet::new();
    let mut resolved = Vec::new();
    let mut unknown = Vec::new();
    for name in csv.split(',').map(str::trim) {
        if name.is_empty() || !seen.insert(name) {
            continue;
        }
        if let Some(skill) = cat.skills.iter().find(|skill| skill.name == name) {
            resolved.push((skill.name.clone(), skill.skill_md.clone()));
        } else {
            unknown.push(name);
        }
    }
    anyhow::ensure!(unknown.is_empty(), "unknown skills: {}", unknown.join(", "));
    Ok(resolved)
}

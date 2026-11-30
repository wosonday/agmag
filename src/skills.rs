//! Skill catalog: front matter parsing and one-level directory scanning.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A `SKILL.md` larger than this is skipped so a catalog scan stays cheap.
const MAX_SKILL_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub skill_md: PathBuf,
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

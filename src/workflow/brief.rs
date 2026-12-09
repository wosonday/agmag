use anyhow::{Result, ensure};

use super::Tier;

pub const REQUIRED_FIELDS: [&str; 12] = [
    "task_id",
    "owner",
    "tier",
    "phase",
    "work_type",
    "ponytail",
    "skills",
    "skill_refs",
    "files_allowed",
    "goal",
    "out_of_scope",
    "verify",
];

pub const VALID_PHASES: [&str; 16] = [
    "discovery",
    "system-design",
    "adr",
    "planning",
    "test-strategy",
    "implementation",
    "feature",
    "bugfix",
    "review-fix",
    "review-request",
    "review",
    "audit",
    "docs",
    "verification",
    "skill-authoring",
    "mechanical",
];

#[derive(Debug, Default)]
pub struct Brief {
    fields: Vec<(String, String)>,
    yaml_skills: bool,
}

impl Brief {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

pub fn parse_brief(text: &str) -> Brief {
    let mut brief = Brief::default();
    let mut lines = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .peekable();
    while let Some(line) = lines.next() {
        let Some((key, value)) = line.trim_end_matches('\r').split_once(':') else {
            continue;
        };
        if !key.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            || !key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            continue;
        }
        let value = value.trim();
        if key == "skills"
            && brief.get("skills").is_none()
            && value.is_empty()
            && let Some(next) = lines.peek()
        {
            let trimmed = next.trim_start();
            if trimmed.len() < next.len()
                && let Some(item) = trimmed.strip_prefix('-')
            {
                brief.yaml_skills |=
                    item.starts_with(char::is_whitespace) && !item.trim().is_empty();
            }
        }
        brief.fields.push((key.into(), value.into()));
    }
    brief
}

pub fn files_allowed_patterns(brief: &Brief) -> Result<Option<Vec<String>>> {
    let Some(raw) = brief.get("files_allowed") else {
        return Ok(None);
    };
    let mut patterns = Vec::new();
    for pattern in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let drive_prefix =
            matches!(pattern.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
        ensure!(
            !pattern.starts_with('/')
                && !drive_prefix
                && !pattern.contains('\\')
                && !pattern.split('/').any(|segment| segment == ".."),
            "files_allowed: expected a repo-relative glob without '..' or backslashes: {pattern}"
        );
        patterns.push(pattern.to_owned());
    }
    ensure!(
        !patterns.is_empty(),
        "files_allowed: must contain at least one pattern"
    );
    Ok(Some(patterns))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snc {
    pub s: u8,
    pub n: u8,
    pub c: u8,
}

fn snc_digit(raw: &str) -> Option<(u8, &str)> {
    let raw = raw.trim_start();
    let digit = *raw.as_bytes().first()?;
    (b'0'..=b'2')
        .contains(&digit)
        .then(|| (digit - b'0', &raw[1..]))
}

fn snc_assignment(raw: &str) -> Option<(u8, &str)> {
    snc_digit(raw.trim_start().strip_prefix('=')?)
}

pub fn parse_snc(raw: &str) -> Option<Snc> {
    // Match the harness's slash prefix or unanchored, greedy S/N/C assignments.
    if let Some((s, rest)) = snc_digit(raw)
        && let Some(rest) = rest.trim_start().strip_prefix('/')
        && let Some((n, rest)) = snc_digit(rest)
        && let Some(rest) = rest.trim_start().strip_prefix('/')
        && let Some((c, rest)) = snc_digit(rest)
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return Some(Snc { s, n, c });
    }
    for (start, _) in raw.match_indices(['s', 'S']) {
        let Some((s, rest)) = snc_assignment(&raw[start + 1..]) else {
            continue;
        };
        let line = rest.split('\n').next().unwrap_or_default();
        for (start, _) in line.rmatch_indices(['n', 'N']) {
            let Some((n, rest)) = snc_assignment(&rest[start + 1..]) else {
                continue;
            };
            let line = rest.split('\n').next().unwrap_or_default();
            for (start, _) in line.rmatch_indices(['c', 'C']) {
                if let Some((c, _)) = snc_assignment(&rest[start + 1..]) {
                    return Some(Snc { s, n, c });
                }
            }
        }
    }
    None
}

pub fn tier_for_snc(snc: Snc, touches_hotspot: bool) -> Tier {
    let sum = u16::from(snc.s) + u16::from(snc.n) + u16::from(snc.c);
    if snc.c == 2 || touches_hotspot || sum >= 4 {
        Tier::Strong
    } else if sum <= 1 && snc.c == 0 {
        Tier::Fast
    } else {
        Tier::Mid
    }
}

pub fn validate_brief(
    brief: &Brief,
    tier: Tier,
    task_id: &str,
    strict: bool,
    max_skills: u32,
) -> Vec<String> {
    let mut errors = Vec::new();
    if brief.yaml_skills {
        errors.push("skills: must be one CSV line, not a YAML list".into());
    }
    if let Some(skills) = brief.get("skills")
        && !skills.is_empty()
        && !skills.to_ascii_lowercase().starts_with("none")
    {
        if brief.get("work_type") == Some("mechanical") {
            errors.push("work_type: mechanical needs an empty skills: field".into());
        }
        let count = skills
            .split(',')
            .filter(|skill| !skill.trim().is_empty())
            .count();
        if count > max_skills as usize {
            errors.push(format!(
                "skills: lists {count} skills; the limit is {max_skills} ([workflow].max_brief_skills)"
            ));
        }
    }
    let hotspot = brief.get("touches_hotspot").map(str::to_ascii_lowercase);
    let touches_hotspot = matches!(hotspot.as_deref(), Some("true" | "yes" | "1"));
    if let Some(raw) = brief.get("snc") {
        if let Some(snc) = parse_snc(raw) {
            let expected = tier_for_snc(snc, touches_hotspot);
            if tier < expected {
                errors.push(format!(
                    "tier {} is below SNC {}/{}/{} (hotspot={touches_hotspot}) → needs {}",
                    tier.as_str(),
                    snc.s,
                    snc.n,
                    snc.c,
                    expected.as_str()
                ));
            }
        } else {
            errors.push("snc: use S/N/C such as 1/1/2, each 0..2".into());
        }
    }
    if let Some(value) = hotspot.as_deref()
        && !matches!(value, "true" | "false" | "yes" | "no" | "1" | "0")
    {
        errors.push("touches_hotspot: use true or false".into());
    }
    if let Some(phase) = brief.get("phase")
        && !VALID_PHASES.contains(&phase)
    {
        errors.push(format!("phase {phase} is not a known phase"));
    }
    for key in ["files_allowed", "goal", "verify"] {
        if brief.get(key) == Some("") {
            errors.push(format!("{key}: cannot be empty"));
        }
    }
    if strict {
        for key in REQUIRED_FIELDS {
            if brief.get(key).is_none() {
                errors.push(format!("missing required field {key}:"));
            }
        }
        if let Some(id) = brief.get("task_id")
            && id != task_id
        {
            errors.push(format!("task_id {id} does not match {task_id}"));
        }
    }
    errors
}

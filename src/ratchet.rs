//! Aggregate `class:` tags in `.agents/reviews/*.md` for the downward ratchet loop.
//! Port of `templates/ratchet_report.py`: file reading only, no database.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct ClassEntry {
    #[serde(rename = "class")]
    pub class_name: String,
    pub count: u32,
    pub high_severity: u32,
    pub reviews: Vec<String>,
    pub pushdown_candidate: bool,
}

#[derive(Debug, Serialize)]
pub struct RatchetReport {
    pub reviews_scanned: u32,
    pub threshold: u32,
    pub classes: Vec<ClassEntry>,
    pub pushdown_candidates: Vec<ClassEntry>,
}

#[derive(Default)]
struct Counts {
    count: u32,
    high: u32,
    reviews: Vec<String>,
}

/// Match the Python regex `^\s*(?:[-*]\s*)?\*{0,2}KEY\*{0,2}\s*:\s*`?` and
/// return the text after it. The keyword is case-insensitive, as in the reference.
fn value_after_key<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = line.trim_start_matches(char::is_whitespace);
    if let Some(stripped) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('*')) {
        rest = stripped.trim_start_matches(char::is_whitespace);
    }
    for _ in 0..2 {
        if !rest.starts_with('*') {
            break;
        }
        rest = &rest[1..];
    }
    let head = rest.get(..key.len())?;
    if !head.eq_ignore_ascii_case(key) {
        return None;
    }
    rest = &rest[key.len()..];
    for _ in 0..2 {
        if !rest.starts_with('*') {
            break;
        }
        rest = &rest[1..];
    }
    rest = rest.trim_start_matches(char::is_whitespace);
    rest = rest
        .strip_prefix(':')?
        .trim_start_matches(char::is_whitespace);
    Some(rest.strip_prefix('`').unwrap_or(rest))
}

fn tag_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = value_after_key(line, key)?;
    let end = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    (end > 0).then_some(&rest[..end])
}

fn class_tag(line: &str) -> Option<String> {
    tag_value(line, "class").map(|tag| tag.to_ascii_lowercase())
}

fn is_high_severity(line: &str) -> bool {
    tag_value(line, "severity").is_some_and(|value| {
        let lower = value.to_ascii_lowercase();
        lower.starts_with("high") || lower.starts_with("critical")
    })
}

pub fn scan_reviews(dir: &Path, threshold: u32) -> Result<RatchetReport> {
    if !dir.is_dir() {
        bail!("Reviews directory does not exist: {}", dir.display());
    }
    let mut paths: Vec<_> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();

    let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
    for path in &paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("review file name is not UTF-8")?;
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading review file {}", path.display()))?;
        let mut last_class: Option<String> = None;
        for line in text.lines() {
            if let Some(cls) = class_tag(line) {
                let entry = counts.entry(cls.clone()).or_default();
                entry.count += 1;
                if !entry.reviews.iter().any(|r| r == name) {
                    entry.reviews.push(name.to_owned());
                }
                last_class = Some(cls);
                continue;
            }
            if is_high_severity(line) {
                if let Some(cls) = last_class.as_deref() {
                    counts.entry(cls.to_owned()).or_default().high += 1;
                }
            } else if line.trim().is_empty() {
                last_class = None;
            }
        }
    }

    let mut classes = Vec::new();
    let mut pushdown_candidates = Vec::new();
    for (class_name, c) in counts {
        let entry = ClassEntry {
            class_name,
            count: c.count,
            high_severity: c.high,
            reviews: c.reviews,
            pushdown_candidate: c.count >= threshold || c.high > 0,
        };
        if entry.pushdown_candidate {
            pushdown_candidates.push(entry.clone());
        }
        classes.push(entry);
    }
    Ok(RatchetReport {
        reviews_scanned: paths.len() as u32,
        threshold,
        classes,
        pushdown_candidates,
    })
}

pub fn report_text(r: &RatchetReport) -> String {
    let mut out = format!(
        "Scanned {} review file(s) (threshold={}):\n",
        r.reviews_scanned, r.threshold
    );
    for entry in &r.classes {
        let flag = if entry.pushdown_candidate {
            " [PUSHDOWN]"
        } else {
            ""
        };
        out.push_str(&format!(
            "  - {}: count={}, high={}, reviews={}{}\n",
            entry.class_name,
            entry.count,
            entry.high_severity,
            entry.reviews.join(","),
            flag
        ));
    }
    out
}

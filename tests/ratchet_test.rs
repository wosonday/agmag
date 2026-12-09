use std::fs;

use agmag::ratchet::{ClassEntry, RatchetReport, report_text, scan_reviews};
use tempfile::TempDir;

fn reviews() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn write(dir: &TempDir, name: &str, body: &str) {
    fs::write(dir.path().join(name), body).unwrap();
}

fn four_files() -> TempDir {
    let dir = reviews();
    write(&dir, "a-1.md", "class: try-except-in-tests\n");
    write(&dir, "b-1.md", "class: try-except-in-tests\n");
    write(&dir, "c-1.md", "class: security\nseverity: high\n");
    write(&dir, "d-1.md", "class: other\n");
    dir
}

fn by_class<'a>(r: &'a RatchetReport, name: &str) -> &'a ClassEntry {
    r.classes
        .iter()
        .find(|c| c.class_name == name)
        .unwrap_or_else(|| panic!("missing class {name}"))
}

#[test]
fn flags_repeated_and_high_severity_classes() {
    let dir = four_files();
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert_eq!(r.reviews_scanned, 4);
    assert_eq!(r.threshold, 2);
    let flagged: Vec<&str> = r
        .pushdown_candidates
        .iter()
        .map(|c| c.class_name.as_str())
        .collect();
    assert_eq!(flagged, ["security", "try-except-in-tests"]);
    let repeated = by_class(&r, "try-except-in-tests");
    assert_eq!(repeated.count, 2);
    assert_eq!(repeated.high_severity, 0);
    let names: Vec<&str> = repeated.reviews.iter().map(String::as_str).collect();
    assert_eq!(names, ["a-1.md", "b-1.md"]);
    assert_eq!(by_class(&r, "security").high_severity, 1);
    assert!(!by_class(&r, "other").pushdown_candidate);
}

#[test]
fn single_minor_class_is_not_a_candidate() {
    let dir = reviews();
    write(&dir, "a-1.md", "class: spec\n");
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert!(r.pushdown_candidates.is_empty());
    let r = scan_reviews(dir.path(), 1).unwrap();
    assert_eq!(r.pushdown_candidates.len(), 1);
    assert_eq!(r.pushdown_candidates[0].class_name, "spec");
}

#[test]
fn severity_after_blank_line_is_ignored() {
    let dir = reviews();
    write(&dir, "a-1.md", "class: spec\n\nseverity: high\n");
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert_eq!(by_class(&r, "spec").high_severity, 0);
}

#[test]
fn markdown_prefixes_match() {
    let dir = reviews();
    write(
        &dir,
        "a-1.md",
        "- **class**: `concurrency`\n* class: Spec — text\nclassification: x\n",
    );
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert_eq!(r.classes.len(), 2, "unexpected classes: {:?}", r.classes);
    assert_eq!(by_class(&r, "concurrency").count, 1);
    assert_eq!(by_class(&r, "spec").count, 1);
    assert!(r.classes.iter().all(|c| c.class_name != "x"));
}

#[test]
fn class_in_code_fence_still_counts() {
    let dir = reviews();
    write(&dir, "a-1.md", "```md\nclass: spec\n```\n");
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert_eq!(by_class(&r, "spec").count, 1);
}

#[test]
fn missing_dir_is_an_error() {
    let dir = reviews();
    let missing = dir.path().join("no-reviews");
    let err = scan_reviews(&missing, 2).unwrap_err().to_string();
    assert!(err.contains("no-reviews"), "{err}");
    assert!(err.contains("does not exist"), "{err}");
}

#[test]
fn non_utf8_review_is_an_error_naming_the_file() {
    let dir = reviews();
    fs::write(dir.path().join("bad.md"), [0xffu8, 0xfe]).unwrap();
    let err = scan_reviews(dir.path(), 2).unwrap_err().to_string();
    assert!(err.contains("bad.md"), "{err}");
}

#[test]
fn text_format_matches_reference() {
    let dir = four_files();
    let r = scan_reviews(dir.path(), 2).unwrap();
    assert_eq!(
        report_text(&r),
        "Scanned 4 review file(s) (threshold=2):\n\
         \x20 - other: count=1, high=0, reviews=d-1.md\n\
         \x20 - security: count=1, high=1, reviews=c-1.md [PUSHDOWN]\n\
         \x20 - try-except-in-tests: count=2, high=0, reviews=a-1.md,b-1.md [PUSHDOWN]\n"
    );
}

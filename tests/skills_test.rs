use std::path::{Path, PathBuf};

use agmag::skills::{self, FrontMatter};

fn fm(text: &str) -> FrontMatter {
    skills::parse_front_matter(&format!("---\n{text}\n---\n"))
}

fn write_skill(root: &Path, dir: &str, front_matter: &str, body: &str) -> PathBuf {
    let d = root.join(dir);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("SKILL.md"),
        format!("---\n{front_matter}\n---\n\n{body}"),
    )
    .unwrap();
    d
}

#[test]
fn front_matter_plain_quoted_and_block_values() {
    let parsed = fm("name: tdd\ndescription: plain text\n");
    assert_eq!(parsed.name.as_deref(), Some("tdd"));
    assert_eq!(parsed.description.as_deref(), Some("plain text"));

    let parsed = fm("description: \"Use when \\\"x\\\"\"\n");
    assert_eq!(parsed.description.as_deref(), Some("Use when \"x\""));

    let parsed = fm("description: 'it''s'\n");
    assert_eq!(parsed.description.as_deref(), Some("it's"));

    let parsed = fm("description: >\n  line one\n  line two\nother: x\n");
    assert_eq!(parsed.description.as_deref(), Some("line one line two"));
    assert!(parsed.name.is_none());

    let parsed = fm("description: |-\n  a\n  b\n");
    assert_eq!(parsed.description.as_deref(), Some("a b"));

    let crlf_bom =
        "\u{feff}---\r\nname: tdd\r\ndescription: \"Use when \\\"x\\\"\"\r\n---\r\n\r\nbody";
    let parsed = skills::parse_front_matter(crlf_bom);
    assert_eq!(parsed.name.as_deref(), Some("tdd"));
    assert_eq!(parsed.description.as_deref(), Some("Use when \"x\""));
}

#[test]
fn no_front_matter_gives_none() {
    for text in [
        "",
        "name: tdd\ndescription: plain\n",
        "--- \nname: tdd\n---\n",
    ] {
        let parsed = skills::parse_front_matter(text);
        assert!(parsed.name.is_none(), "{text:?}");
        assert!(parsed.description.is_none(), "{text:?}");
    }
}

#[test]
fn unclosed_front_matter_gives_none() {
    for text in ["---\nname: tdd\ndescription: plain\n", "---\n"] {
        let parsed = skills::parse_front_matter(text);
        assert!(parsed.name.is_none(), "{text:?}");
        assert!(parsed.description.is_none(), "{text:?}");
    }
}

#[test]
fn indented_keys_are_ignored() {
    let parsed = fm("  name: wrong\nname: right\n");
    assert_eq!(parsed.name.as_deref(), Some("right"));

    let parsed = fm("description: >\n  first\n  name: inner\nname: right\n");
    assert_eq!(parsed.name.as_deref(), Some("right"));
    assert_eq!(parsed.description.as_deref(), Some("first name: inner"));
}

#[test]
fn valid_skill_name_rules() {
    let long = "a".repeat(64);
    for name in ["tdd", "Test-Driven.dev_2", long.as_str()] {
        assert!(skills::valid_skill_name(name), "{name}");
    }
    let too_long = "a".repeat(65);
    for name in ["", "-x", ".x", "a/b", "a b", too_long.as_str()] {
        assert!(!skills::valid_skill_name(name), "{name}");
    }
}

#[test]
fn scan_reads_one_level_sorted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    write_skill(&root, "b-skill", "name: b-skill\ndescription: B\n", "body");
    write_skill(&root, "a-skill", "name: a-skill\ndescription: A\n", "body");
    write_skill(&root, "nested/deeper", "name: deeper\n", "body");
    std::fs::create_dir_all(root.join("no-skill")).unwrap();
    std::fs::write(root.join("no-skill/README.md"), "hi").unwrap();

    let cat = skills::scan(&[root.display().to_string()]);
    assert_eq!(
        cat.skills
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["a-skill", "b-skill"]
    );
    assert!(cat.shadowed.is_empty());
    assert!(cat.warnings.is_empty(), "{:?}", cat.warnings);
}

#[test]
fn scan_name_falls_back_to_dir_and_skips_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    write_skill(&root, "fallback", "description: no name\n", "body");
    write_skill(&root, "good-dir", "name: bad name\n", "body");
    write_skill(&root, "bad name", "name: also bad\n", "body");

    let cat = skills::scan(&[root.display().to_string()]);
    assert_eq!(
        cat.skills
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["fallback", "good-dir"]
    );
    assert!(
        cat.warnings
            .iter()
            .any(|w| w.contains("bad name") || w.contains("invalid")),
        "{:?}",
        cat.warnings
    );
}

#[test]
fn scan_first_path_wins_and_reports_shadowed() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    let first_dir = write_skill(&first, "tdd", "name: tdd\ndescription: first\n", "body");
    let second_dir = write_skill(&second, "tdd", "name: tdd\ndescription: second\n", "body");

    let cat = skills::scan(&[first.display().to_string(), second.display().to_string()]);
    assert_eq!(cat.skills.len(), 1);
    assert_eq!(cat.skills[0].dir, first_dir);
    assert_eq!(cat.skills[0].description, "first");
    assert_eq!(cat.shadowed.len(), 1);
    assert_eq!(cat.shadowed[0].dir, second_dir);
    assert!(
        cat.warnings.iter().any(|w| w.contains("shadowed")),
        "{:?}",
        cat.warnings
    );
}

#[test]
fn scan_warns_on_relative_and_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    let cat = skills::scan(&["relative/path".into(), missing.display().to_string()]);
    assert!(cat.skills.is_empty());
    assert!(
        cat.warnings
            .iter()
            .any(|w| w.contains("skipped relative path") && w.contains("relative/path")),
        "{:?}",
        cat.warnings
    );
    assert!(
        cat.warnings
            .iter()
            .any(|w| w.contains("missing") && w.contains(&missing.display().to_string())),
        "{:?}",
        cat.warnings
    );
}

#[test]
fn scan_skips_oversized_skill_md() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    let big_dir = root.join("big");
    std::fs::create_dir_all(&big_dir).unwrap();
    let big = "x".repeat(1024 * 1024 + 1);
    std::fs::write(
        big_dir.join("SKILL.md"),
        format!("---\nname: big\n---\n\n{big}"),
    )
    .unwrap();

    let cat = skills::scan(&[root.display().to_string()]);
    assert!(cat.skills.is_empty(), "{:?}", cat.skills);
    assert!(
        cat.warnings.iter().any(|w| w.contains("big")),
        "{:?}",
        cat.warnings
    );
}

#[test]
fn front_matter_crlf_bom_is_identical_to_lf() {
    let lf = "---\nname: tdd\ndescription: >\n  line one\n  line two\nother: x\n---\n\nbody";
    let crlf_bom = format!("\u{feff}{}", lf.replace('\n', "\r\n"));
    assert_eq!(
        skills::parse_front_matter(&crlf_bom),
        skills::parse_front_matter(lf)
    );
}

#[test]
fn block_scalar_stops_at_next_key() {
    let parsed = fm("description: >\n  one\n  two\nname: tdd");
    assert_eq!(parsed.description.as_deref(), Some("one two"));
    assert_eq!(parsed.name.as_deref(), Some("tdd"));
}

#[test]
fn scan_skill_without_description_has_empty_description() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    write_skill(&root, "bare", "name: bare\n", "body");

    let cat = skills::scan(&[root.display().to_string()]);
    assert_eq!(cat.skills.len(), 1);
    assert_eq!(cat.skills[0].description, "");
}

#[test]
fn short_description_truncates_by_chars_not_bytes() {
    let long = "é".repeat(200);
    let short = skills::short_description(&long);
    assert_eq!(short.chars().count(), 161);
    assert!(short.ends_with('…'), "{short}");
}

#[test]
fn short_description_collapses_and_truncates() {
    assert_eq!(skills::short_description("a\t b\n  c"), "a b c");
    let exact = "a".repeat(160);
    assert_eq!(skills::short_description(&exact), exact);

    let long = "word ".repeat(80);
    let short = skills::short_description(&long);
    assert!(short.ends_with('…'), "{short}");
    assert!(short.chars().count() <= 161, "{}", short.chars().count());
    assert_eq!(short.chars().count(), 161);
}

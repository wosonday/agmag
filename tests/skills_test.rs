use std::path::{Path, PathBuf};

use agmag::config::SkillsCfg;
use agmag::skills::{self, Catalog, FrontMatter, ResourceError, SkillUri};
use serde_json::{Value, json};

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

#[test]
fn parse_uri_accepts_valid_forms() {
    assert_eq!(
        skills::parse_uri("skill://index.json").unwrap(),
        SkillUri::Index
    );
    for (uri, rel) in [
        ("skill://tdd/SKILL.md", &["SKILL.md"][..]),
        (
            "skill://tdd/references/a/b.md",
            &["references", "a", "b.md"][..],
        ),
    ] {
        assert_eq!(
            skills::parse_uri(uri).unwrap(),
            SkillUri::File {
                name: "tdd".to_string(),
                rel: rel.iter().map(|part| part.to_string()).collect(),
            },
        );
    }
}

#[test]
fn parse_uri_rejects_traversal_and_odd_chars() {
    for uri in [
        "file:///etc/passwd",
        "skill://",
        "skill://tdd",
        "skill://tdd/",
        "skill://tdd/notes.md",
        "skill://tdd/references",
        "skill://tdd/references/",
        "skill://../SKILL.md",
        "skill://bad name/SKILL.md",
        "skill://tdd/../x/SKILL.md",
        "skill://tdd/references/../../secret.txt",
        "skill://tdd/references/./a.md",
        "skill://tdd/references/..%2F..%2Fsecret",
        r"skill://tdd/references/a\..\..\secret",
        "skill://tdd/references/C:/Windows/win.ini",
        "skill://tdd/references//a.md",
        "skill://tdd/SKILL.md?x=1",
        "skill://tdd/SKILL.md#frag",
        "skill://tdd/references/a\u{0}b",
    ] {
        let result = skills::parse_uri(uri);
        assert!(
            matches!(result, Err(ResourceError::Invalid(_))),
            "{uri:?}: {result:?}"
        );
    }
}

#[test]
fn parse_uri_decodes_percent_escapes() {
    assert_eq!(
        skills::parse_uri("skill://tdd/references/my%20notes.md").unwrap(),
        SkillUri::File {
            name: "tdd".into(),
            rel: vec!["references".into(), "my notes.md".into()],
        }
    );
    assert_eq!(
        skills::parse_uri("skill://%74dd/SKILL.md").unwrap(),
        SkillUri::File {
            name: "tdd".into(),
            rel: vec!["SKILL.md".into()],
        }
    );
    assert_eq!(
        skills::parse_uri("skill://tdd/references/50%25.md").unwrap(),
        SkillUri::File {
            name: "tdd".into(),
            rel: vec!["references".into(), "50%.md".into()],
        }
    );
    for uri in [
        "skill://tdd/references/%4a.md",
        "skill://tdd/references/%4A.md",
    ] {
        assert_eq!(
            skills::parse_uri(uri).unwrap(),
            SkillUri::File {
                name: "tdd".into(),
                rel: vec!["references".into(), "J.md".into()],
            },
            "{uri}"
        );
    }
}

#[test]
fn parse_uri_rejects_bad_escapes() {
    for uri in [
        "skill://tdd/references/%",
        "skill://tdd/references/%4",
        "skill://tdd/references/%zz",
        "skill://tdd/references/%2e%2e",
        "skill://tdd/references/%2E",
        "skill://tdd/references/a%2Fb",
        "skill://tdd/references/a%5Cb",
        "skill://tdd/references/a%3Ab",
        "skill://tdd/references/a%00b",
        "skill://tdd/references/a%0Ab",
        "skill://tdd/references/a%FFb",
        "skill://tdd/references/a%3Fb",
        "skill://tdd/references/a%23b",
    ] {
        let result = skills::parse_uri(uri);
        assert!(
            matches!(result, Err(ResourceError::Invalid(_))),
            "{uri:?}: {result:?}"
        );
    }
}

fn skill_with_references(root: &Path) -> (Catalog, PathBuf) {
    let dir = write_skill(root, "skill-directory", "name: tdd", "Body\r\n");
    let references = dir.join("references");
    std::fs::create_dir(&references).unwrap();
    (skills::scan(&[root.display().to_string()]), references)
}

#[test]
fn read_skill_md_and_reference() {
    let root = tempfile::tempdir().unwrap();
    let (cat, references) = skill_with_references(root.path());
    std::fs::create_dir(references.join("nested")).unwrap();
    std::fs::write(references.join("nested/guide.md"), "# Guide\n").unwrap();
    std::fs::write(references.join("notes.txt"), "Notes\r\n").unwrap();
    std::fs::write(references.join("data.json"), "{\"example\": true}").unwrap();
    for (uri, mime, text) in [
        (
            "skill://tdd/SKILL.md",
            "text/markdown",
            "---\nname: tdd\n---\n\nBody\r\n",
        ),
        (
            "skill://tdd/references/nested/guide.md",
            "text/markdown",
            "# Guide\n",
        ),
        (
            "skill://tdd/references/notes.txt",
            "text/plain",
            "Notes\r\n",
        ),
        (
            "skill://tdd/references/data.json",
            "application/json",
            "{\"example\": true}",
        ),
    ] {
        let content = skills::read_resource(&cat, uri).unwrap();
        assert_eq!(
            (
                content.uri.as_str(),
                content.mime_type.as_str(),
                content.text.as_str()
            ),
            (uri, mime, text)
        );
    }
}

#[test]
fn read_decoded_reference() {
    let root = tempfile::tempdir().unwrap();
    let (cat, references) = skill_with_references(root.path());
    std::fs::write(references.join("my notes.md"), "# My notes\n").unwrap();
    let uri = "skill://tdd/references/my%20notes.md";
    let content = skills::read_resource(&cat, uri).unwrap();
    assert_eq!(content.uri, uri);
    assert_eq!(content.mime_type, "text/markdown");
    assert_eq!(content.text, "# My notes\n");
}

#[test]
fn read_unknown_skill_or_missing_file_is_not_found() {
    let root = tempfile::tempdir().unwrap();
    let (cat, _) = skill_with_references(root.path());
    for uri in [
        "skill://unknown/SKILL.md",
        "skill://Tdd/SKILL.md",
        "skill://skill-directory/SKILL.md",
        "skill://tdd/references/missing.md",
    ] {
        let result = skills::read_resource(&cat, uri);
        assert!(
            matches!(result, Err(ResourceError::NotFound(_))),
            "{uri}: {result:?}"
        );
    }
}

#[test]
fn read_index_json_lists_all_skills() {
    let root = tempfile::tempdir().unwrap();
    let b = write_skill(
        root.path(),
        "beta-dir",
        "name: beta\ndescription: B   skill",
        "body",
    );
    let a = write_skill(root.path(), "alpha", "description: A", "body");
    let cat = skills::scan(&[root.path().display().to_string()]);
    let content = skills::read_resource(&cat, "skill://index.json").unwrap();
    assert_eq!(content.uri, "skill://index.json");
    assert_eq!(content.mime_type, "application/json");
    let index: Value = serde_json::from_str(&content.text).unwrap();
    assert_eq!(
        index,
        json!({"skills": [
            {"name": "alpha", "description": "A", "uri": "skill://alpha/SKILL.md", "dir": a, "builtin": false},
            {"name": "beta", "description": "B skill", "uri": "skill://beta/SKILL.md", "dir": b, "builtin": false},
        ]}),
    );
}

#[test]
fn list_resources_returns_metadata_only() {
    let root = tempfile::tempdir().unwrap();
    let description = format!("a  {}", "b".repeat(200));
    write_skill(
        root.path(),
        "tdd",
        &format!("description: {description}"),
        "body",
    );
    let cat = skills::scan(&[root.path().display().to_string()]);
    assert_eq!(
        skills::list_resources(&cat),
        vec![
            json!({
                "uri": "skill://index.json",
                "name": "skill-index",
                "description": "Catalog of all skills (JSON)",
                "mimeType": "application/json",
            }),
            json!({
                "uri": "skill://tdd/SKILL.md",
                "name": "tdd",
                "description": format!("a {}…", "b".repeat(158)),
                "mimeType": "text/markdown",
            }),
        ],
    );
}

#[test]
fn read_rejects_large_and_binary_files() {
    let root = tempfile::tempdir().unwrap();
    let (cat, references) = skill_with_references(root.path());
    std::fs::write(references.join("big.md"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    std::fs::write(references.join("binary.md"), [0xff, 0xfe]).unwrap();
    for uri in [
        "skill://tdd/references/big.md",
        "skill://tdd/references/binary.md",
    ] {
        let result = skills::read_resource(&cat, uri);
        assert!(
            matches!(result, Err(ResourceError::Invalid(_))),
            "{uri}: {result:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn read_rejects_symlink_escape() {
    let root = tempfile::tempdir().unwrap();
    let (cat, references) = skill_with_references(root.path());
    let outside = root.path().join("outside.md");
    std::fs::write(&outside, "outside").unwrap();
    std::os::unix::fs::symlink(outside, references.join("link.md")).unwrap();
    let result = skills::read_resource(&cat, "skill://tdd/references/link.md");
    assert!(matches!(result, Err(ResourceError::Invalid(message)) if message.contains("escapes")));
}

#[test]
fn read_reference_dir_is_invalid() {
    let root = tempfile::tempdir().unwrap();
    let (cat, references) = skill_with_references(root.path());
    std::fs::create_dir(references.join("sub")).unwrap();
    let result = skills::read_resource(&cat, "skill://tdd/references/sub");
    assert!(
        matches!(result, Err(ResourceError::Invalid(_))),
        "{result:?}"
    );
}

#[test]
fn resolve_csv() {
    let root = tempfile::tempdir().unwrap();
    let a = write_skill(root.path(), "a-skill", "name: a-skill", "body").join("SKILL.md");
    let b = write_skill(root.path(), "other-dir", "name: b-skill", "body").join("SKILL.md");
    let cat = skills::scan(&[root.path().display().to_string()]);
    assert!(a.is_absolute() && b.is_absolute());
    assert_eq!(
        skills::resolve(&cat, " b-skill, a-skill,,b-skill ").unwrap(),
        vec![("b-skill".to_string(), b), ("a-skill".to_string(), a)],
    );
    let error = skills::resolve(&cat, "a-skill, nope, nada")
        .unwrap_err()
        .to_string();
    assert!(error.contains("nope") && error.contains("nada"), "{error}");
}

#[test]
fn builtins_parse_and_are_named_after_their_dir() {
    assert_eq!(skills::BUILTIN_SKILLS.len(), 3);
    for (name, text) in skills::BUILTIN_SKILLS {
        let fm = skills::parse_front_matter(text);
        assert_eq!(fm.name.as_deref(), Some(name), "{name}");
        assert!(
            !fm.description.as_deref().unwrap_or("").trim().is_empty(),
            "{name}"
        );
        assert!(skills::valid_skill_name(name), "{name}");
    }
}

#[test]
fn builtin_skills_teach_english_kinds() {
    for (name, kinds) in [
        ("agm-worker-protocol", &["REPORT", "QUESTION"][..]),
        ("agm-reviewer-protocol", &["PASS", "FAIL"][..]),
    ] {
        let (_, text) = skills::BUILTIN_SKILLS
            .iter()
            .find(|(skill, _)| *skill == name)
            .unwrap();
        for kind in kinds {
            assert!(text.contains(&format!("--type {kind} --task")), "{name}");
        }
        for (_, legacy) in agmag::actions::LEGACY_KINDS {
            assert!(!text.contains(legacy), "{name}: {legacy}");
        }
    }
}

#[test]
fn builtin_skills_cover_0_10_1_rules() {
    let cat = skills::catalog(&SkillsCfg {
        paths: vec![],
        builtin: true,
    });
    for (name, rules) in [
        (
            "agm-worker-protocol",
            &[
                "files_allowed",
                "The gate rejects lint, type and test suppressions",
            ][..],
        ),
        ("agm-reviewer-protocol", &["scope breach"][..]),
        ("agm-branch-ready-protocol", &["audit receipt"][..]),
    ] {
        let uri = format!("skill://{name}/SKILL.md");
        let content = skills::read_resource(&cat, &uri).unwrap();
        for rule in rules {
            assert!(content.text.contains(rule), "{name} is missing {rule:?}");
        }
        if name == "agm-worker-protocol" {
            for suppression in ["eslint", "noqa", "ts-ignore", "ts-nocheck"] {
                assert!(
                    !content.text.contains(suppression),
                    "{name} lists {suppression}"
                );
            }
        }
    }
}

#[test]
fn reviewer_skill_does_not_repeat_class_list() {
    let cat = skills::catalog(&SkillsCfg {
        paths: vec![],
        builtin: true,
    });
    let content = skills::read_resource(&cat, "skill://agm-reviewer-protocol/SKILL.md").unwrap();
    for tag in ["try-except-scope", "lint-bypass-directives", "class: scope"] {
        assert!(!content.text.contains(tag), "reviewer skill repeats {tag}");
    }
    assert!(content.text.contains("tags listed in your brief"));
}

#[test]
fn catalog_merges_builtins() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    let disk = write_skill(
        &root,
        "agm-worker-protocol",
        "name: agm-worker-protocol\ndescription: Disk copy",
        "disk body",
    );
    write_skill(&root, "tdd", "name: tdd\ndescription: Test driven", "body");
    let paths = vec![root.display().to_string()];

    let cat = skills::catalog(&SkillsCfg {
        paths: paths.clone(),
        builtin: true,
    });
    assert_eq!(
        cat.skills
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "agm-branch-ready-protocol",
            "agm-reviewer-protocol",
            "agm-worker-protocol",
            "tdd"
        ]
    );
    let worker = cat
        .skills
        .iter()
        .find(|s| s.name == "agm-worker-protocol")
        .unwrap();
    assert!(worker.builtin.is_some());
    assert_eq!(cat.shadowed.len(), 1);
    assert_eq!(cat.shadowed[0].dir, disk);
    assert!(
        cat.warnings
            .iter()
            .any(|w| w.contains("shadowed by built-in")),
        "{:?}",
        cat.warnings
    );

    let cat = skills::catalog(&SkillsCfg {
        paths,
        builtin: false,
    });
    assert_eq!(
        cat.skills
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["agm-worker-protocol", "tdd"]
    );
    assert!(cat.shadowed.is_empty());
}

#[test]
fn read_builtin_resource() {
    let cat = skills::catalog(&SkillsCfg {
        paths: vec![],
        builtin: true,
    });
    let embedded = skills::BUILTIN_SKILLS
        .iter()
        .find(|(name, _)| *name == "agm-worker-protocol")
        .unwrap()
        .1;
    let content = skills::read_resource(&cat, "skill://agm-worker-protocol/SKILL.md").unwrap();
    assert_eq!(content.text, embedded);
    assert_eq!(content.mime_type, "text/markdown");
    assert_eq!(content.uri, "skill://agm-worker-protocol/SKILL.md");

    let result = skills::read_resource(&cat, "skill://agm-worker-protocol/references/x.md");
    assert!(
        matches!(result, Err(ResourceError::NotFound(_))),
        "{result:?}"
    );

    let index: Value = serde_json::from_str(
        &skills::read_resource(&cat, "skill://index.json")
            .unwrap()
            .text,
    )
    .unwrap();
    assert_eq!(index["skills"][0]["builtin"], true);
    assert_eq!(index["skills"][0]["dir"], "");
}

#[test]
fn materialize_only_requested_builtins() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("builtin-0.8.0");
    let mut cat = skills::catalog(&SkillsCfg {
        paths: vec![],
        builtin: true,
    });
    skills::materialize_builtins_where(&mut cat, &root, |_| false).unwrap();
    assert!(!root.exists(), "no built-in requested, nothing written");
    skills::materialize_builtins_where(&mut cat, &root, |n| n == "agm-worker-protocol").unwrap();
    assert!(root.join("agm-worker-protocol/SKILL.md").is_file());
    assert!(!root.join("agm-reviewer-protocol").exists());
}

#[test]
fn materialize_writes_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("builtin-0.8.0");
    let mut cat = skills::catalog(&SkillsCfg {
        paths: vec![],
        builtin: true,
    });
    let embedded = skills::BUILTIN_SKILLS
        .iter()
        .find(|(name, _)| *name == "agm-worker-protocol")
        .unwrap()
        .1;
    let target = root.join("agm-worker-protocol/SKILL.md");
    skills::materialize_builtins(&mut cat, &root).unwrap();
    {
        let skill = cat
            .skills
            .iter()
            .find(|s| s.name == "agm-worker-protocol")
            .unwrap();
        assert_eq!(skill.dir, root.join("agm-worker-protocol"));
        assert_eq!(skill.skill_md, target);
        assert_eq!(skill.builtin, Some(embedded));
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), embedded);

    let modified = std::fs::metadata(&target).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    skills::materialize_builtins(&mut cat, &root).unwrap();
    assert_eq!(
        std::fs::metadata(&target).unwrap().modified().unwrap(),
        modified,
        "an identical file must not be rewritten"
    );

    std::fs::write(&target, "stale\n").unwrap();
    skills::materialize_builtins(&mut cat, &root).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), embedded);
    assert_eq!(
        cat.skills
            .iter()
            .find(|s| s.name == "agm-worker-protocol")
            .unwrap()
            .skill_md,
        target
    );
}

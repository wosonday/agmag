use agmag::workflow::Tier;
use agmag::workflow::brief::{
    REQUIRED_FIELDS, Snc, files_allowed_patterns, parse_brief, parse_snc, tier_for_snc,
    validate_brief,
};

const FULL_BRIEF: &str = "task_id: abc\nowner: ceo\ntier: mid\nphase: implementation\nwork_type: feature\nponytail: full\nskills: none\nskill_refs: none\nfiles_allowed: src/\ngoal: validate briefs\nout_of_scope: other tasks\nverify: cargo test\n";

#[test]
fn files_allowed_rejects_absolute_dotdot_backslash() {
    for pattern in [
        "/src/a.rs",
        "C:/src/a.rs",
        "C:src/a.rs",
        "src/../a.rs",
        r"src\a.rs",
    ] {
        let brief = parse_brief(&format!("files_allowed: src/ok.rs, {pattern}"));
        assert!(files_allowed_patterns(&brief).is_err(), "{pattern}");
    }
}

#[test]
fn files_allowed_relative_globs_pass() -> anyhow::Result<()> {
    let brief = parse_brief("files_allowed: src/**/*.rs, , docs/, src/v..2/test?.rs,");
    assert_eq!(
        files_allowed_patterns(&brief)?,
        Some(vec![
            "src/**/*.rs".into(),
            "docs/".into(),
            "src/v..2/test?.rs".into()
        ]),
    );
    assert_eq!(files_allowed_patterns(&parse_brief("tier: fast"))?, None);
    Ok(())
}

#[test]
fn files_allowed_requires_at_least_one_pattern() {
    for raw in ["", ",", " , , "] {
        assert!(
            files_allowed_patterns(&parse_brief(&format!("files_allowed: {raw}"))).is_err(),
            "{raw}"
        );
    }
    assert_eq!(
        files_allowed_patterns(&parse_brief("files_allowed: , src/a.rs,")).unwrap(),
        Some(vec!["src/a.rs".into()])
    );
    assert!(files_allowed_patterns(&parse_brief("files_allowed: C/src/a.rs")).is_ok());
}

#[test]
fn tier_for_snc_matches_harness_table() {
    for (s, n, c, hotspot, expected) in [
        (0, 0, 0, false, Tier::Fast),
        (1, 0, 0, false, Tier::Fast),
        (0, 0, 1, false, Tier::Mid),
        (1, 1, 1, false, Tier::Mid),
        (2, 1, 1, false, Tier::Strong),
        (0, 0, 2, false, Tier::Strong),
        (0, 0, 0, true, Tier::Strong),
    ] {
        assert_eq!(tier_for_snc(Snc { s, n, c }, hotspot), expected);
    }
}

#[test]
fn parse_snc_accepts_slash_and_kv_rejects_out_of_range() {
    for raw in ["1/1/2", "S=1, N=1, C=2", " 1 / 1 / 2 note", "s=1 n=1 c=2"] {
        assert_eq!(parse_snc(raw), Some(Snc { s: 1, n: 1, c: 2 }), "{raw}");
    }
    for raw in ["3/0/0", "1/1", "high", "1/1/20", "S=3 N=0 C=0", ""] {
        assert_eq!(parse_snc(raw), None, "{raw}");
    }
}

#[test]
fn parse_snc_matches_harness_prefix_and_search_grammar() {
    for raw in [
        "1/1/2 explanation",
        "prefix S=1; N=1; C=2 suffix",
        "S=10 N=10 C=20",
    ] {
        assert_eq!(parse_snc(raw), Some(Snc { s: 1, n: 1, c: 2 }), "{raw}");
    }
    for raw in ["1/1/2x", "S=1\nN=1 C=2", "N=1 S=1 C=2"] {
        assert_eq!(parse_snc(raw), None, "{raw}");
    }
}

#[test]
fn brief_keeps_first_column_zero_value_even_when_empty() {
    let brief = parse_brief("skills:\nskills: tdd\n tier: strong\ngoal: first\ngoal: second\n");
    assert_eq!(brief.get("skills"), Some(""));
    assert_eq!(brief.get("tier"), None);
    assert_eq!(brief.get("goal"), Some("first"));
    assert_eq!(brief.get("missing"), None);
}

#[test]
fn snc_c2_on_fast_is_rejected() {
    assert_eq!(
        validate_brief(&parse_brief("snc: 0/0/2"), Tier::Fast, "abc", false, 3),
        ["tier fast is below SNC 0/0/2 (hotspot=false) → needs strong"]
    );
}

#[test]
fn snc_c2_on_strong_passes() {
    assert!(validate_brief(&parse_brief("snc: 0/0/2"), Tier::Strong, "abc", false, 3).is_empty());
}

#[test]
fn snc_hotspot_on_mid_is_rejected() {
    assert_eq!(
        validate_brief(
            &parse_brief("snc: 0/0/0\ntouches_hotspot: yes"),
            Tier::Mid,
            "abc",
            false,
            3
        ),
        ["tier mid is below SNC 0/0/0 (hotspot=true) → needs strong"]
    );
}

#[test]
fn snc_on_stronger_tier_passes() {
    assert!(validate_brief(&parse_brief("snc: 0/0/0"), Tier::Mid, "abc", false, 3).is_empty());
    assert!(
        validate_brief(
            &parse_brief("snc: 0/0/0\ntouches_hotspot: true"),
            Tier::Strong,
            "abc",
            false,
            3
        )
        .is_empty()
    );
}

#[test]
fn malformed_snc_is_rejected() {
    assert_eq!(
        validate_brief(&parse_brief("snc: high"), Tier::Strong, "abc", false, 3),
        ["snc: use S/N/C such as 1/1/2, each 0..2"]
    );
}

#[test]
fn mechanical_with_skills_is_rejected() {
    assert_eq!(
        validate_brief(
            &parse_brief("work_type: mechanical\nskills: tdd"),
            Tier::Fast,
            "abc",
            false,
            3
        ),
        ["work_type: mechanical needs an empty skills: field"]
    );
}

#[test]
fn mechanical_with_empty_or_none_skills_passes() {
    for skills in ["", "none", "None selected"] {
        assert!(
            validate_brief(
                &parse_brief(&format!("work_type: mechanical\nskills: {skills}")),
                Tier::Fast,
                "abc",
                false,
                3
            )
            .is_empty()
        );
    }
}

#[test]
fn yaml_list_skills_is_rejected() {
    assert_eq!(
        validate_brief(
            &parse_brief("skills:\n  - tdd"),
            Tier::Fast,
            "abc",
            false,
            3
        ),
        ["skills: must be one CSV line, not a YAML list"]
    );
}

#[test]
fn yaml_skills_check_uses_only_the_first_occurrence() {
    let brief = parse_brief(
        "tier: mid\ngate: cargo test\nskills: a, b\n\nExample to avoid:\nskills:\n  - tdd",
    );
    assert_eq!(brief.get("skills"), Some("a, b"));
    assert!(validate_brief(&brief, Tier::Mid, "abc", false, 3).is_empty());
    let brief = parse_brief("skills:\n  - tdd\nskills: a, b");
    assert_eq!(
        validate_brief(&brief, Tier::Mid, "abc", false, 3),
        ["skills: must be one CSV line, not a YAML list"]
    );
}

#[test]
fn csv_skills_passes() {
    for text in [
        "skills: a, b",
        "skills:\n  - ",
        "skills:\n- tdd",
        "skills: a\n  - tdd",
    ] {
        assert!(
            validate_brief(&parse_brief(text), Tier::Fast, "abc", false, 3).is_empty(),
            "{text}"
        );
    }
}

#[test]
fn brief_with_three_skills_passes() {
    let brief = parse_brief(&FULL_BRIEF.replace("skills: none", "skills: a, b, , c,"));
    for strict in [false, true] {
        assert!(validate_brief(&brief, Tier::Mid, "abc", strict, 3).is_empty());
    }
}

#[test]
fn brief_with_four_skills_is_rejected() {
    let brief = parse_brief(&FULL_BRIEF.replace("skills: none", "skills: a, b, c, d"));
    for strict in [false, true] {
        assert_eq!(
            validate_brief(&brief, Tier::Mid, "abc", strict, 3),
            ["skills: lists 4 skills; the limit is 3 ([workflow].max_brief_skills)"]
        );
        assert!(validate_brief(&brief, Tier::Mid, "abc", strict, 4).is_empty());
    }
}

#[test]
fn brief_skills_none_counts_zero() {
    for skills in ["", "none", "None selected, note a, note b, note c"] {
        let brief = parse_brief(&FULL_BRIEF.replace("skills: none", &format!("skills: {skills}")));
        for strict in [false, true] {
            assert!(validate_brief(&brief, Tier::Mid, "abc", strict, 3).is_empty());
        }
    }
}

#[test]
fn strict_reports_each_missing_field() {
    let errors = validate_brief(&parse_brief(""), Tier::Fast, "abc", true, 3);
    assert_eq!(errors.len(), 12);
    for field in REQUIRED_FIELDS {
        assert!(errors.contains(&format!("missing required field {field}:")));
    }
}

#[test]
fn strict_full_brief_passes() {
    assert!(validate_brief(&parse_brief(FULL_BRIEF), Tier::Mid, "abc", true, 3).is_empty());
}

#[test]
fn strict_task_id_mismatch_is_rejected() {
    assert_eq!(
        validate_brief(&parse_brief(FULL_BRIEF), Tier::Mid, "other", true, 3),
        ["task_id abc does not match other"]
    );
    assert!(validate_brief(&parse_brief(FULL_BRIEF), Tier::Mid, "other", false, 3).is_empty());
}

#[test]
fn old_style_brief_has_no_errors() {
    assert!(
        validate_brief(
            &parse_brief("tier: mid\ngate: cargo test\nskills: a, b\n"),
            Tier::Mid,
            "abc",
            false,
            3
        )
        .is_empty()
    );
}

#[test]
fn crlf_bom_brief_parses_like_lf() {
    let lf = parse_brief(FULL_BRIEF);
    let crlf = parse_brief(&format!("\u{feff}{}", FULL_BRIEF.replace('\n', "\r\n")));
    for field in REQUIRED_FIELDS {
        assert_eq!(crlf.get(field), lf.get(field));
    }
    assert!(validate_brief(&crlf, Tier::Mid, "abc", true, 3).is_empty());
    assert_eq!(
        validate_brief(
            &parse_brief("\u{feff}skills:\r\n  - tdd\r\n"),
            Tier::Fast,
            "abc",
            false,
            3
        ),
        ["skills: must be one CSV line, not a YAML list"]
    );
}

#[test]
fn invalid_hotspot_is_rejected_and_boolean_spellings_pass() {
    assert_eq!(
        validate_brief(
            &parse_brief("touches_hotspot: maybe"),
            Tier::Strong,
            "abc",
            false,
            3
        ),
        ["touches_hotspot: use true or false"]
    );
    for value in ["true", "FALSE", "Yes", "no", "1", "0"] {
        assert!(
            validate_brief(
                &parse_brief(&format!("touches_hotspot: {value}")),
                Tier::Strong,
                "abc",
                false,
                3
            )
            .is_empty()
        );
    }
}

#[test]
fn unknown_phase_is_rejected_and_all_harness_phases_pass() {
    assert_eq!(
        validate_brief(&parse_brief("phase: unknown"), Tier::Fast, "abc", false, 3),
        ["phase unknown is not a known phase"]
    );
    for phase in [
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
    ] {
        assert!(
            validate_brief(
                &parse_brief(&format!("phase: {phase}")),
                Tier::Fast,
                "abc",
                false,
                3
            )
            .is_empty()
        );
    }
}

#[test]
fn present_empty_content_fields_are_rejected_but_nonempty_pass() {
    assert_eq!(
        validate_brief(
            &parse_brief("files_allowed:\ngoal:\nverify:"),
            Tier::Fast,
            "abc",
            false,
            3
        ),
        [
            "files_allowed: cannot be empty",
            "goal: cannot be empty",
            "verify: cannot be empty"
        ]
    );
    assert!(
        validate_brief(
            &parse_brief("files_allowed: src/\ngoal: x\nverify: cargo test"),
            Tier::Fast,
            "abc",
            false,
            3
        )
        .is_empty()
    );
}

#[test]
fn strict_brief_config_is_opt_in_and_keeps_unknown_field_rejection() {
    let default: agmag::config::WorkflowCfg = toml::from_str("").unwrap();
    assert!(!default.strict_brief);
    let strict: agmag::config::WorkflowCfg = toml::from_str("strict_brief = true").unwrap();
    assert!(strict.strict_brief);
    assert!(toml::from_str::<agmag::config::WorkflowCfg>("strict_briefs = true").is_err());
}

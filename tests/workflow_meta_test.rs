use agmag::store::TaskRun;
use agmag::workflow::gate::{
    Side, commit_prefix_violations, lint_bypass_violations, lint_bypass_violations_with_files,
    out_of_scope_paths, path_allowed,
};
use agmag::workflow::{GateShell, Tier, meta};

#[test]
fn gate_shell_parse_and_resolve() {
    use GateShell::*;

    for (input, shell) in [
        ("", Platform),
        ("cmd", Cmd),
        (" PWSH ", Pwsh),
        ("powershell", PowerShell),
        ("sh", Sh),
        ("Bash", Bash),
    ] {
        assert_eq!(GateShell::parse(input), Some(shell));
        assert_eq!(GateShell::parse(shell.as_str()), Some(shell));
        if shell != Platform {
            assert_eq!(shell.resolve(), shell);
        }
    }
    assert_eq!(GateShell::parse("fish"), None);
    #[cfg(windows)]
    assert_eq!(Platform.resolve(), Cmd);
    #[cfg(unix)]
    assert_eq!(Platform.resolve(), Sh);
}

#[test]
fn shell_invocation_argv() {
    let invocation =
        |shell: GateShell| meta::shell_invocation(shell, shell.as_str().into(), "cargo test");
    let cmd = invocation(GateShell::Cmd);
    assert_eq!(cmd.args, ["/D", "/S", "/C"]);
    assert_eq!(cmd.raw_arg.as_deref(), Some("\"cargo test\""));

    for shell in [GateShell::Pwsh, GateShell::PowerShell] {
        let pwsh = invocation(shell);
        assert_eq!(
            pwsh.args,
            [
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$ErrorActionPreference = 'Stop'; cargo test; if ($LASTEXITCODE) { exit $LASTEXITCODE }",
            ]
        );
        assert_eq!(pwsh.raw_arg, None);
    }

    let bash = invocation(GateShell::Bash);
    assert_eq!(bash.args, ["-c", "cargo test"]);
    assert_eq!(bash.raw_arg, None);
}

#[test]
fn preflight_accepts_cmdlets_only_for_powershell() {
    for shell in [GateShell::Pwsh, GateShell::PowerShell] {
        assert!(meta::gate_preflight_for("Get-ChildItem", shell).is_ok());
        for invalid in ["Get--ChildItem", "Get-2ChildItem", "Get-Child-Item"] {
            assert!(meta::gate_preflight_for(invalid, shell).is_err());
        }
    }
    assert!(meta::gate_preflight_for("Get-ChildItem", GateShell::Sh).is_err());
    assert!(meta::gate_preflight("git --version").is_ok());
}

#[cfg(windows)]
#[test]
fn bash_never_resolves_to_system32() {
    if let (Some(root), Some(program)) = (
        std::env::var_os("SystemRoot"),
        meta::resolve_shell_program(GateShell::Bash),
    ) {
        assert!(
            !program
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(root.to_string_lossy().to_ascii_lowercase().as_str()),
            "{}",
            program.display()
        );
    }
}

#[cfg(windows)]
#[test]
fn sh_and_bash_skip_system_root_and_continue_path_search() {
    const CASE: &str = "AGMAG_TEST_SHELL_SEARCH";
    if let Some(expected) = std::env::var_os(CASE) {
        for shell in [GateShell::Sh, GateShell::Bash] {
            let program = meta::resolve_shell_program(shell).unwrap();
            let expected =
                std::path::PathBuf::from(&expected).join(format!("{}.EXE", shell.as_str()));
            assert_eq!(program, expected);
        }
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Windows");
    let system = root.join("System32");
    let installed = temp.path().join("Git");
    for dir in [&system, &installed] {
        std::fs::create_dir_all(dir).unwrap();
        for file in ["sh.EXE", "bash.EXE"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "sh_and_bash_skip_system_root_and_continue_path_search",
        ])
        .env(CASE, &installed)
        .env("SystemRoot", root.with_file_name("wINDOWS"))
        .env("PATH", std::env::join_paths([&system, &installed]).unwrap())
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn tier_parse_aliases_and_next() {
    for name in ["fast", "nhanh", "low", "FAST "] {
        assert_eq!(Tier::parse(name), Some(Tier::Fast), "{name}");
    }
    for name in ["mid", "vừa", "vua", "medium"] {
        assert_eq!(Tier::parse(name), Some(Tier::Mid), "{name}");
    }
    for name in ["strong", "mạnh", "manh", "high"] {
        assert_eq!(Tier::parse(name), Some(Tier::Strong), "{name}");
    }
    assert_eq!(Tier::parse("bogus"), None);
    assert_eq!(Tier::Fast.next(), Some(Tier::Mid));
    assert_eq!(Tier::Mid.next(), Some(Tier::Strong));
    assert_eq!(Tier::Strong.next(), None);
    assert_eq!(Tier::Fast.as_str(), "fast");
    assert_eq!(Tier::Mid.as_str(), "mid");
    assert_eq!(Tier::Strong.as_str(), "strong");
}

#[test]
fn parse_task_file_reads_front_matter_and_body_lines() {
    let text = "---\ntier: mid\n---\nverify: cargo test --offline; cargo clippy\n";
    let meta = meta::parse_task_file(text);
    assert_eq!(meta.tier.as_deref(), Some("mid"));
    assert_eq!(
        meta.verify.as_deref(),
        Some("cargo test --offline; cargo clippy")
    );
    assert_eq!(meta.gate, None);

    let crlf_bom =
        "\u{feff}---\r\ntier: mid\r\n---\r\nverify: cargo test --offline; cargo clippy\r\n"
            .to_string();
    assert_eq!(meta::parse_task_file(&crlf_bom), meta);

    let dupes = "tier: fast\ntier: mid\ngate: first\ngate: second\nverify:\n  tier: strong\n";
    let dupes = meta::parse_task_file(dupes);
    assert_eq!(dupes.tier.as_deref(), Some("fast"));
    assert_eq!(dupes.gate.as_deref(), Some("first"));
    assert_eq!(dupes.verify, None);
}

#[test]
fn valid_task_id_rules() {
    for id in ["a", "fix-1_x", &"x".repeat(24)] {
        assert!(meta::valid_task_id(id), "{id}");
    }
    for id in ["", &"x".repeat(25), "Upper", "a/b", "a b"] {
        assert!(!meta::valid_task_id(id), "{id}");
    }
}

#[test]
fn split_gate_trims_and_drops_empty() {
    assert_eq!(meta::split_gate(" a ; ;b && c "), vec!["a", "b && c"]);
}

#[test]
fn gate_preflight_checks_path() {
    assert!(meta::gate_preflight("git --version; echo ok").is_ok());
    let prose = meta::gate_preflight("Run the project's checks").unwrap_err();
    assert!(format!("{prose:#}").contains("Run"), "{prose:#}");
    assert!(meta::gate_preflight("definitely-not-a-program-xyz --x").is_err());
}

#[test]
fn tail_chars_is_char_safe() {
    assert_eq!(meta::tail_chars("ạbc", 2), "bc");
    assert_eq!(meta::tail_chars("ạbc", 9), "ạbc");
}

#[test]
fn stage_name_format_and_length() {
    assert!(meta::stage_name(&"x".repeat(24), 'w', 99).len() <= 32);
    assert_eq!(meta::stage_name("a", 'r', 3), "wf-a-r3");
}

#[test]
fn briefs_contain_contract() {
    let mut run = TaskRun {
        task_id: "abc".into(),
        worktree_path: "/repo.wt/abc".into(),
        branch: "feat/abc".into(),
        base_sha: "base123".into(),
        head_sha: Some("head456".into()),
        gate_cmd: "cargo test --offline".into(),
        ..Default::default()
    };
    let brief = meta::worker_brief(&run, "user");
    for token in [
        "abc",
        "/repo.wt/abc",
        "feat/abc",
        "cargo test --offline",
        "--type REPORT --task abc",
    ] {
        assert!(brief.contains(token), "worker brief lacks {token}: {brief}");
    }
    assert!(!brief.contains("Previous attempt failed:"));

    run.brief_extra = Some("retry this".into());
    assert!(meta::worker_brief(&run, "user").contains("Previous attempt failed:\nretry this"));

    let review = meta::reviewer_brief(&run, "user");
    assert!(review.contains("--type PASS"), "{review}");
    assert!(review.contains("--type FAIL"), "{review}");
    assert!(review.contains("base123"), "{review}");
    assert!(review.contains("head456"), "{review}");

    let docs = meta::docs_brief(&run, "user");
    assert!(docs.contains("abc"), "{docs}");
    let feedback = meta::gate_feedback(1, "fast", "cargo test", "boom");
    assert!(feedback.contains("boom"), "{feedback}");
}

const NEUTRAL_BYPASS_LINE: &str = "Do not add lint, type or test suppressions or edit lint, type, test or CI config; the gate rejects them.";

#[test]
fn worker_and_reviewer_briefs_carry_neutral_bypass_line() {
    let run = TaskRun::default();
    for brief in [
        meta::worker_brief(&run, "user"),
        meta::reviewer_brief(&run, "user"),
    ] {
        assert!(
            brief.lines().any(|line| line == NEUTRAL_BYPASS_LINE),
            "{brief}"
        );
        assert!(!brief.contains("eslint-disable"), "{brief}");
    }
}

#[test]
fn docs_brief_has_no_bypass_line() {
    let brief = meta::docs_brief(&TaskRun::default(), "user");
    for rule in [NEUTRAL_BYPASS_LINE, "eslint-disable"] {
        assert!(!brief.contains(rule), "{brief}");
    }
}

#[test]
fn briefs_use_english_kinds() {
    let run = TaskRun {
        task_id: "abc".into(),
        ..Default::default()
    };
    for (brief, kinds) in [
        (
            meta::worker_brief(&run, "user"),
            &["REPORT", "QUESTION"][..],
        ),
        (
            meta::reviewer_brief(&run, "user"),
            &["PASS", "FAIL", "QUESTION"][..],
        ),
        (meta::docs_brief(&run, "user"), &["REPORT", "QUESTION"][..]),
    ] {
        for kind in kinds {
            assert!(
                brief.contains(&format!("--type {kind} --task abc")),
                "{brief}"
            );
        }
        for (_, legacy) in agmag::actions::LEGACY_KINDS {
            assert!(!brief.contains(legacy), "{brief}");
        }
    }
}

#[test]
fn reviewer_brief_names_review_record() {
    let run = TaskRun {
        task_id: "abc".into(),
        review_rounds: 1,
        head_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
        ..Default::default()
    };
    let brief = meta::reviewer_brief(&run, "user");
    for instruction in [
        "callers and tests checked",
        "docs-only changes",
        "Note any gaps",
        "start with verdict: PASS or verdict: FAIL",
        "class: <tag>",
    ] {
        assert!(
            brief.contains(instruction),
            "missing {instruction}: {brief}"
        );
    }
    assert!(brief.ends_with(
        "Review record: before sending your verdict, write .agents/reviews/abc-2.md that names commit 0123456789ab, and commit only that file."
    ));
}

#[test]
fn reviewer_brief_lists_every_review_class() {
    let brief = meta::reviewer_brief(&TaskRun::default(), "user");
    let (_, allowed) = brief.split_once("Allowed tags: ").unwrap();
    let (tags, _) = allowed.split_once('.').unwrap();
    assert_eq!(
        tags.split(", ").collect::<Vec<_>>(),
        agmag::branches::REVIEW_CLASSES
    );
}

#[test]
fn path_allowed_star_stays_in_segment() {
    let patterns = ["src/*.rs".into()];
    assert!(path_allowed(&patterns, "src/a.rs"));
    assert!(!path_allowed(&patterns, "src/x/a.rs"));
    assert!(!path_allowed(&patterns, "Src/a.rs"));
}

#[test]
fn path_allowed_double_star_and_dir_prefix() {
    let patterns = ["src/**/*.rs".into(), "docs/".into()];
    assert!(path_allowed(&patterns, "src/a.rs"));
    assert!(path_allowed(&patterns, "src/x/y/a.rs"));
    assert!(path_allowed(&patterns, "docs/a/b.md"));
    assert!(!path_allowed(&patterns, "docs"));
    assert!(!path_allowed(&patterns, "docsx/a.md"));
    assert!(!path_allowed(&["src/ab**.rs".into()], "src/ab/a.rs"));
    assert!(path_allowed(&["src/*/".into()], "src/x/y/a.rs"));
    assert!(!path_allowed(&["src/*/".into()], "src/a.rs"));
}

#[test]
fn path_allowed_question_matches_one_character_in_a_segment() {
    let patterns = ["src/?.rs".into()];
    assert!(path_allowed(&patterns, "src/é.rs"));
    assert!(!path_allowed(&patterns, "src/ab.rs"));
    assert!(!path_allowed(&patterns, "src/.rs"));
    assert!(!path_allowed(&patterns, "src//.rs"));
}

#[test]
fn agents_dir_is_always_allowed() {
    assert!(path_allowed(&[], ".agents/tasks/a.md"));
    assert!(!path_allowed(&[], ".agents-other/a.md"));
    for path in ["x/.agents/a.md", ".agents"] {
        assert!(!path_allowed(&[], path), "{path}");
        assert!(path_allowed(&[path.into()], path), "{path}");
    }
}

#[test]
fn path_allowed_rejects_parent_segments_even_with_matching_patterns() {
    for path in [".agents/../Cargo.toml", "src/../a.rs", "../a.rs", "src/.."] {
        assert!(!path_allowed(&["**".into(), path.into()], path), "{path}");
    }
    for path in [".agents/v..2/a.md", "src/v..2/a.rs"] {
        assert!(path_allowed(&["src/**".into()], path), "{path}");
    }
}

#[test]
fn unreadable_scope_entries_fail_closed_but_empty_diff_passes() {
    for diff in ["unreadable entry\n", "diff --git broken\n"] {
        assert_eq!(
            out_of_scope_paths(diff, &["**".into()]),
            ["<unreadable diff entry>"]
        );
    }
    for diff in ["", " \n"] {
        assert!(out_of_scope_paths(diff, &[]).is_empty());
    }
}

#[test]
fn submodule_log_paths_are_checked() {
    let diff = "Submodule vendor/sub 1111111..2222222:\n  > bump\n";
    assert_eq!(
        out_of_scope_paths(diff, &["src/a.rs".into()]),
        ["vendor/sub"]
    );
    assert!(out_of_scope_paths(diff, &["vendor/sub".into()]).is_empty());
}

#[test]
fn submodule_log_lines_are_each_checked() {
    let scope = ["src/a.rs".to_string(), "vendor/ok".to_string()];
    let mixed = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1 +1 @@
-a
+b
Submodule vendor/sub 1111111..2222222:
  > bump
";
    assert_eq!(out_of_scope_paths(mixed, &scope), ["vendor/sub"]);
    let several = "Submodule vendor/evil 1111111..2222222:
  > a
Submodule vendor/ok 3333333..4444444:
  > b
";
    assert_eq!(out_of_scope_paths(several, &scope), ["vendor/evil"]);
    let suffixed = "Submodule vendor/ok 2222222...1111111 (rewind):
Submodule vendor/ok 0000000...2222222 (new submodule)
";
    assert!(out_of_scope_paths(suffixed, &scope).is_empty());
    assert_eq!(
        out_of_scope_paths(
            "Submodule vendor/ok contains modified content
",
            &scope
        ),
        ["<unreadable diff entry>"]
    );
}

#[test]
fn binary_mode_only_and_empty_new_files_are_readable() {
    let scope = ["src/**".to_string()];
    for diff in [
        "diff --git a/src/a.png b/src/a.png
new file mode 100644
index 0000000..1111111
Binary files /dev/null and b/src/a.png differ
",
        "diff --git a/src/run.sh b/src/run.sh
old mode 100644
new mode 100755
",
        "diff --git a/src/empty.rs b/src/empty.rs
new file mode 100644
index 0000000..e69de29
",
    ] {
        assert!(out_of_scope_paths(diff, &scope).is_empty(), "{diff}");
        assert_eq!(
            out_of_scope_paths(&diff.replace("src/", "lib/"), &scope).len(),
            1,
            "{diff}"
        );
    }
}

#[test]
fn gitlinks_and_symlinks_obey_scope() {
    for mode in ["160000", "120000"] {
        let diff = format!(
            "diff --git a/vendor/sub b/vendor/sub\nindex 1111111..2222222 {mode}\n--- a/vendor/sub\n+++ b/vendor/sub\n@@ -1 +1 @@\n-old\n+new\n"
        );
        assert_eq!(
            out_of_scope_paths(&diff, &["src/a.rs".into()]),
            ["vendor/sub"],
            "{mode}"
        );
        assert!(out_of_scope_paths(&diff, &["vendor/sub".into()]).is_empty());
    }
}

#[test]
fn deleted_files_obey_scope() {
    let diff = "diff --git a/secret.rs b/secret.rs\ndeleted file mode 100644\n--- a/secret.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-secret\n";
    assert_eq!(
        out_of_scope_paths(diff, &["src/a.rs".into()]),
        ["secret.rs"]
    );
    assert!(out_of_scope_paths(diff, &["secret.rs".into()]).is_empty());
}

#[test]
fn copy_headers_check_both_paths_even_with_ambiguous_diff_header() {
    let diff = "diff --git a/src/a.rs b/evil b/src/a.rs\nsimilarity index 100%\ncopy from src/a.rs\ncopy to evil b/src/a.rs\n";
    assert_eq!(
        out_of_scope_paths(diff, &["src/**".into()]),
        ["evil b/src/a.rs"]
    );
    assert_eq!(
        out_of_scope_paths(diff, &["evil b/src/a.rs".into()]),
        ["src/a.rs"]
    );
    assert!(out_of_scope_paths(diff, &["**".into()]).is_empty());
}

const SCOPE_RENAME: &str = "\
diff --git a/src/a.rs b/docs/b.rs
similarity index 100%
rename from src/a.rs
rename to docs/b.rs
";

#[test]
fn rename_out_of_scope_is_blocked() {
    assert_eq!(
        out_of_scope_paths(SCOPE_RENAME, &["src/".into()]),
        ["docs/b.rs"]
    );
    assert_eq!(
        out_of_scope_paths(SCOPE_RENAME, &["docs/".into()]),
        ["src/a.rs"]
    );
    assert_eq!(
        out_of_scope_paths(&SCOPE_RENAME.repeat(2), &[]),
        ["docs/b.rs", "src/a.rs"],
    );
}

#[test]
fn rename_within_scope_passes() {
    assert!(out_of_scope_paths(SCOPE_RENAME, &["**/*.rs".into()]).is_empty());
}

#[test]
fn quoted_path_is_unquoted_before_matching() {
    let diff = r#"diff --git "a/src/\303\251 a.rs" "b/src/\303\251 a.rs"
new file mode 100644
--- /dev/null
+++ "b/src/\303\251 a.rs"
@@ -0,0 +1 @@
+fn main() {}
"#;
    assert!(out_of_scope_paths(diff, &["src/é a.rs".into()]).is_empty());
    assert_eq!(out_of_scope_paths(diff, &[]), ["src/é a.rs"]);
}

#[test]
fn lint_bypass_flags_added_js_ts_lines_only() {
    let diff = "\
diff --git a/src/a.ts b/src/a.ts
--- a/src/a.ts
+++ b/src/a.ts
@@ -0,0 +1 @@
+// eslint-disable-next-line
diff --git a/b.tsx b/b.tsx
--- a/b.tsx
+++ b/b.tsx
@@ -1 +1 @@
+// @ts-ignore old
diff --git a/c.mjs b/c.mjs
--- a/c.mjs
+++ b/c.mjs
@@ -0,0 +1 @@
+// @ts-nocheck
diff --git a/README.md b/README.md
--- a/README.md
+++ b/README.md
@@ -0,0 +1 @@
+// eslint-disable-next-line
diff --git a/d.ts b/d.ts
--- a/d.ts
+++ b/d.ts
@@ -1 +0,0 @@
-// eslint-disable-line
";
    let found = lint_bypass_violations(diff);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found[0].starts_with("src/a.ts:"), "{found:#?}");
    assert!(found[1].starts_with("b.tsx:"), "{found:#?}");
    assert!(found[2].starts_with("c.mjs:"), "{found:#?}");
}

#[test]
fn lint_bypass_flags_python_suppressions() {
    let diff = "\
diff --git a/module.py b/module.py
--- a/module.py
+++ b/module.py
@@ -1 +1,3 @@
-import old  # noqa
+    import os  #NoQa: F401
+import sys  #     ruff: nOqA
+text = '# type: ignore'  # example
diff --git a/module.pyi b/module.pyi
--- a/module.pyi
+++ b/module.pyi
@@ -0,0 +1 @@
+from optional import X  # pyright: ignore[reportMissingImports]
";
    assert_eq!(
        lint_bypass_violations(diff),
        [
            "module.py: import os  #NoQa: F401",
            "module.py: import sys  #     ruff: nOqA",
            "module.py: text = '# type: ignore'  # example",
            "module.pyi: from optional import X  # pyright: ignore[reportMissingImports]",
        ]
    );
}

#[test]
fn lint_bypass_flags_rust_suppressions() {
    let diff = r##"diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -1 +1,7 @@
-#[allow(unused_imports)]
+#![allow(dead_code)]
+#![expect(unused_variables)]
+#[allow(dead_code)]
+#[expect(unused_variables)]
+#[cfg_attr(test, allow(dead_code), expect(unused_variables))]
+#![cfg_attr(test, expect(dead_code))]
+const EXAMPLE: &str = "#[allow(dead_code)]";
"##;
    assert_eq!(
        lint_bypass_violations(diff),
        [
            "lib.rs: #![allow(dead_code)]",
            "lib.rs: #![expect(unused_variables)]",
            "lib.rs: #[allow(dead_code)]",
            "lib.rs: #[expect(unused_variables)]",
            "lib.rs: #[cfg_attr(test, allow(dead_code), expect(unused_variables))]",
            "lib.rs: #![cfg_attr(test, expect(dead_code))]",
            "lib.rs: const EXAMPLE: &str = \"#[allow(dead_code)]\";",
        ]
    );
}

#[test]
fn lint_bypass_flags_each_multiline_rust_suppression_once() {
    let diff = "\
diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -0,0 +1,13 @@
+#[cfg_attr(
+    test,
+    allow(dead_code),
+    expect(unused_variables)
+)]
+#[allow(
+    dead_code,
+    reason = \"keep helper\"
+)]
+#![cfg_attr(
+    test,
+    expect(dead_code)
+)]
";
    assert_eq!(
        lint_bypass_violations(diff),
        [
            "lib.rs: #[cfg_attr(",
            "lib.rs: #[allow(",
            "lib.rs: #![cfg_attr("
        ]
    );
}

#[test]
fn lint_bypass_resets_pending_cfg_attr_when_new_attribute_starts() {
    let diff = "\
diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -0,0 +1,2 @@
+const MSG: &str = \"#[cfg_attr(\";
+#[allow(dead_code)]
";
    assert_eq!(
        lint_bypass_violations(diff),
        ["lib.rs: #[allow(dead_code)]"]
    );
}

#[test]
fn lint_bypass_flags_multiline_cfg_attr_once_when_hunk_ends_before_close() {
    let diff = "\
diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -0,0 +1,2 @@
+#[cfg_attr(
+    allow(dead_code)
";
    assert_eq!(lint_bypass_violations(diff), ["lib.rs: #[cfg_attr("]);
}

#[test]
fn lint_bypass_flags_multiline_allow_once_when_hunk_ends_before_close() {
    let diff = "\
diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -0,0 +1,2 @@
+#[allow(
+    dead_code,
";
    assert_eq!(lint_bypass_violations(diff), ["lib.rs: #[allow("]);
}

#[test]
fn lint_bypass_boundary_rust_tokens_are_not_flagged() {
    let diff = "\
diff --git a/lib.rs b/lib.rs
--- a/lib.rs
+++ b/lib.rs
@@ -1 +1,4 @@
+#[allowed(x)]
+#[expected(x)]
+fn allow() {}
+let v = opt.expect(\"ok\");
";
    assert!(lint_bypass_violations(diff).is_empty());
}

#[test]
fn lint_bypass_ignores_other_languages_and_valid_directives() {
    let diff = "\
diff --git a/example.ts b/example.ts
--- a/example.ts
+++ b/example.ts
@@ -0,0 +1 @@
+// # noqa; # ruff: noqa; # type: ignore; # pyright: ignore; #[allow(dead_code)]
diff --git a/example.py b/example.py
--- a/example.py
+++ b/example.py
@@ -0,0 +3 @@
+# #[allow(dead_code)] #![expect(dead_code)] #[cfg_attr(test, allow(dead_code))]
+# noqa_example; # type: ignored; # pyright: ignored; # ruff: noqab
+# eslint-disable-next-line
diff --git a/example.rs b/example.rs
--- a/example.rs
+++ b/example.rs
@@ -1 +1,6 @@
-#[expect(dead_code)]
+// # noqa; # ruff: noqa; # type: ignore; # pyright: ignore; @ts-ignore
+#[derive(Debug)]
+#[cfg(test)]
+#[cfg_attr(test, derive(Debug))] // allow(dead_code)
+#[cfg_attr(test, disallow(dead_code))]
+#[cfg_attr(test, derive(Debug))]
";
    assert!(lint_bypass_violations(diff).is_empty());
}

#[test]
fn lint_bypass_does_not_join_rust_attributes_across_hunks_or_files() {
    let diff = "\
diff --git a/first.rs b/first.rs
--- a/first.rs
+++ b/first.rs
@@ -0,0 +1 @@
+#[cfg_attr(
@@ -5,0 +7,4 @@
+    allow(dead_code)
+)]
+#[cfg_attr(
+    test,
diff --git a/second.rs b/second.rs
--- a/second.rs
+++ b/second.rs
@@ -0,0 +1,2 @@
+    expect(dead_code)
+)]
";
    assert!(lint_bypass_violations(diff).is_empty());
}

#[test]
fn lint_bypass_flags_eslint_config_changes() {
    let diff = "\
diff --git a/eslint.config.mjs b/eslint.config.mjs
--- a/eslint.config.mjs
+++ b/eslint.config.mjs
@@ -0,0 +1 @@
+export default {};
diff --git a/web/.eslintrc.json b/web/.eslintrc.json
--- a/web/.eslintrc.json
+++ /dev/null
@@ -1 +0,0 @@
-{}
";
    let found = lint_bypass_violations(diff);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with("eslint.config.mjs:"), "{found:#?}");
    assert!(found[0].ends_with("lint/CI config changed"), "{found:#?}");
    assert!(found[1].starts_with("web/.eslintrc.json:"), "{found:#?}");
    assert!(found[1].ends_with("lint/CI config changed"), "{found:#?}");
}

#[test]
fn lint_bypass_empty_diff_is_clean() {
    assert!(lint_bypass_violations("").is_empty());
}

#[test]
fn lint_bypass_flags_eslint_config_rename() {
    let diff = "\
diff --git a/.eslintrc.json b/lint.json
similarity index 100%
rename from .eslintrc.json
rename to lint.json
";
    let found = lint_bypass_violations(diff);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0], ".eslintrc.json: lint/CI config changed");
}

#[test]
fn lint_bypass_flags_eslint_config_deletion() {
    let diff = "\
diff --git a/eslint.config.js b/eslint.config.js
deleted file mode 100644
index 1234567..0000000
--- a/eslint.config.js
+++ /dev/null
@@ -1 +0,0 @@
-export default {};
";
    let found = lint_bypass_violations(diff);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0], "eslint.config.js: lint/CI config changed");
}

#[test]
fn lint_bypass_flags_whole_file_configs() {
    for path in [
        "tsconfig.json",
        "web/tsconfig.build.json",
        "tsconfig-base.json",
        "ruff.toml",
        "tools/.ruff.toml",
        "clippy.toml",
        ".clippy.toml",
        "rustfmt.toml",
        ".rustfmt.toml",
        ".github/workflows/ci.yml",
        ".github/workflows/ci.yaml",
    ] {
        let diff = format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
        assert_eq!(
            lint_bypass_violations(&diff),
            [format!("{path}: lint/CI config changed")]
        );
    }
    for path in [
        "tsconfig.json.bak",
        "my-ruff.toml",
        ".github/workflows/README.md",
        ".github/workflows/examples/ci.yml",
        "docs/.github/workflows/ci.yml",
    ] {
        let diff = format!("diff --git a/{path} b/{path}\n");
        assert!(lint_bypass_violations(&diff).is_empty(), "{path}");
    }
}

#[test]
fn lint_bypass_checks_both_rename_paths() {
    let diff = r#"diff --git a/.ruff.toml b/note.txt
similarity index 100%
rename from .ruff.toml
rename to note.txt
diff --git a/notes.txt b/.github/workflows/ci.yml
similarity index 100%
rename from notes.txt
rename to .github/workflows/ci.yml
diff --git "a/.ua/old\tname" b/.agents/memory/published/new
similarity index 100%
rename from ".ua/old\tname"
rename to .agents/memory/published/new
"#;
    assert_eq!(
        lint_bypass_violations(diff),
        [
            ".ruff.toml: lint/CI config changed",
            ".github/workflows/ci.yml: lint/CI config changed",
            ".ua/old\tname: protected path changed",
            ".agents/memory/published/new: protected path changed",
        ]
    );
}

#[test]
fn lint_bypass_checks_mixed_quoted_paths_in_diff_headers() {
    let diff = r#"diff --git "a/.ua/old\tname" b/.agents/memory/published/new file
diff --git a/.ua/old file "b/.agents/memory/published/new\tname"
"#;
    assert_eq!(
        lint_bypass_violations(diff),
        [
            ".ua/old\tname: protected path changed",
            ".agents/memory/published/new file: protected path changed",
            ".ua/old file: protected path changed",
            ".agents/memory/published/new\tname: protected path changed",
        ]
    );
}

#[test]
fn lint_bypass_protected_paths_respect_directory_boundaries() {
    let diff = "\
diff --git a/.ua/graph.json b/.ua/graph.json
deleted file mode 100644
diff --git a/.agents/memory/published/notes.md b/.agents/memory/published/notes.md
new file mode 100644
diff --git a/.ua-old/graph.json b/.ua-old/graph.json
diff --git a/.agents/memory/published-old/notes.md b/.agents/memory/published-old/notes.md
diff --git a/.agents/reviews/review.md b/.agents/reviews/review.md
";
    assert_eq!(
        lint_bypass_violations(diff),
        [
            ".ua/graph.json: protected path changed",
            ".agents/memory/published/notes.md: protected path changed",
        ]
    );
}

fn scoped_findings(path: &str, base: &str, head: &str, hunks: &str) -> Vec<String> {
    let diff = format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{hunks}");
    lint_bypass_violations_with_files(&diff, |side, requested| {
        assert_eq!(requested, path);
        Some(
            match side {
                Side::Base => base,
                Side::Head => head,
            }
            .into(),
        )
    })
}

#[test]
fn mypy_ini_change_is_blocked() {
    for path in ["mypy.ini", "pytest.ini", ".flake8", "nested/mypy.ini"] {
        assert_eq!(
            scoped_replacement(path, "before", "after"),
            [format!("{path}: lint/CI config changed")]
        );
    }
    assert!(scoped_replacement("other.ini", "before", "after").is_empty());
}

#[test]
fn setup_cfg_mypy_section_change_is_blocked() {
    for section in ["mypy", "mypy-app.*", "tool:pytest", "flake8"] {
        let base = format!("[{section}]\ncheck = true\n[metadata]\nname = app\n");
        assert_eq!(
            scoped_replacement("setup.cfg", &base, &base.replace("true", "false")),
            ["setup.cfg: lint/CI config changed"]
        );
    }
}

#[test]
fn setup_cfg_metadata_change_passes() {
    let base = "[mypy]\nstrict = true\n[metadata]\nname = app\n[mypyx]\nvalue = old\n[options]\ninstall_requires =\n    pkg>=1\n[isort]\nprofile = black\n";
    let head = base
        .replace("app", "new")
        .replace("old", "new")
        .replace("pkg>=1", "pkg>=1\n    other[extra]>=2")
        .replace("black", "google");
    assert!(scoped_replacement("setup.cfg", base, &head).is_empty());
}

#[test]
fn ini_python_line_separators_fail_closed() {
    for sep in [
        "\x0b", "\x0c", "\x1c", "\x1d", "\x1e", "\u{0085}", "\u{2028}", "\u{2029}",
    ] {
        let base = "[metadata]\nname = app\n";
        let head = format!("[metadata]\nname = app{sep}[tool:pytest]{sep}addopts = -k x\n");
        assert_eq!(
            scoped_replacement("setup.cfg", base, &head),
            ["setup.cfg: lint/CI config changed (unparseable)"],
            "{sep:?}"
        );
        let base = "[pytest]\naddopts = --strict-markers\n";
        let head = format!("[pytest]\naddopts = --strict-markers\n# note{sep}addopts = -k x\n");
        assert_eq!(
            scoped_replacement("tox.ini", base, &head),
            ["tox.ini: lint/CI config changed (unparseable)"],
            "{sep:?}"
        );
    }
    // boundary: a tab inside a value is not a line separator
    let base = "[metadata]\nname = app\n";
    assert!(scoped_replacement("setup.cfg", base, "[metadata]\nname =\tapp2\n").is_empty());
}

#[test]
fn tox_testenv_change_is_blocked() {
    for section in ["pytest", "flake8", "testenv", "testenv:py312"] {
        let base = format!("[{section}]\ncommands = pytest\n[tox]\nenvlist = py312\n");
        assert_eq!(
            scoped_replacement("tox.ini", &base, &base.replace("pytest\n", "skip\n")),
            ["tox.ini: lint/CI config changed"]
        );
    }
}

#[test]
fn tox_comment_only_change_passes() {
    let base = "[testenv]\ncommands = pytest\n[tox]\nenvlist = py312\n";
    let head = " ; [testenv:ignored]\r\n[testenv] \t\r\n # comment\r\ncommands = pytest \r\n\r\n[tox]\nenvlist = py313\n";
    assert!(scoped_replacement("tox.ini", base, head).is_empty());
}

#[test]
fn ini_review_bypasses_are_blocked() {
    for (path, base, head) in [
        (
            "setup.cfg",
            "[metadata]\nname = app\n",
            "[metadata]\nname = app\n[mypy] [x]\nignore_errors = True\n",
        ),
        (
            "tox.ini",
            "[testenv]\ndescription =\n    [note]\ncommands = pytest\n",
            "[testenv]\ndescription =\n    [note]\ncommands = true\n",
        ),
        (
            "tox.ini",
            "[testenv]\ndescription = run tests\ncommands = pytest\n",
            "[testenv]\ndescription = run tests\n    commands = pytest\n",
        ),
        (
            "setup.cfg",
            "",
            "\u{feff}[tool:pytest]\naddopts = -k nonexistent\n",
        ),
        (
            "setup.cfg",
            "[metadata]\nname = app\n",
            "[metadata]\nname = app\r[mypy]\rignore_errors = True\n",
        ),
        (
            "setup.cfg",
            "[mypy]\nstrict = True\n",
            "[DEFAULT]\nignore_errors = True\n[mypy]\nstrict = True\n",
        ),
    ] {
        assert_eq!(
            scoped_replacement(path, base, head),
            [format!("{path}: lint/CI config changed")],
            "{head:?}",
        );
    }
}

#[test]
fn ini_protected_blocks_keep_identity_order_and_indentation() {
    let base = "[mypy]\nstrict = True\n[mypy]\nfiles = src\n[metadata]\nname = app\n";
    assert!(scoped_replacement("setup.cfg", base, &base.replace("app", "new")).is_empty());
    for head in [
        base.replace("files = src", "files = other"),
        base.replacen("[mypy]", "[MYPY]", 1),
        base.replacen("[mypy]\n", "", 1),
        base.replace("[metadata]\n", ""),
        format!("{base}[mypy]\n"),
    ] {
        assert_eq!(
            scoped_replacement("setup.cfg", base, &head),
            ["setup.cfg: lint/CI config changed"],
            "{head:?}",
        );
    }
}

#[test]
fn ini_ambiguous_free_blocks_and_preamble_are_protected() {
    for base in [
        "key = old\n[metadata]\nname = app\n",
        "[metadata]\nvalue = old\n    [note]\n",
        "[metadata]\nvalue = old\n    [ -f foo ] && pytest\n",
        "[metadata]\nvalue = old\n[bad] trailing\n",
        "[default]\nvalue = old\n",
    ] {
        for path in ["setup.cfg", "tox.ini"] {
            assert_eq!(
                scoped_replacement(path, base, &base.replace("old", "new")),
                [format!("{path}: lint/CI config changed")],
            );
        }
    }
}

#[test]
fn ini_normalizes_bom_and_universal_newlines() {
    let base = "[mypy]\nstrict = True\n";
    for head in [
        format!("\u{feff}{base}"),
        base.replace('\n', "\r\n"),
        base.replace('\n', "\r"),
    ] {
        assert!(scoped_replacement("setup.cfg", base, &head).is_empty());
    }
    let diff = "diff --git a/setup.cfg b/setup.cfg\nold mode 100644\nnew mode 100755\n";
    assert_eq!(
        lint_bypass_violations_with_files(diff, |_, _| Some("\u{fffd}".into())),
        ["setup.cfg: lint/CI config changed (unparseable)"],
    );
}

#[test]
fn ini_protected_section_addition_removal_and_unparseable_text_are_blocked() {
    for path in ["setup.cfg", "tox.ini"] {
        let section = if path == "setup.cfg" {
            "mypy"
        } else {
            "testenv"
        };
        let protected = format!("[{section}]\n");
        for (base, head) in [
            ("", protected.as_str()),
            (protected.as_str(), ""),
            ("[broken", "[metadata]\nname = app"),
            ("[metadata]\nname = app", "\u{fffd}"),
            (
                "[metadata]\nname = app",
                "# \u{fffd}\n[metadata]\nname = app",
            ),
        ] {
            assert!(!scoped_replacement(path, base, head).is_empty(), "{path}");
        }
    }
}

#[test]
fn lint_bypass_detects_protected_toml_changes_on_both_sides() {
    for (path, section) in [
        ("crates/child/Cargo.toml", "lints.clippy"),
        ("Cargo.toml", "workspace.lints.rust"),
        ("pyproject.toml", "tool.ruff.lint"),
        ("pyproject.toml", "tool.mypy"),
        ("pyproject.toml", "tool.pyright"),
        ("pyproject.toml", "tool.pytest.ini_options"),
    ] {
        let base = format!(
            "[{section}] # verification settings\nsetting = true\n[project]\nversion = '1'\n"
        );
        let head = base.replace("setting = true\n", "");
        assert_eq!(
            scoped_findings(path, &base, &head, "@@ -2 +1,0 @@\n-setting = true\n"),
            [format!("{path}: lint/CI config changed")],
        );
        assert_eq!(
            scoped_findings(path, &head, &base, "@@ -1,0 +2 @@\n+setting = true\n"),
            [format!("{path}: lint/CI config changed")],
        );
        assert!(
            scoped_findings(
                path,
                &base,
                &base.replace("'1'", "'2'"),
                "@@ -4 +4 @@\n-version = '1'\n+version = '2'\n",
            )
            .is_empty(),
            "{path} [{section}]",
        );
    }
    let base = "[lints.clippy]\nrestriction = 'warn'\n\n[dependencies]\nserde = '1'\n";
    let head = base.replace("serde = '1'", "serde = '2'");
    assert!(
        scoped_findings(
            "Cargo.toml",
            base,
            &head,
            "@@ -1,5 +1,5 @@\n [lints.clippy]\n restriction = 'warn'\n \n [dependencies]\n-serde = '1'\n+serde = '2'\n",
        )
        .is_empty()
    );
}

#[test]
fn lint_bypass_detects_keys_moved_across_toml_headers() {
    for (path, protected, other, key) in [
        (
            "Cargo.toml",
            "[lints.clippy]",
            "[package.metadata.x]",
            "all = 'deny'",
        ),
        (
            "pyproject.toml",
            "[tool.ruff.lint]",
            "[tool.x]",
            "ignore = ['E501']",
        ),
    ] {
        let before = format!("{protected}\n{key}\n");
        let after = format!("{protected}\n{other}\n{key}\n");
        let expected = [format!("{path}: lint/CI config changed")];
        assert_eq!(
            scoped_findings(path, &before, &after, &format!("@@ -1,0 +2 @@\n+{other}\n")),
            expected,
        );
        assert_eq!(
            scoped_findings(path, &after, &before, &format!("@@ -2 +1,0 @@\n-{other}\n")),
            expected,
        );
    }
}

fn scoped_replacement(path: &str, base: &str, head: &str) -> Vec<String> {
    let hunks = format!(
        "@@ -1,{} +1,{} @@\n",
        base.lines().count(),
        head.lines().count()
    ) + &base
        .lines()
        .map(|line| format!("-{line}\n"))
        .collect::<String>()
        + &head
            .lines()
            .map(|line| format!("+{line}\n"))
            .collect::<String>();
    scoped_findings(path, base, head, &hunks)
}

#[test]
fn lint_bypass_normalizes_toml_table_and_key_paths() {
    for (path, header, key) in [
        ("Cargo.toml", r#"["lints".clippy] # comment"#, "all"),
        ("Cargo.toml", "  [lints.clippy]", "all"),
        ("Cargo.toml", "[workspace . lints]", "clippy.all"),
        ("Cargo.toml", "[workspace]", "lints . 'clippy'.all"),
        ("Cargo.toml", "", "lints.clippy.all"),
        ("pyproject.toml", r#"[tool."ruff".lint]"#, "ignore"),
        ("pyproject.toml", "[tool . mypy]", "disable_error_code"),
        ("pyproject.toml", "[tool]", "ruff.lint.ignore"),
        ("pyproject.toml", "", r#"tool."ruff".lint.ignore"#),
        ("pyproject.toml", "[[tool.mypy.overrides]]", "ignore_errors"),
    ] {
        let before = format!("{header}\n{key} = false\n");
        let after = before.replace("false", "true");
        assert_eq!(
            scoped_findings(
                path,
                &before,
                &after,
                &format!("@@ -2 +2 @@\n-{key} = false\n+{key} = true\n")
            ),
            [format!("{path}: lint/CI config changed")],
            "{header} {key}",
        );
    }
}

#[test]
fn lint_bypass_detects_protected_toml_in_inline_tables() {
    for (path, base) in [
        ("Cargo.toml", "lints = { clippy = { all = 'deny' } }\n"),
        (
            "Cargo.toml",
            "workspace = { members = ['a'], lints = { clippy = { all = 'deny' } } }\n",
        ),
        (
            "pyproject.toml",
            "tool = { ruff = { lint = { ignore = ['deny'] } } }\n",
        ),
        ("pyproject.toml", "tool = { ruff.lint.ignore = ['deny'] }\n"),
        ("pyproject.toml", "tool = { mypy = { setting = 'deny' } }\n"),
        (
            "pyproject.toml",
            "tool = { pyright = { setting = 'deny' } }\n",
        ),
        (
            "pyproject.toml",
            "tool = { pytest = { setting = 'deny' } }\n",
        ),
    ] {
        assert_eq!(
            scoped_replacement(path, base, &base.replace("deny", "allow")),
            [format!("{path}: lint/CI config changed")],
            "{base}",
        );
    }
}

#[test]
fn lint_bypass_preserves_toml_override_order_and_identity() {
    let path = "pyproject.toml";
    let vendor = "[[tool.mypy.overrides]]\nmodule = 'vendor.*'\n";
    let app = "[[tool.mypy.overrides]]\nmodule = 'app.*'\n";
    let ignore = "ignore_errors = true\n";
    let check = "ignore_errors = false\n";
    let expected = ["pyproject.toml: lint/CI config changed"];
    assert_eq!(
        scoped_replacement(
            path,
            &format!("{vendor}{ignore}{app}"),
            &format!("{vendor}{app}{ignore}"),
        ),
        expected,
    );
    let base = format!("{vendor}{ignore}{app}{check}");
    for head in [
        format!("{vendor}{check}{app}{ignore}"),
        format!("{app}{check}{vendor}{ignore}"),
    ] {
        assert_eq!(scoped_replacement(path, &base, &head), expected, "{head}");
    }
}

#[test]
fn lint_bypass_compares_protected_toml_with_crlf() {
    let base = "[lints.clippy]\r\nall = 'deny'\r\n";
    assert_eq!(
        scoped_replacement("Cargo.toml", base, &base.replace("deny", "warn")),
        ["Cargo.toml: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_detects_empty_protected_toml_tables_in_added_or_deleted_files() {
    for (path, header) in [
        ("Cargo.toml", "[lints]"),
        ("Cargo.toml", "[workspace.lints]"),
        ("pyproject.toml", "[[tool.mypy.overrides]]"),
    ] {
        let blob = format!("{header}\n");
        for (old, new, present, hunk) in [
            (
                "/dev/null".into(),
                format!("b/{path}"),
                Side::Head,
                format!("@@ -0,0 +1 @@\n+{header}\n"),
            ),
            (
                format!("a/{path}"),
                "/dev/null".into(),
                Side::Base,
                format!("@@ -1 +0,0 @@\n-{header}\n"),
            ),
        ] {
            let diff = format!("diff --git a/{path} b/{path}\n--- {old}\n+++ {new}\n{hunk}");
            assert_eq!(
                lint_bypass_violations_with_files(&diff, |side, _| (side == present)
                    .then(|| blob.clone())),
                [format!("{path}: lint/CI config changed")],
            );
        }
    }
}

#[test]
fn lint_bypass_compares_toml_arrays_as_part_of_the_protected_value() {
    let path = "pyproject.toml";
    let base = "[tool.ruff.lint]\nignore = [\n[\"a\"],\n]\n";
    let head = base.replace("[\"a\"],", "[\"b\"],");
    assert_eq!(
        scoped_findings(path, base, &head, "@@ -3 +3 @@\n-[\"a\"],\n+[\"b\"],\n"),
        ["pyproject.toml: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_keeps_header_like_lines_inside_toml_multiline_strings() {
    let path = "Cargo.toml";
    let base = "[lints.clippy]\nsetting = '''\n[package.metadata.x]\nall = 'deny'\n'''\n";
    let head = base.replace("'deny'", "'warn'");
    assert_eq!(
        scoped_findings(
            path,
            base,
            &head,
            "@@ -4 +4 @@\n-all = 'deny'\n+all = 'warn'\n"
        ),
        ["Cargo.toml: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_fail_closes_on_unparseable_toml_near_protected_tables() {
    for leading in ["[lints.clippy]\n", "[lints.clippy]\n[package]\n"] {
        let base = format!("{leading}[bogus] unexpected\n[dependencies]\nserde = '1'\n");
        let head = base.replace("'1'", "'2'");
        let line = base.lines().count();
        assert_eq!(
            scoped_findings(
                "Cargo.toml",
                &base,
                &head,
                &format!("@@ -{line} +{line} @@\n-serde = '1'\n+serde = '2'\n")
            ),
            ["Cargo.toml: lint/CI config changed (unparseable)"],
        );
    }
}

#[test]
fn lint_bypass_fail_closes_on_either_changed_toml_side() {
    let path = "Cargo.toml";
    let valid = "[package]\nversion = '1'\n";
    let malformed = "[package]\nversion = '1'\nversion = '2'\n";
    for (base, head) in [(valid, malformed), (malformed, valid)] {
        assert_eq!(
            scoped_replacement(path, base, head),
            ["Cargo.toml: lint/CI config changed (unparseable)"],
        );
    }
    assert!(scoped_replacement(path, malformed, malformed).is_empty());
}

#[test]
fn lint_bypass_allows_toml_changes_outside_protected_paths() {
    for (path, base, head) in [
        (
            "Cargo.toml",
            "[package]\nversion = '1.0.0'\n[lints.clippy]\nall = 'deny'\n",
            "[package]\nversion = '2.0.0'\n[lints.clippy]\nall = 'deny'\n",
        ),
        (
            "Cargo.toml",
            "[lints.clippy]\nall = 'deny'\n[package.metadata.x]\nsetting = 1\n",
            "[lints.clippy]\nall = 'deny'\n[package.metadata.x]\nsetting = 2\n",
        ),
        (
            "Cargo.toml",
            "[lints.clippy]\nall = 'deny'\n[[bin]]\nname = 'a'\n",
            "[lints.clippy]\nall = 'deny'\n[[bin]]\nname = 'b'\n",
        ),
        (
            "Cargo.toml",
            "[lintsx]\nsetting = 1\n",
            "[lintsx]\nsetting = 2\n",
        ),
        (
            "pyproject.toml",
            "[project]\nversion = '1'\ndependencies = ['a']\n[tool.ruff]\nline-length = 80\n",
            "[project]\nversion = '2'\ndependencies = ['b']\n[tool.ruff]\nline-length = 80\n",
        ),
        (
            "pyproject.toml",
            "[tool.ruffx]\nsetting = 1\n",
            "[tool.ruffx]\nsetting = 2\n",
        ),
    ] {
        assert!(scoped_replacement(path, base, head).is_empty(), "{base}");
    }
}

#[test]
fn lint_bypass_allows_equivalent_toml_formatting() {
    let base = "[lints.clippy]\nall = 'deny'\n[dependencies]\nserde = '1'\n";
    for head in [
        base.replace("[dependencies]", "# Dependencies\n[dependencies]"),
        base.replace("[dependencies]", "\n[dependencies]"),
        base.replace("all = 'deny'", "all  =  \"deny\" # same value"),
        base.replace("[lints.clippy]", " [\"lints\" . clippy] # same table"),
        base.replace(
            "[lints.clippy]\nall = 'deny'",
            "lints = { clippy = { all = 'deny' } }",
        ),
    ] {
        assert!(
            scoped_replacement("Cargo.toml", base, &head).is_empty(),
            "{head}"
        );
    }
}

#[test]
fn package_json_preexisting_duplicate_scripts_unchanged_passes() {
    let base =
        r#"{"name":"old","scripts":{"lint":"first","build":"old"},"scripts":{"test":"second"}}"#;
    let head = base.replace("old", "new");
    assert!(scoped_replacement("package.json", base, &head).is_empty());
    assert!(scoped_replacement("package.json", base, base).is_empty());
}

#[test]
fn package_json_duplicate_scripts_changed_is_blocked() {
    let base = r#"{"scripts":{"lint":"first"},"scripts":{"test":"second"}}"#;
    for head in [
        r#"{"scripts":{"lint":"changed"},"scripts":{"test":"second"}}"#,
        r#"{"scripts":{"test":"second"},"scripts":{"lint":"first"}}"#,
        r#"{"scripts":{"test":"second"}}"#,
        r#"{"scripts":{"lint":"first"},"scripts":{"test":"second"},"scripts":{}}"#,
    ] {
        assert_eq!(
            scoped_replacement("package.json", base, head),
            ["package.json: lint/CI config changed"]
        );
    }
    assert_eq!(
        scoped_replacement(
            "package.json",
            r#"{"scripts":{"lint":"eslint ."}}"#,
            r#"{"scripts":{"lint":"eslint ."},"scripts":{"build":"tsc"}}"#,
        ),
        ["package.json: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_detects_duplicate_package_scripts_members() {
    let base = "{\n \"scripts\": {\"lint\": \"run-lint\"},\n \"name\": \"tool\",\n \"version\": \"1\"\n}\n";
    for scripts in ["{}", r#"{"build": "tsc"}"#, r#"{"lint": "run-lint"}"#] {
        let head = base.replace(
            " \"version\"",
            &format!(" \"scripts\": {scripts},\n \"version\""),
        );
        assert_eq!(
            scoped_findings(
                "package.json",
                base,
                &head,
                &format!("@@ -3,0 +4 @@\n+ \"scripts\": {scripts},\n")
            ),
            ["package.json: lint/CI config changed"],
        );
    }
}

#[test]
fn lint_bypass_compares_effective_package_scripts_with_a_bom() {
    let path = "package.json";
    let base =
        "\u{feff}{\"scripts\":{\"lint\":\"run\",\"test\":\"run\"},\"dependencies\":{\"a\":\"1\"}}";
    for head in [
        base.replace("\"a\":\"1\"", "\"a\":\"2\""),
        base.replace("\"run\"", "\"\\u0072un\""),
    ] {
        assert!(scoped_replacement(path, base, &head).is_empty(), "{head}");
    }
    assert_eq!(
        scoped_replacement(path, base, &base.replace("\"run\"", "\"skip\"")),
        ["package.json: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_rejects_duplicate_protected_scripts_in_head() {
    let path = "package.json";
    let expected = ["package.json: lint/CI config changed"];
    for key in ["lint", "typecheck", "test", "verify", "check"] {
        let base = format!(r#"{{"scripts":{{"{key}":"run"}}}}"#);
        let duplicate = format!(r#"{{"scripts":{{"{key}":"ignored","{key}":"run"}}}}"#);
        assert_eq!(
            scoped_replacement(path, &base, &duplicate),
            expected,
            "{key}"
        );
        assert!(
            scoped_replacement(path, &duplicate, &base).is_empty(),
            "{key}"
        );
    }
    let base = r#"{"scripts":{"lint":"run"}}"#;
    for duplicate in [
        r#"{"scripts":{"lint":"ignored","\u006cint":"run"}}"#,
        r#"{"scripts":null,"\u0073cripts":{"lint":"run"}}"#,
    ] {
        assert_eq!(scoped_replacement(path, base, duplicate), expected);
        if duplicate.contains("scripts\":null") {
            assert_eq!(scoped_replacement(path, duplicate, base), expected);
        } else {
            assert!(scoped_replacement(path, duplicate, base).is_empty());
        }
        let mode_change =
            "diff --git a/package.json b/package.json\nold mode 100644\nnew mode 100755\n";
        assert_eq!(
            lint_bypass_violations_with_files(mode_change, |_, _| Some(duplicate.into()))
                .is_empty(),
            duplicate.contains("scripts\":null"),
        );
    }
    assert_eq!(
        scoped_replacement(path, base, r#"{"scripts":{"lint":"run"},"scripts":null}"#),
        expected,
    );
}

#[test]
fn lint_bypass_allows_non_verification_scripts() {
    let path = "package.json";
    let base = r#"{"name":"app"}"#;
    for head in [
        r#"{"name":"app","scripts":{}}"#,
        r#"{"name":"app","scripts":{"build":"tsc","build":"node build.js"}}"#,
        r#"{"name":"app","scripts":{"li\"nt":"tsc"}}"#,
        r#"{"name":"app","scr\"ipts":{"lint":"run"}}"#,
        r#"{"name":"app","config":{"scripts":{"lint":"run","lint":"other"}}}"#,
    ] {
        assert!(scoped_replacement(path, base, head).is_empty(), "{head}");
        assert!(scoped_replacement(path, head, base).is_empty(), "{head}");
    }
}

#[test]
fn lint_bypass_compares_added_or_deleted_package_json_to_an_empty_object() {
    let path = "package.json";
    for (old, new, present) in [
        ("/dev/null", "b/package.json", Side::Head),
        ("a/package.json", "/dev/null", Side::Base),
    ] {
        let diff = format!("diff --git a/{path} b/{path}\n--- {old}\n+++ {new}\n");
        let findings = |blob: &str| {
            lint_bypass_violations_with_files(&diff, |side, _| {
                (side == present).then(|| blob.into())
            })
        };
        assert!(findings(r#"{"name":"app"}"#).is_empty());
        assert!(findings(r#"{"scripts":{"build":"tsc"}}"#).is_empty());
        assert_eq!(
            findings(r#"{"scripts":{"lint":"run"}}"#),
            ["package.json: lint/CI config changed"],
        );
    }
}

#[test]
fn lint_bypass_fail_closes_on_either_changed_json_side() {
    let path = "package.json";
    let valid = r#"{"scripts":{"lint":"run"}}"#;
    let no_scripts = r#"{"name":"app"}"#;
    let deeply_nested = format!("{}0{}", "[".repeat(129), "]".repeat(129));
    for unsupported_value in ["1e400", deeply_nested.as_str()] {
        for (base, malformed) in [
            (
                valid,
                format!(
                    r#"{{"scripts":{{"lint":"run"}},"other":{unsupported_value},"scripts":{{"lint":"skip"}}}}"#
                ),
            ),
            (
                valid,
                format!(
                    r#"{{"scripts":{{"lint":"run","other":{unsupported_value},"lint":"skip"}}}}"#
                ),
            ),
            (
                no_scripts,
                format!(
                    r#"{{"name":"app","other":{unsupported_value},"scripts":{{"lint":"skip"}}}}"#
                ),
            ),
        ] {
            for (base, head) in [(base, malformed.as_str()), (malformed.as_str(), base)] {
                assert_eq!(
                    scoped_replacement(path, base, head),
                    ["package.json: lint/CI config changed (unparseable)"],
                    "{base} -> {head}",
                );
            }
        }
    }
    for malformed in [r#"{"name":"app"} trailing"#, r#"{"name":"app",}"#, ""] {
        assert_eq!(
            scoped_replacement(path, no_scripts, malformed),
            ["package.json: lint/CI config changed (unparseable)"],
            "{malformed:?}",
        );
        assert!(scoped_replacement(path, malformed, malformed).is_empty());
    }
}

#[test]
fn lint_bypass_compares_protected_package_scripts_with_crlf() {
    let base = "{\r\n  \"scripts\": {\"lint\": \"run\"}\r\n}\r\n";
    assert_eq!(
        scoped_replacement("package.json", base, &base.replace("run", "skip")),
        ["package.json: lint/CI config changed"],
    );
}

#[test]
fn lint_bypass_scopes_package_scripts_to_the_verification_keys() {
    let path = "package.json";
    for key in [
        "lint",
        "typecheck",
        "test",
        "verify",
        "check",
        "lint:fix",
        "build",
    ] {
        let base = format!(
            "{{\n  \"scripts\": {{\n    \"{key}\": \"run }} with \\\"quotes\\\"\",\n    \"start\": \"start\"\n  }},\n  \"dependencies\": {{ \"lint\": \"1\" }}\n}}"
        );
        let head = base.replace("run }", "skip }");
        let diff = format!(
            "@@ -3 +3 @@\n-{}\n+{}\n",
            base.lines().nth(2).unwrap(),
            head.lines().nth(2).unwrap(),
        );
        let found = scoped_findings(path, &base, &head, &diff);
        if matches!(key, "lint:fix" | "build") {
            assert!(found.is_empty(), "{key}: {found:?}");
        } else {
            assert_eq!(found, ["package.json: lint/CI config changed"], "{key}");
        }
        let head = base.replace("\"1\"", "\"2\"");
        assert!(
            scoped_findings(
                path,
                &base,
                &head,
                "@@ -6 +6 @@\n-  \"dependencies\": { \"lint\": \"1\" }\n+  \"dependencies\": { \"lint\": \"2\" }\n",
            )
            .is_empty()
        );
    }
}

#[test]
fn lint_bypass_flags_removal_of_a_multiline_package_script() {
    let base = "{\n \"scripts\": { \"lint\":\n \"run-lint\",\n \"start\": \"run-start\" }\n}\n";
    let head = "{\n \"scripts\": {\n \"start\": \"run-start\" }\n}\n";
    let hunks = "@@ -2,2 +2 @@\n- \"scripts\": { \"lint\":\n- \"run-lint\",\n+ \"scripts\": {\n";
    assert_eq!(
        scoped_findings("package.json", base, head, hunks),
        ["package.json: lint/CI config changed"],
    );
    let head = base.replace("\"scripts\"", "\"old-scripts\"");
    assert_eq!(
        scoped_findings(
            "package.json",
            base,
            &head,
            "@@ -2 +2 @@\n- \"scripts\": { \"lint\":\n+ \"old-scripts\": { \"lint\":\n",
        ),
        ["package.json: lint/CI config changed"],
    );
}

#[test]
fn commit_prefix_checks_every_subject_and_exempts_only_agent_changes() {
    let subjects = [
        ("1".into(), "abc: first change".into(), false),
        ("2".into(), "abcd: other task".into(), false),
        ("3".into(), "review evidence".into(), true),
        ("4".into(), "fix for abc:".into(), false),
        ("5".into(), "abc:".into(), false),
    ];
    assert_eq!(
        commit_prefix_violations("abc", &subjects),
        [
            "commit 2: subject must start with 'abc:'",
            "commit 4: subject must start with 'abc:'",
        ]
    );
}

#[test]
fn lint_bypass_flags_non_ascii_paths() {
    let unquoted = "\
diff --git a/src/é.ts b/src/é.ts
--- a/src/é.ts
+++ b/src/é.ts
@@ -0,0 +1 @@
+// eslint-disable-next-line
";
    let found = lint_bypass_violations(unquoted);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0], "src/é.ts: // eslint-disable-next-line");

    let quoted = r#"diff --git "a/src/\303\251.ts" "b/src/\303\251.ts"
--- "a/src/\303\251.ts"
+++ "b/src/\303\251.ts"
@@ -0,0 +1 @@
+// eslint-disable-next-line
"#;
    let found = lint_bypass_violations(quoted);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0], "src/é.ts: // eslint-disable-next-line");
}

#[test]
fn lint_bypass_hunk_content_header_lookalike_does_not_hide_bypass() {
    let diff = "\
diff --git a/src/a.ts b/src/a.ts
--- a/src/a.ts
+++ b/src/a.ts
@@ -1,0 +2,2 @@
+++ b/not-js.txt
+// eslint-disable-next-line
";
    let found = lint_bypass_violations(diff);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0], "src/a.ts: // eslint-disable-next-line");
}

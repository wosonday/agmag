use agmag::store::TaskRun;
use agmag::workflow::gate::lint_bypass_violations;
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
        "eslint-disable",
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
    assert!(found[0].ends_with("ESLint config changed"), "{found:#?}");
    assert!(found[1].starts_with("web/.eslintrc.json:"), "{found:#?}");
    assert!(found[1].ends_with("ESLint config changed"), "{found:#?}");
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
    assert_eq!(found[0], ".eslintrc.json: ESLint config changed");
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
    assert_eq!(found[0], "eslint.config.js: ESLint config changed");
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

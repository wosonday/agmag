use std::fs;
use std::process::Command;

use agmag::git::{Git, GitCli};

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn git_cli_detects_handoff_commit() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    git(d, &["init", "-q"]);
    git(d, &["config", "user.email", "t@example.invalid"]);
    git(d, &["config", "user.name", "t"]);
    fs::write(d.join("a.txt"), "1")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "init"]);
    let cwd = d.to_string_lossy();
    let g = GitCli;
    let base = g.head(&cwd)?;
    assert!(g.is_clean(&cwd)?);
    assert_eq!(g.touched_since(&cwd, &base, ".agents/log/x.md")?, None);
    fs::write(d.join("a.txt"), "2")?;
    assert!(!g.is_clean(&cwd)?);
    fs::create_dir_all(d.join(".agents/log"))?;
    fs::write(d.join(".agents/log/x.md"), "## bàn giao")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "x: handoff"]);
    assert!(g.is_clean(&cwd)?);
    assert_eq!(
        g.touched_since(&cwd, &base, ".agents/log/x.md")?,
        Some(g.head(&cwd)?)
    );
    Ok(())
}

#[test]
fn untracked_source_files_make_tree_dirty_but_task_files_do_not() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    git(d, &["init", "-q"]);
    git(d, &["config", "user.email", "t@example.invalid"]);
    git(d, &["config", "user.name", "t"]);
    fs::write(d.join("a.txt"), "1")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "init"]);
    let cwd = d.to_string_lossy();
    // Tệp tác vụ do điều phối chép vào (không commit) không tính là bẩn.
    fs::create_dir_all(d.join(".agents/tasks"))?;
    fs::write(d.join(".agents/tasks/a.md"), "việc")?;
    assert!(GitCli.is_clean(&cwd)?);
    // Mã nguồn mới chưa commit → bẩn (xoay vòng không được kill).
    fs::write(d.join("new.rs"), "fn main(){}")?;
    assert!(!GitCli.is_clean(&cwd)?);
    Ok(())
}

fn repo() -> anyhow::Result<tempfile::TempDir> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    git(d, &["init", "-q"]);
    git(d, &["config", "user.email", "t@example.invalid"]);
    git(d, &["config", "user.name", "t"]);
    fs::write(d.join("a.txt"), "1")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "init"]);
    Ok(tmp)
}

#[test]
fn audit_configs_use_committed_snapshot_and_require_real_ancestry() -> anyhow::Result<()> {
    use agmag::workflow::receipt::{config_hash, config_hash_at};

    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    fs::create_dir_all(d.join("nested"))?;
    fs::write(d.join("nested/ruff.toml"), "line-length = 88\n")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "config"]);
    let base = GitCli.head(&cwd)?;
    let hash = config_hash_at(&GitCli, &cwd, &base)?;
    assert_eq!(
        hash,
        config_hash([("nested/ruff.toml", "line-length = 88\n")])
    );
    // Uncommitted content and new files are not part of a receipt.
    fs::write(d.join("nested/ruff.toml"), "line-length = 99\n")?;
    fs::write(d.join("package.json"), "{}")?;
    assert_eq!(config_hash_at(&GitCli, &cwd, &base)?, hash);
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "changed config"]);
    let head = GitCli.head(&cwd)?;
    assert_ne!(config_hash_at(&GitCli, &cwd, &head)?, hash);
    assert!(GitCli.is_ancestor(&cwd, &base, &head)?);
    assert!(GitCli.is_ancestor(&cwd, &head, &head)?);
    assert!(!GitCli.is_ancestor(&cwd, &head, &base)?);
    assert!(GitCli.is_ancestor(&cwd, "missing", &head).is_err());
    assert!(GitCli.files_at_rev(&cwd, "missing").is_err());
    assert!(config_hash_at(&GitCli, &cwd, "missing").is_err());
    Ok(())
}

#[test]
fn file_at_head_reads_committed_files_only() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    fs::create_dir_all(d.join(".agents/reviews"))?;
    fs::write(d.join(".agents/reviews/x-1.md"), "verdict: ĐẠT\n")?;
    // Chưa commit: không tính là bằng chứng.
    assert_eq!(GitCli.file_at_head(&cwd, ".agents/reviews/x-1.md")?, None);
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "review"]);
    assert_eq!(
        GitCli.file_at_head(&cwd, ".agents/reviews/x-1.md")?,
        Some("verdict: ĐẠT\n".to_string())
    );
    assert_eq!(GitCli.file_at_head(&cwd, ".agents/reviews/none.md")?, None);
    Ok(())
}

#[test]
fn file_at_rev_preserves_text_and_distinguishes_missing_paths_from_bad_revisions()
-> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let base = GitCli.head(&cwd)?;
    fs::write(d.join(" a[1].txt"), "\n  first\n\n")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "add file"]);
    assert_eq!(GitCli.file_at_rev(&cwd, &base, " a[1].txt")?, None);
    assert_eq!(
        GitCli.file_at_rev(&cwd, "HEAD", " a[1].txt")?,
        Some("\n  first\n\n".into()),
    );
    assert!(
        GitCli
            .file_at_rev(&cwd, "missing-rev", " a[1].txt")
            .is_err()
    );
    Ok(())
}

#[test]
fn file_at_rev_skips_directories() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    fs::create_dir(d.join("Cargo.toml"))?;
    fs::write(d.join("Cargo.toml/entry"), "nested")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "add directory"]);
    for path in ["Cargo.toml", "Cargo.toml/"] {
        assert_eq!(
            GitCli.file_at_rev(&d.to_string_lossy(), "HEAD", path)?,
            None
        );
    }
    Ok(())
}

#[test]
fn committed_blob_lookup_and_config_hash_skip_gitlinks() -> anyhow::Result<()> {
    use agmag::workflow::receipt::config_hash_at;

    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let sha = GitCli.head(&cwd)?;
    git(
        d,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},package.json"),
        ],
    );
    git(
        d,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},missing-link", "1".repeat(sha.len())),
        ],
    );
    git(d, &["commit", "-qm", "add gitlink"]);
    for path in ["package.json", "missing-link"] {
        assert_eq!(GitCli.file_at_rev(&cwd, "HEAD", path)?, None);
    }
    assert_eq!(GitCli.files_at_rev(&cwd, "HEAD")?, ["a.txt"]);
    assert_eq!(
        config_hash_at(&GitCli, &cwd, "HEAD")?,
        config_hash_at(&GitCli, &cwd, &sha)?
    );
    Ok(())
}

#[test]
fn subjects_since_exempts_only_commits_that_touch_agent_paths() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let base = GitCli.head(&cwd)?;
    fs::create_dir_all(d.join(".agents/reviews"))?;
    fs::write(d.join(".agents/reviews/é.md"), "review")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "review"]);
    let review = GitCli.head(&cwd)?;
    fs::rename(d.join("a.txt"), d.join(".agents/a.txt"))?;
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "move code"]);
    let code = GitCli.head(&cwd)?;
    fs::create_dir(d.join(" .agents"))?;
    fs::write(d.join(" .agents/note"), "outside .agents")?;
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "outside agents"]);
    let outside = GitCli.head(&cwd)?;
    git(
        d,
        &[
            "commit",
            "--allow-empty",
            "--allow-empty-message",
            "-qm",
            "",
        ],
    );
    let empty = GitCli.head(&cwd)?;
    assert_eq!(
        GitCli.subjects_since(&cwd, &base)?,
        [
            (empty, String::new(), false),
            (outside, "outside agents".into(), false),
            (code, "move code".into(), false),
            (review, "review".into(), true),
        ],
    );
    assert!(GitCli.subjects_since(&cwd, "missing-rev").is_err());
    Ok(())
}

fn git_out(dir: &std::path::Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    assert!(out.status.success(), "git {args:?}");
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[test]
fn rev_parse_and_current_branch() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let g = GitCli;
    assert_eq!(g.rev_parse(&cwd, "HEAD")?, g.head(&cwd)?);
    assert_eq!(
        g.current_branch(&cwd)?,
        git_out(d, &["rev-parse", "--abbrev-ref", "HEAD"])?
    );
    assert!(g.rev_parse(&cwd, "nope").is_err());
    Ok(())
}

#[test]
fn worktree_add_creates_branch_then_reuses_existing_branch() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let sha = GitCli.rev_parse(&cwd, "HEAD")?;
    let wt1 = tmp.path().join("wt1");
    GitCli.worktree_add(&cwd, &wt1.to_string_lossy(), "feat/x", &sha)?;
    assert_eq!(GitCli.current_branch(&wt1.to_string_lossy())?, "feat/x");
    git(d, &["worktree", "remove", &wt1.to_string_lossy()]);
    let wt2 = tmp.path().join("wt2");
    GitCli.worktree_add(&cwd, &wt2.to_string_lossy(), "feat/x", &sha)?;
    assert_eq!(GitCli.current_branch(&wt2.to_string_lossy())?, "feat/x");
    Ok(())
}

#[test]
fn diff_since_shows_added_lines() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let base = GitCli.head(&cwd)?;
    fs::write(d.join("a.ts"), "// eslint-disable-line\n")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "add a.ts"]);
    let diff = GitCli.diff_since(&cwd, &base)?;
    assert!(diff.contains("+++ b/a.ts"), "{diff}");
    assert!(diff.contains("+// eslint-disable-line"), "{diff}");
    Ok(())
}

#[test]
fn diff_since_unquotes_non_ascii_and_splits_renames() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    fs::create_dir_all(d.join("src"))?;
    fs::write(d.join("src/.eslintrc.json"), "{}\n")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "add config"]);
    let base = GitCli.head(&cwd)?;
    fs::write(d.join("é.ts"), "// eslint-disable-line\n")?;
    fs::rename(d.join("src/.eslintrc.json"), d.join("src/lint.json"))?;
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "rename config"]);
    let diff = GitCli.diff_since(&cwd, &base)?;
    assert!(diff.contains("+++ b/é.ts"), "{diff}");
    assert!(!diff.contains("\\303"), "{diff}");
    assert!(diff.contains("--- a/src/.eslintrc.json"), "{diff}");
    assert!(diff.contains("+++ b/src/lint.json"), "{diff}");
    assert!(!diff.contains("rename from"), "{diff}");
    Ok(())
}

#[test]
fn diff_since_keeps_gitlinks_visible_despite_submodule_config() -> anyhow::Result<()> {
    use agmag::workflow::gate::out_of_scope_paths;

    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let first = GitCli.head(&cwd)?;
    git(d, &["commit", "--allow-empty", "-qm", "second target"]);
    let second = GitCli.head(&cwd)?;
    git(
        d,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{first},vendor/sub"),
        ],
    );
    git(d, &["commit", "-qm", "add gitlink"]);
    let base = GitCli.head(&cwd)?;
    git(
        d,
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{second},vendor/sub"),
        ],
    );
    git(d, &["commit", "-qm", "bump gitlink"]);
    for ignore in ["none", "all"] {
        git(d, &["config", "diff.submodule", "log"]);
        git(d, &["config", "diff.ignoreSubmodules", ignore]);
        let diff = GitCli.diff_since(&cwd, &base)?;
        assert!(
            diff.contains("diff --git a/vendor/sub b/vendor/sub"),
            "{diff}"
        );
        assert!(diff.contains("160000"), "{diff}");
        assert_eq!(
            out_of_scope_paths(&diff, &["src/a.rs".into()]),
            ["vendor/sub"],
            "{ignore}: {diff}"
        );
        assert!(out_of_scope_paths(&diff, &["vendor/sub".into()]).is_empty());
    }
    assert!(GitCli.diff_since(&cwd, "HEAD")?.is_empty());
    Ok(())
}

#[test]
fn current_branch_of_missing_dir_errs() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let missing = tmp.path().join("no-such-dir");
    assert!(GitCli.current_branch(&missing.to_string_lossy()).is_err());
    Ok(())
}

#[test]
fn changed_outside_agents_ignores_harness_only_commits() -> anyhow::Result<()> {
    let tmp = repo()?;
    let d = tmp.path();
    let cwd = d.to_string_lossy();
    let reviewed = GitCli.head(&cwd)?;
    fs::create_dir_all(d.join(".agents/reviews"))?;
    fs::write(d.join(".agents/reviews/x-1.md"), "ĐẠT")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "review"]);
    assert!(GitCli.changed_outside_agents(&cwd, &reviewed)?.is_empty());
    fs::write(d.join("a.txt"), "2")?;
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "code after review"]);
    assert_eq!(
        GitCli.changed_outside_agents(&cwd, &reviewed)?,
        vec!["a.txt".to_string()]
    );
    // SHA không tồn tại: lỗi, không được coi là "không đổi gì".
    assert!(
        GitCli
            .changed_outside_agents(&cwd, "0123456789ab0123456789ab0123456789ab0123")
            .is_err()
    );
    Ok(())
}

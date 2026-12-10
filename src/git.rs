//! Truy vấn git tối thiểu cho việc kiểm bàn giao (chỉ đọc).

use anyhow::{Context, Result, bail};

use crate::proc::quiet_command;

pub trait Git {
    /// Paths of tracked blobs at `rev`, including nested paths and excluding gitlinks.
    fn files_at_rev(&self, _cwd: &str, _rev: &str) -> Result<Vec<String>> {
        bail!("git: files_at_rev chưa được hỗ trợ")
    }
    fn is_ancestor(&self, _cwd: &str, _ancestor: &str, _head: &str) -> Result<bool> {
        bail!("git: is_ancestor chưa được hỗ trợ")
    }
    fn head(&self, cwd: &str) -> Result<String>;
    /// Worktree không còn thay đổi chưa commit, kể cả tệp mới (bỏ qua `.agents/tasks/`, `.agents/.runtime/`).
    fn is_clean(&self, cwd: &str) -> Result<bool>;
    /// Commit mới nhất kể từ `since` có chạm `path`; None nếu không có.
    fn touched_since(&self, cwd: &str, since: &str, path: &str) -> Result<Option<String>>;
    /// Nội dung `path` trong commit HEAD; None nếu HEAD không chứa tệp (kể cả khi tệp có trên đĩa).
    fn file_at_head(&self, _cwd: &str, _path: &str) -> Result<Option<String>> {
        bail!("git: file_at_head chưa được hỗ trợ")
    }
    /// Nội dung `path` tại `rev`; None nếu commit không chứa tệp.
    fn file_at_rev(&self, _cwd: &str, _rev: &str, _path: &str) -> Result<Option<String>> {
        bail!("git: file_at_rev chưa được hỗ trợ")
    }
    /// Các commit trong `base..HEAD`: SHA, tiêu đề, và có chỉ chạm `.agents/` hay không.
    fn subjects_since(&self, _cwd: &str, _base: &str) -> Result<Vec<(String, String, bool)>> {
        bail!("git: subjects_since chưa được hỗ trợ")
    }
    /// Tệp ngoài `.agents/` khác nhau giữa `since` và HEAD; SHA lạ là lỗi.
    fn changed_outside_agents(&self, _cwd: &str, _since: &str) -> Result<Vec<String>> {
        bail!("git: changed_outside_agents chưa được hỗ trợ")
    }
    /// SHA commit của `rev`; lỗi nếu `rev` không tồn tại.
    fn rev_parse(&self, _cwd: &str, _rev: &str) -> Result<String> {
        bail!("git: rev_parse chưa được hỗ trợ")
    }
    /// Tên nhánh đang checkout.
    fn current_branch(&self, _cwd: &str) -> Result<String> {
        bail!("git: current_branch chưa được hỗ trợ")
    }
    /// Tạo worktree ở `path`; dùng lại nhánh nếu đã tồn tại.
    fn worktree_add(&self, _repo: &str, _path: &str, _branch: &str, _base: &str) -> Result<()> {
        bail!("git: worktree_add chưa được hỗ trợ")
    }
    /// Diff có dòng (`--unified=0`) từ `base` tới HEAD.
    fn diff_since(&self, _cwd: &str, _base: &str) -> Result<String> {
        bail!("git: diff_since chưa được hỗ trợ")
    }
}

pub struct GitCli;

fn git(cwd: &str, args: &[&str]) -> Result<String> {
    Ok(git_raw(cwd, args)?.trim().to_string())
}

fn git_raw(cwd: &str, args: &[&str]) -> Result<String> {
    let out = quiet_command("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()?;
    if !out.status.success() {
        bail!(
            "git {} lỗi: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Git for GitCli {
    fn files_at_rev(&self, cwd: &str, rev: &str) -> Result<Vec<String>> {
        let sha = self.rev_parse(cwd, rev)?;
        Ok(git_raw(cwd, &["ls-tree", "-r", "-z", &sha])?
            .split_terminator('\0')
            .filter_map(|entry| {
                let (fields, path) = entry.split_once('\t')?;
                (fields.split(' ').nth(1) == Some("blob")).then(|| path.to_string())
            })
            .collect())
    }

    fn is_ancestor(&self, cwd: &str, ancestor: &str, head: &str) -> Result<bool> {
        let ancestor = self.rev_parse(cwd, ancestor)?;
        let head = self.rev_parse(cwd, head)?;
        let out = quiet_command("git")
            .arg("-C")
            .arg(cwd)
            .args(["merge-base", "--is-ancestor", &ancestor, &head])
            .output()?;
        match out.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => bail!(
                "git merge-base lỗi: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        }
    }

    fn head(&self, cwd: &str) -> Result<String> {
        git(cwd, &["rev-parse", "HEAD"])
    }

    fn is_clean(&self, cwd: &str) -> Result<bool> {
        // Tệp mới chưa commit (mã nguồn) cũng tính là bẩn; chỉ bỏ qua tệp điều phối chép vào worktree.
        let status = git(
            cwd,
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--",
                ".",
                ":(exclude).agents/tasks",
                ":(exclude).agents/.runtime",
            ],
        )?;
        Ok(status.is_empty())
    }

    fn touched_since(&self, cwd: &str, since: &str, path: &str) -> Result<Option<String>> {
        let range = format!("{since}..HEAD");
        let out = git(cwd, &["log", "-1", "--format=%H", &range, "--", path])?;
        Ok((!out.is_empty()).then_some(out))
    }

    fn file_at_head(&self, cwd: &str, path: &str) -> Result<Option<String>> {
        self.file_at_rev(cwd, "HEAD", path)
    }

    fn file_at_rev(&self, cwd: &str, rev: &str, path: &str) -> Result<Option<String>> {
        let sha = self.rev_parse(cwd, rev)?;
        let entry = git_raw(
            cwd,
            &["--literal-pathspecs", "ls-tree", "-z", &sha, "--", path],
        )?;
        let Some((fields, listed_path)) = entry
            .strip_suffix('\0')
            .and_then(|entry| entry.split_once('\t'))
        else {
            return Ok(None);
        };
        let mut fields = fields.split(' ').skip(1);
        if fields.next() != Some("blob") || listed_path != path.trim_start_matches("./") {
            return Ok(None);
        }
        let oid = fields.next().context("git ls-tree: thiếu blob OID")?;
        git_raw(cwd, &["cat-file", "blob", oid]).map(Some)
    }

    fn subjects_since(&self, cwd: &str, base: &str) -> Result<Vec<(String, String, bool)>> {
        let range = format!("{base}..HEAD");
        let log = git_raw(
            cwd,
            &[
                "log",
                "--no-show-signature",
                "--format=%H%x00%s",
                "-z",
                &range,
                "--",
            ],
        )?;
        if log.is_empty() {
            return Ok(Vec::new());
        }
        let mut fields = log.strip_suffix('\0').unwrap_or(&log).split('\0');
        let mut commits = Vec::new();
        while let Some(sha) = fields.next() {
            let Some(subject) = fields.next() else {
                bail!("git log: thiếu tiêu đề commit {sha}");
            };
            // Tách đổi tên để xét cả đường dẫn cũ. Với merge, so với cha thứ nhất.
            let paths = git_raw(
                cwd,
                &[
                    "diff-tree",
                    "--root",
                    "-m",
                    "--first-parent",
                    "--no-commit-id",
                    "--name-only",
                    "--no-renames",
                    "-r",
                    "-z",
                    sha,
                    "--",
                ],
            )?;
            let only_agents = !paths.is_empty()
                && paths
                    .split_terminator('\0')
                    .all(|path| path.starts_with(".agents/"));
            commits.push((sha.into(), subject.into(), only_agents));
        }
        Ok(commits)
    }

    fn changed_outside_agents(&self, cwd: &str, since: &str) -> Result<Vec<String>> {
        let commit = format!("{since}^{{commit}}");
        let out = git(
            cwd,
            &[
                "diff",
                "--name-only",
                &commit,
                "HEAD",
                "--",
                ".",
                ":(exclude).agents",
            ],
        )?;
        Ok(out.lines().map(str::to_string).collect())
    }

    fn rev_parse(&self, cwd: &str, rev: &str) -> Result<String> {
        git(
            cwd,
            &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
        )
    }

    fn current_branch(&self, cwd: &str) -> Result<String> {
        git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"])
    }

    fn worktree_add(&self, repo: &str, path: &str, branch: &str, base: &str) -> Result<()> {
        let reference = format!("refs/heads/{branch}");
        if git(repo, &["rev-parse", "--verify", "--quiet", &reference]).is_ok() {
            git(repo, &["worktree", "add", path, branch])?;
        } else {
            git(repo, &["worktree", "add", "-b", branch, path, base])?;
        }
        Ok(())
    }

    fn diff_since(&self, cwd: &str, base: &str) -> Result<String> {
        git(
            cwd,
            &[
                "-c",
                "core.quotePath=false",
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--no-renames",
                "--unified=0",
                "--submodule=short",
                "--ignore-submodules=none",
                base,
                "HEAD",
            ],
        )
    }
}

/// Thêm `.agents/handoff/` vào tệp `info/exclude` của repo (hỗ trợ cả git worktree).
/// Trả `Ok(false)` nếu `cwd` không phải git repo.
pub fn ensure_handoff_excluded(cwd: &str) -> Result<bool> {
    let out = quiet_command("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--git-path", "info/exclude"])
        .output()?;
    if !out.status.success() {
        return Ok(false);
    }
    let rel = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if rel.is_empty() {
        return Ok(false);
    }
    let rel_path = std::path::Path::new(&rel);
    let exclude_path = if rel_path.is_absolute() {
        rel_path.to_path_buf()
    } else {
        std::path::Path::new(cwd).join(rel_path)
    };
    const PATTERN: &str = ".agents/handoff/";
    if let Ok(existing) = std::fs::read_to_string(&exclude_path)
        && existing.lines().any(|l| l.trim() == PATTERN)
    {
        return Ok(true);
    }
    if let Some(parent) = exclude_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    let needs_nl = std::fs::read(&exclude_path)
        .map(|b| !b.is_empty() && !b.ends_with(b"\n"))
        .unwrap_or(false);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&exclude_path)?;
    if needs_nl {
        writeln!(f)?;
    }
    writeln!(f, "{PATTERN}")?;
    Ok(true)
}

use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::git::Git;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AuditReceipt {
    pub task_id: String,
    pub head_sha: String,
    pub base_sha: String,
    pub config_hash: String,
    /// Whether the guard ran and passed. Ready requires this when
    /// `workflow.block_lint_bypass` is enabled at ready time.
    pub guard_ok: bool,
    pub gate_exit: i32,
    pub finished_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LaneReceipt {
    pub entry: String,
    pub task_id: Option<String>,
    pub worktree: String,
    pub head_sha: String,
    pub base_sha: String,
    pub gate_cmd: String,
    pub config_hash: String,
    pub guard_ok: bool,
    pub gate_exit: i32,
    pub finished_ms: i64,
}

impl AuditReceipt {
    /// Export only: readiness always reads the store, never this worker-writable file.
    pub fn export(&self, repo: &Path, head: &str) -> Result<()> {
        ensure!(
            super::valid_task_id(&self.task_id),
            "invalid receipt task_id"
        );
        let dir = repo.join(".agents/.runtime/audit");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.json", self.task_id));
        let mut receipt = serde_json::to_value(self)?;
        receipt["gate_sha"] = self.head_sha.as_str().into();
        if head != self.head_sha {
            receipt["head_sha"] = head.into();
            receipt["gate_scope"] = ".agents/-only diff".into();
        }
        std::fs::write(&path, serde_json::to_vec_pretty(&receipt)?)
            .with_context(|| format!("write audit receipt {}", path.display()))
    }
}

pub fn config_hash_at(git: &dyn Git, cwd: &str, head: &str) -> Result<String> {
    let mut files = Vec::new();
    for path in git.files_at_rev(cwd, head)? {
        if is_config(&path) {
            let content = git
                .file_at_rev(cwd, head, &path)?
                .with_context(|| format!("config disappeared at {head}: {path}"))?;
            files.push((path, content));
        }
    }
    Ok(config_hash(
        files.iter().map(|(p, c)| (p.as_str(), c.as_str())),
    ))
}

/// FNV-1a 64 over length-prefixed path/content records, sorted by path then content.
pub fn config_hash<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    // Every byte length must fit the receipt's fixed eight-byte little-endian prefix.
    const { assert!(usize::BITS <= u64::BITS) }
    let mut files: Vec<_> = files
        .into_iter()
        .filter(|(path, _)| is_config(path))
        .collect();
    files.sort_unstable();
    let mut hash = 0xcbf29ce484222325u64;
    for (path, content) in files {
        for field in [path, content] {
            let length = (field.len() as u64).to_le_bytes();
            for byte in length.into_iter().chain(field.bytes()) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
    format!("{hash:016x}")
}

fn is_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with("eslint.config.") && name.len() > "eslint.config.".len())
        || name.starts_with(".eslintrc")
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || matches!(
            name,
            "ruff.toml"
                | ".ruff.toml"
                | "clippy.toml"
                | ".clippy.toml"
                | "rustfmt.toml"
                | ".rustfmt.toml"
                | "pyproject.toml"
                | "Cargo.toml"
                | "package.json"
                | "mypy.ini"
                | ".mypy.ini"
                | "pyrightconfig.json"
                | "pytest.ini"
                | ".flake8"
                | "setup.cfg"
                | "tox.ini"
        )
        || path.strip_prefix(".github/workflows/").is_some_and(|file| {
            !file.contains('/') && (file.ends_with(".yml") || file.ends_with(".yaml"))
        })
}

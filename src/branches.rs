//! Đọc và sửa khối `### <nhánh>` trong BRANCHES.md — chỉ là hàm thuần trên văn bản,
//! không đụng tệp, không khóa.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::git::Git;
use crate::store::Store;

pub const STATUSES: [&str; 8] = [
    "wip",
    "blocked",
    "ready",
    "merging",
    "merged",
    "deployed",
    "needs-rebase",
    "failed",
];

pub const FIELDS: [&str; 14] = [
    "status",
    "lane",
    "tier",
    "head",
    "base",
    "depends_on",
    "migration",
    "touches_hotspot",
    "summary",
    "verify",
    "review",
    "docs",
    "registered",
    "git",
];

fn valid_part(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

/// Tên mục dạng `<repo>/<nhánh>`: đúng một `/`, mỗi phần 1–64 ký tự `[a-z0-9._-]`.
pub fn validate_entry(entry: &str) -> Result<()> {
    let parts: Vec<&str> = entry.split('/').collect();
    if parts.len() != 2 || !parts.iter().all(|p| valid_part(p)) {
        bail!(
            "tên mục không hợp lệ: {entry:?} (cần dạng repo/nhánh, mỗi phần 1-64 ký tự a-z 0-9 . _ -)"
        );
    }
    Ok(())
}

pub fn validate_fields(fields: &[(String, String)]) -> Result<()> {
    for (i, (k, v)) in fields.iter().enumerate() {
        if !FIELDS.contains(&k.as_str()) {
            bail!("khóa trường không hợp lệ: {k:?}");
        }
        if fields[..i].iter().any(|(k2, _)| k2 == k) {
            bail!("khóa trường bị trùng: {k:?}");
        }
        if v.trim().is_empty() {
            bail!("giá trị của {k} đang trống");
        }
        if v.contains('\n') || v.contains('\r') {
            bail!("giá trị của {k} không được chứa xuống dòng");
        }
        if v.contains(" # ") || v.contains("\t# ") {
            bail!("giá trị của {k} không được chứa ' # ' (sẽ bị cắt như chú thích khi đọc lại)");
        }
        if v.trim() == "#" || v.trim().starts_with("# ") {
            bail!("giá trị của {k} không được bắt đầu bằng '# ' (sẽ đọc lại thành rỗng)");
        }
        if k == "status" && !STATUSES.contains(&v.trim()) {
            bail!(
                "trạng thái không hợp lệ: {v:?} (hợp lệ: {})",
                STATUSES.join(" ")
            );
        }
    }
    Ok(())
}

fn content(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

/// Phân tích dòng trường `- khóa: giá trị`, trả khóa và phần sau dấu `:` (chưa cắt chú thích).
fn parse_field(line: &str) -> Option<(&str, &str)> {
    let rest = content(line).strip_prefix("- ")?;
    let (k, v) = rest.split_once(':')?;
    if k.is_empty() || !k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return None;
    }
    Some((k, v))
}

fn strip_comment(v: &str) -> &str {
    let cut = [v.find(" # "), v.find("\t# ")]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(v.len());
    v[..cut].trim()
}

/// Tìm khối của `entry`: `(chỉ số dòng tiêu đề, chỉ số dòng kết thúc không gồm)`.
fn find_block(lines: &[&str], entry: &str) -> Result<Option<(usize, usize)>> {
    let heading = format!("### {entry}");
    let is_heading = |i: usize, l: &str| {
        let c = content(l);
        // BOM đầu tệp không tính vào dòng đầu
        let c = if i == 0 {
            c.strip_prefix('\u{feff}').unwrap_or(c)
        } else {
            c
        };
        let Some(rest) = c.strip_prefix(heading.as_str()) else {
            return false;
        };
        let t = rest.trim_start();
        // chỉ chấp nhận khoảng trắng rồi (tùy chọn) chú thích `# ...` sau tên mục
        rest.trim().is_empty()
            || (rest.starts_with([' ', '\t']) && (t == "#" || t.starts_with("# ")))
    };
    let mut hits = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| is_heading(*i, l))
        .map(|(i, _)| i);
    let Some(start) = hits.next() else {
        return Ok(None);
    };
    if hits.next().is_some() {
        bail!("mục {entry} xuất hiện nhiều lần trong BRANCHES.md");
    }
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.starts_with('#'))
        .map_or(lines.len(), |p| start + 1 + p);
    Ok(Some((start, end)))
}

pub fn read_entry(text: &str, entry: &str) -> Result<Option<Vec<(String, String)>>> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some((start, end)) = find_block(&lines, entry)? else {
        return Ok(None);
    };
    let fields = lines[start + 1..end]
        .iter()
        .filter_map(|l| parse_field(l))
        .map(|(k, v)| (k.to_string(), strip_comment(v).to_string()))
        .collect();
    Ok(Some(fields))
}

/// Cập nhật (hoặc tạo) khối `entry`; trả `(văn bản mới, created)`.
pub fn upsert_entry(
    text: &str,
    entry: &str,
    updates: &[(String, String)],
) -> Result<(String, bool)> {
    // khóa trùng trong `updates`: giữ bản cuối cùng
    let deduped: Vec<(String, String)> = updates
        .iter()
        .enumerate()
        .filter(|(i, (k, _))| !updates[i + 1..].iter().any(|(k2, _)| k2 == k))
        .map(|(_, kv)| kv.clone())
        .collect();
    let updates = deduped.as_slice();
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let field_line = |k: &str, v: &str| format!("- {k}: {}{eol}", v.trim());
    let lines: Vec<&str> = text.split_inclusive('\n').collect();

    let Some((start, end)) = find_block(&lines, entry)? else {
        let mut out = text.trim_end_matches(['\n', '\r']).to_string();
        if !out.is_empty() {
            out.push_str(eol);
            out.push_str(eol);
        }
        out.push_str(&format!("### {entry}{eol}"));
        for (k, v) in updates {
            out.push_str(&field_line(k, v));
        }
        return Ok((out, true));
    };

    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut seen = vec![false; updates.len()];
    let mut last_field = start;
    for (i, line) in lines.iter().enumerate().take(end).skip(start + 1) {
        let Some((k, _)) = parse_field(line) else {
            continue;
        };
        last_field = i;
        if let Some(j) = updates.iter().rposition(|(uk, _)| uk == k) {
            out[i] = field_line(k, &updates[j].1);
            seen[j] = true;
            // khóa trùng trong cùng khối: các cập nhật khác cùng khóa cũng coi như đã xử lý
            for (s, (uk, _)) in seen.iter_mut().zip(updates) {
                if uk == k {
                    *s = true;
                }
            }
        }
    }
    let new_lines: String = updates
        .iter()
        .zip(&seen)
        .filter(|(_, s)| !**s)
        .map(|((k, v), _)| field_line(k, v))
        .collect();
    if !new_lines.is_empty() {
        // dòng liền trước chỗ chèn có thể là dòng cuối tệp thiếu xuống dòng
        if !out[last_field].ends_with('\n') {
            out[last_field].push_str(eol);
        }
        out[last_field].push_str(&new_lines);
    }
    Ok((out.concat(), false))
}

pub const LOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// Tệp khóa: `<thư mục chứa BRANCHES.md>/.agents/.runtime/locks/branches.lock`.
pub fn lock_path(file: &Path) -> PathBuf {
    let parent = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join(".agents/.runtime/locks/branches.lock")
}

/// Giữ khóa tệp HĐH; kernel nhả khóa khi tiến trình thoát, kể cả khi bị dừng đột ngột.
/// Không bao giờ xóa tệp khóa, kể cả khi drop.
#[derive(Debug)]
pub struct BranchLock {
    file: std::fs::File,
    path: PathBuf,
}

impl Drop for BranchLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

static LOCK_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Khóa độc quyền bằng HĐH; kernel nhả khóa khi tiến trình thoát, không có TTL.
/// Không bao giờ xóa tệp khóa. Xóa tệp đang được giữ từ bên ngoài là không hỗ trợ:
/// Windows chặn bằng share mode; Unix chỉ kiểm tra inode bị thay trước khi lấy khóa.
pub fn acquire_lock(path: &Path, timeout: Duration) -> Result<BranchLock> {
    acquire_lock_with(path, timeout, &|p| {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x1 | 0x2); // Không FILE_SHARE_DELETE: giữ nguyên danh tính tệp khóa.
        }
        options.open(p)
    })
}

/// Như `acquire_lock` nhưng cho phép thay bước mở tệp để kiểm tra tranh chấp.
#[doc(hidden)]
pub fn acquire_lock_with(
    path: &Path,
    timeout: Duration,
    open: &dyn Fn(&Path) -> std::io::Result<std::fs::File>,
) -> Result<BranchLock> {
    use std::fs::TryLockError;
    use std::io::ErrorKind;

    let start = std::time::Instant::now();
    loop {
        let last_err: Option<std::io::Error>;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("không tạo được thư mục khóa {}", path.display()))?;
        }
        match open(path) {
            Ok(file) => {
                let lock = BranchLock {
                    file,
                    path: path.to_path_buf(),
                };
                match lock.file.try_lock() {
                    Ok(()) => {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::MetadataExt;
                            let held = lock.file.metadata().with_context(|| {
                                format!("không đọc được khóa {}", lock.path.display())
                            })?;
                            match std::fs::metadata(&lock.path) {
                                Ok(current)
                                    if (held.dev(), held.ino())
                                        == (current.dev(), current.ino()) =>
                                {
                                    return Ok(lock);
                                }
                                Ok(_) => {
                                    last_err = Some(std::io::Error::other("inode khóa đã bị thay"))
                                }
                                Err(e) if e.kind() == ErrorKind::NotFound => last_err = Some(e),
                                Err(e) => {
                                    return Err(e).with_context(|| {
                                        format!("không đọc được khóa {}", lock.path.display())
                                    });
                                }
                            }
                        }
                        #[cfg(not(unix))]
                        return Ok(lock);
                    }
                    Err(TryLockError::WouldBlock) => last_err = None,
                    Err(TryLockError::Error(e)) => {
                        return Err(e)
                            .with_context(|| format!("không khóa được {}", lock.path.display()));
                    }
                }
            }
            Err(e)
                if !path.is_dir()
                    && (matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied)
                        || cfg!(windows) && e.raw_os_error() == Some(32)) =>
            {
                last_err = Some(e)
            }
            Err(e) => {
                return Err(e).with_context(|| format!("không mở được khóa {}", path.display()));
            }
        }
        if start.elapsed() >= timeout {
            let why = last_err.map(|e| format!("; {e}")).unwrap_or_default();
            bail!(
                "BRANCHES.md đang bị khóa tại {} (quá {}s){why}",
                path.display(),
                timeout.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Thợ không được ghi sổ nhánh; terminal khác hoặc người dùng thì được.
pub fn ensure_writer(store: &Store, caller_terminal: Option<&str>) -> Result<()> {
    if let Some(t) = caller_terminal
        && let Some(row) = store.terminal(t)?
        && row.role.as_deref() == Some("worker")
    {
        bail!("thợ ({t}) không được ghi BRANCHES.md — báo BOT-CEO qua agm send");
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BranchUpdate {
    pub file: PathBuf,
    pub entry: String,
    pub fields: Vec<(String, String)>,
    pub worktree: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateOutcome {
    pub entry: String,
    pub created: bool,
    pub fields: Vec<(String, String)>,
}

/// Đọc một mục từ tệp; tệp thiếu coi như không có mục.
pub fn get(file: &Path, entry: &str) -> Result<Option<Vec<(String, String)>>> {
    validate_entry(entry)?;
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("không đọc được {}", file.display())),
    };
    read_entry(&text, entry)
}

fn is_sha(s: &str) -> bool {
    (12..=40).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Kết quả git lấy trước khi giữ khóa: (worktree sạch, HEAD thật, bằng chứng review).
struct GitSnapshot {
    require_verdict: bool,
    wt: String,
    clean: bool,
    head: String,
    review: Option<ReviewEvidence>,
    workflow_review: Option<String>,
    workflow_receipt: Option<(String, bool)>,
    lane_receipt: Option<bool>,
}

/// Những gì git nói về tệp review mà trường `review` trỏ tới.
struct ReviewEvidence {
    /// Giá trị `review` đã dùng để truy vấn git (phải trùng giá trị sau khi gộp).
    value: String,
    /// Nội dung tệp review trong commit HEAD (None = chưa commit).
    text: Option<String>,
    /// Tệp ngoài `.agents/` đã đổi từ commit được review tới HEAD.
    changed: Vec<String>,
}

const REVIEW_FORMAT: &str = ".agents/reviews/<ID>-<n>.md@<sha>";

pub const REVIEW_CLASSES: &[&str] = &[
    "try-except-scope",
    "try-except-in-tests",
    "silent-catch-or-bare-except",
    "dead-code-and-unused",
    "redundant-abstraction",
    "function-naming-intent",
    "function-naming-consistency",
    "lint-bypass-directives",
    "spec",
    "security",
    "scope",
    "concurrency",
    "other",
];

fn review_tag<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let line = line.trim_start();
    let line = line.strip_prefix(['-', '*']).unwrap_or(line).trim_start();
    let line = line.trim_start_matches(['*', ' ', '\t']);
    let value = line
        .strip_prefix(key)?
        .trim_start()
        .trim_start_matches(['*', ' ', '\t'])
        .trim_start();
    value.strip_prefix(':').map(|v| {
        v.trim_start()
            .trim_start_matches(['*', ' ', '\t'])
            .trim_end_matches(['*', ' ', '\t'])
            .trim()
    })
}

fn starts_word(text: &str, word: &str) -> bool {
    text.strip_prefix(word)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

fn blocker_line(line: &str) -> bool {
    let line = line.trim_start();
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (2..=6).contains(&hashes) && starts_word(line[hashes..].trim_start(), "blocker") {
        return true;
    }
    let item = line.strip_prefix(['-', '*']).or_else(|| {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0)
            .then(|| line[digits..].strip_prefix('.'))
            .flatten()
    });
    item.is_some_and(|item| {
        let item = item.trim_start();
        item.starts_with("[blocker]") || starts_word(item.trim_start_matches('*'), "blocker")
    })
}

fn check_verdict(path: &str, text: &str) -> Result<()> {
    let mut verdict = None;
    let mut blocker = false;
    for line in text.lines() {
        let line = line.to_lowercase();
        if verdict.is_none()
            && let Some(value) =
                review_tag(&line, "verdict").or_else(|| review_tag(&line, "kết luận"))
        {
            verdict = ["đạt", "chưa đạt", "conflict", "pass", "fail"]
                .into_iter()
                .find(|word| starts_word(value, word));
        }
        blocker |= blocker_line(&line);
        if let Some(value) = review_tag(&line, "class") {
            let token = value.trim().trim_start_matches('`');
            let end = token
                .char_indices()
                .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-'))
                .map_or(token.len(), |(i, _)| i);
            let tag = &token[..end];
            // token phải kết thúc bằng EOL, whitespace, backtick, comma, `)` hoặc `.`
            let boundary = token[end..]
                .chars()
                .next()
                .is_none_or(|c| matches!(c, ' ' | '\t' | '`' | ',' | ')' | '.'));
            if !boundary || !REVIEW_CLASSES.contains(&tag) {
                bail!("không thể đặt ready: {path} có class không hợp lệ {tag:?}");
            }
        }
    }
    if !matches!(verdict, Some("pass" | "đạt")) {
        bail!("không thể đặt ready: {path} cần dòng verdict: PASS (hoặc kết luận: ĐẠT)");
    }
    if blocker {
        bail!("không thể đặt ready: {path} có Blocker nhưng verdict: PASS");
    }
    Ok(())
}

/// Tách `<tệp>@<sha>` ở token đầu của `review`; phần sau khoảng trắng là ghi chú tự do.
fn parse_review(value: &str) -> Result<(&str, &str)> {
    let token = value.split_whitespace().next().unwrap_or("");
    let Some((path, sha)) = token.rsplit_once('@') else {
        bail!("không thể đặt ready: review phải có dạng {REVIEW_FORMAT} (đang là {value:?})");
    };
    let safe = path.starts_with(".agents/reviews/")
        && path.ends_with(".md")
        && !path.contains('\\')
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if !safe {
        bail!(
            "không thể đặt ready: review phải trỏ tệp .md trong .agents/reviews/ (đang là {path:?})"
        );
    }
    if !is_sha(sha) {
        bail!(
            "không thể đặt ready: SHA đã review phải là 12-40 ký tự hex thường (đang là {sha:?})"
        );
    }
    Ok((path, sha))
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .rfind(|(k, _)| k == key)
        .map(|(_, v)| v.trim())
}

/// Bằng chứng review phải: đã commit ở HEAD, nhắc đúng commit được review, và từ commit đó
/// tới HEAD không đổi gì ngoài `.agents/` (chỉ thêm tệp review/log).
fn check_review(merged: &[(String, String)], snap: &GitSnapshot) -> Result<()> {
    let Some(value) = field(merged, "review") else {
        bail!("không thể đặt ready: thiếu review={REVIEW_FORMAT} (bằng chứng Reviewer đã chạy)");
    };
    let (path, sha) = parse_review(value)?;
    let Some(ev) = snap.review.as_ref().filter(|e| e.value == value) else {
        bail!("không thể đặt ready: BRANCHES.md đổi trong lúc kiểm review — chạy lại");
    };
    let Some(text) = ev.text.as_deref() else {
        bail!(
            "không thể đặt ready: {path} chưa commit ở HEAD của {}",
            snap.wt
        );
    };
    let short = &sha[..7];
    if !text.contains(short) {
        bail!("không thể đặt ready: {path} không nhắc commit được review {short}");
    }
    if !ev.changed.is_empty() {
        bail!(
            "không thể đặt ready: mã đổi sau commit được review {short}: {}",
            ev.changed.join(", ")
        );
    }
    if snap.require_verdict {
        check_verdict(path, text)?;
        if let Some(reference) = &snap.workflow_review
            && parse_review(reference)? != (path, sha)
        {
            bail!("không thể đặt ready: {path}: review khác bản ghi PASS của workflow");
        }
    }
    Ok(())
}

fn receipt_covers(
    git: &dyn Git,
    wt: &str,
    head: &str,
    receipt_head: &str,
    guard_ok: bool,
    gate_exit: i32,
    block_lint_bypass: bool,
) -> bool {
    (!block_lint_bypass || guard_ok)
        && gate_exit == 0
        && (receipt_head == head
            || (git.is_ancestor(wt, receipt_head, head).unwrap_or(false)
                && git
                    .changed_outside_agents(wt, receipt_head)
                    .is_ok_and(|files| files.is_empty())))
}

/// Bảo vệ ready: kiểm tra HEAD, worktree sạch, receipt và bằng chứng review.
/// Mọi lệnh git đã chạy xong trước khi giữ khóa.
fn check_ready(entry: &str, merged: &[(String, String)], snap: Option<&GitSnapshot>) -> Result<()> {
    let head = field(merged, "head").unwrap_or("");
    if !is_sha(head) {
        bail!("không thể đặt ready: head phải là SHA 12-40 ký tự hex thường (đang là {head:?})");
    }
    let Some(snap) = snap else {
        bail!("không thể đặt ready: thiếu worktree để kiểm tra git");
    };
    if !snap.clean {
        bail!(
            "không thể đặt ready: worktree {} còn thay đổi chưa commit",
            snap.wt
        );
    }
    if !snap.head.starts_with(head) {
        bail!(
            "không thể đặt ready: head khai {head} không khớp HEAD thật {}",
            snap.head
        );
    }
    if let Some((task_id, false)) = &snap.workflow_receipt {
        bail!(
            "không thể đặt ready: thiếu audit receipt hoặc receipt đã cũ cho {task_id} — chạy lại gate"
        );
    }
    if snap.lane_receipt == Some(false) {
        bail!(
            "không thể đặt ready: thiếu lane receipt hoặc receipt đã cũ cho {entry} — chạy agm gate run --entry {entry}"
        );
    }
    check_review(merged, snap)
}

/// Ghi tệp qua tệp tạm rồi đổi tên; `PermissionDenied` (Defender/indexer giữ tệp) thử lại.
#[doc(hidden)]
pub fn write_atomic_with(
    file: &Path,
    text: &str,
    rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    use std::io::Write;

    let n = LOCK_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = file.with_file_name(format!("BRANCHES.md.tmp-{}-{n}", std::process::id()));
    // Chỉ dọn tệp do lần ghi này tạo ra.
    let mut output = std::fs::File::create_new(&tmp)
        .with_context(|| format!("tạo tệp tạm {}", tmp.display()))?;
    let cleanup = |context: String| match std::fs::remove_file(&tmp) {
        Ok(()) => context,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => context,
        Err(e) => format!("{context} (không xóa được {}: {e})", tmp.display()),
    };
    let written = output.write_all(text.as_bytes());
    drop(output);
    if let Err(e) = written {
        return Err(e).context(cleanup(format!("ghi tệp tạm {}", tmp.display())));
    }
    let mut retries = 0;
    loop {
        match rename(&tmp, file) {
            Ok(()) => return Ok(()),
            Err(e)
                if retries < 10
                    && (e.kind() == std::io::ErrorKind::PermissionDenied
                        // Windows: sharing/lock violation (Defender, indexer) không map thành PermissionDenied
                        || matches!(e.raw_os_error(), Some(32 | 33))) =>
            {
                retries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(e).context(cleanup(format!("không ghi được {}", file.display())));
            }
        }
    }
}

fn do_update(
    cfg: &crate::config::Config,
    store: &Store,
    git: &dyn Git,
    caller_terminal: Option<&str>,
    req: &BranchUpdate,
    timeout: Duration,
) -> Result<UpdateOutcome> {
    validate_entry(&req.entry)?;
    validate_fields(&req.fields)?;
    if req.file.file_name().and_then(|n| n.to_str()) != Some("BRANCHES.md") {
        bail!(
            "chỉ được ghi tệp tên BRANCHES.md (nhận {})",
            req.file.display()
        );
    }
    ensure_writer(store, caller_terminal)?;
    // Không tự tạo BRANCHES.md: thiếu tệp là lỗi, và không để lại khóa/thư mục nào.
    let missing = || {
        anyhow::anyhow!(
            "không thấy {} — tạo tệp BRANCHES.md trước (vd một dòng tiêu đề) rồi chạy lại",
            req.file.display()
        )
    };
    if !req.file.exists() {
        return Err(missing());
    }
    // git có thể chậm: chạy trước khi giữ khóa, trong khóa chỉ so sánh chuỗi
    let last_status = req
        .fields
        .iter()
        .rfind(|(k, _)| k == "status")
        .map(|(_, v)| v.trim());
    let sets_head = req.fields.iter().any(|(k, _)| k == "head");
    let sets_review = req.fields.iter().any(|(k, _)| k == "review");
    let to_ready = last_status == Some("ready");
    let may_guard = match last_status {
        Some(s) => s == "ready",
        None => sets_head || sets_review,
    };
    if last_status == Some("ready")
        && let Some((_, h)) = req.fields.iter().rfind(|(k, _)| k == "head")
        && !is_sha(h.trim())
    {
        bail!(
            "không thể đặt ready: head phải là SHA 12-40 ký tự hex thường (đang là {:?})",
            h.trim()
        );
    }
    let snap = match req.worktree.as_deref() {
        Some(wt) if may_guard => {
            let head = git.head(wt)?;
            let workflow_run = store.task_runs(false)?.into_iter().rev().find(|run| {
                run.state != "cancelled"
                    && run.branch_entry.as_deref().map_or_else(
                        || {
                            crate::workflow::default_branch_entry(&run.repo_cwd, &run.task_id)
                                == req.entry
                        },
                        |entry| entry == req.entry,
                    )
            });
            let block_lint_bypass = cfg.workflow.block_lint_bypass;
            let workflow_receipt = workflow_run
                .as_ref()
                .map(|run| -> Result<_> {
                    let valid = store.audit_receipt(&run.task_id)?.is_some_and(|receipt| {
                        receipt_covers(
                            git,
                            wt,
                            &head,
                            &receipt.head_sha,
                            receipt.guard_ok,
                            receipt.gate_exit,
                            block_lint_bypass,
                        )
                    });
                    Ok((run.task_id.clone(), valid))
                })
                .transpose()?;
            let lane_receipt = if cfg.branches.require_lane_receipt && workflow_run.is_none() {
                Some(store.lane_receipt(&req.entry)?.is_some_and(|receipt| {
                    receipt_covers(
                        git,
                        wt,
                        &head,
                        &receipt.head_sha,
                        receipt.guard_ok,
                        receipt.gate_exit,
                        block_lint_bypass,
                    )
                }))
            } else {
                None
            };
            // review mới trong lệnh, không thì giá trị đang có (đọc không khóa; so lại trong khóa)
            let review = match field(&req.fields, "review") {
                Some(v) => Some(v.to_string()),
                None => get(&req.file, &req.entry)?
                    .and_then(|f| field(&f, "review").map(str::to_string)),
            };
            let review = match review {
                Some(value) => match parse_review(&value) {
                    Ok((path, sha)) => Some(ReviewEvidence {
                        text: git.file_at_head(wt, path)?,
                        changed: git.changed_outside_agents(wt, sha)?,
                        value,
                    }),
                    Err(_) => None, // check_ready báo lỗi định dạng
                },
                None => None,
            };
            Some(GitSnapshot {
                require_verdict: cfg.branches.require_verdict,
                wt: wt.to_string(),
                clean: git.is_clean(wt)?,
                head,
                review,
                workflow_receipt,
                lane_receipt,
                workflow_review: if cfg.branches.require_verdict {
                    workflow_run.and_then(|run| run.review_ref)
                } else {
                    None
                },
            })
        }
        _ => None,
    };
    let _lock = acquire_lock(&lock_path(&req.file), timeout)?;
    let text = match std::fs::read_to_string(&req.file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(missing()),
        Err(e) => {
            return Err(e).with_context(|| format!("không đọc được {}", req.file.display()));
        }
    };
    let (new_text, created) = upsert_entry(&text, &req.entry, &req.fields)?;
    let merged = read_entry(&new_text, &req.entry)?.unwrap_or_default();
    let merged_ready = merged.iter().any(|(k, v)| k == "status" && v == "ready");
    if merged_ready && (to_ready || sets_head || sets_review) {
        check_ready(&req.entry, &merged, snap.as_ref())?;
    }
    write_atomic_with(&req.file, &new_text, &|a, b| std::fs::rename(a, b))?;
    Ok(UpdateOutcome {
        entry: req.entry.clone(),
        created,
        fields: merged,
    })
}

/// Cập nhật một mục có khóa, bảo vệ ready và ghi nhật ký (cả khi lỗi).
pub fn update(
    cfg: &crate::config::Config,
    store: &Store,
    git: &dyn Git,
    caller_terminal: Option<&str>,
    req: &BranchUpdate,
    timeout: Duration,
    now_ms: i64,
) -> Result<UpdateOutcome> {
    let result = do_update(cfg, store, git, caller_terminal, req, timeout);
    let detail = req
        .fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ");
    if let Err(e) = store.log_action(
        caller_terminal.unwrap_or("user"),
        "branch",
        &req.entry,
        &detail,
        result.is_ok(),
        now_ms,
    ) {
        eprintln!("agm: không ghi được nhật ký branch: {e:#}");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_error_survives_missing_tmp_or_cleanup_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("BRANCHES.md");
        for replace_with_dir in [false, true] {
            let err = write_atomic_with(&file, "x", &|tmp, _| {
                std::fs::remove_file(tmp)?;
                if replace_with_dir {
                    std::fs::create_dir(tmp)?;
                }
                Err(std::io::Error::other("rename failed"))
            })
            .unwrap_err();
            assert_eq!(err.root_cause().to_string(), "rename failed");
            assert_eq!(err.to_string().contains("không xóa được"), replace_with_dir);
        }
        Ok(())
    }
}

//! Ghép terminal của herdr-core với phiên log (spec §5.3).
//! Thứ tự tin cậy: hook statusline / ghép tay (không bao giờ ghi đè) → cùng app + cùng cwd + bắt đầu gần lúc tạo terminal.
//! Chỉ ghép khi khớp **một–một hai chiều**: phiên là ứng viên duy nhất của terminal VÀ terminal là ứng viên duy nhất
//! của phiên. Phiên đã gắn với bất kỳ terminal nào (kể cả đã kết thúc) không bị ghép lại. Còn mơ hồ → `agm link`.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::params;

use crate::store::Store;

/// Phiên được coi là của terminal nếu bắt đầu trong khoảng [tạo − 1 phút, tạo + 10 phút].
const BEFORE_MS: i64 = 60_000;
const AFTER_MS: i64 = 600_000;

pub fn norm_cwd(p: &str) -> String {
    // Imported session metadata can contain drive-letter paths on Unix too.
    let drive_path =
        matches!(p.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic());
    if cfg!(windows) || drive_path {
        let s = p.replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let s = s.trim_end_matches('\\');
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    } else {
        let trimmed = p.trim_end_matches('/');
        if trimmed.is_empty() && p.starts_with('/') {
            "/".to_owned()
        } else {
            trimmed.to_owned()
        }
    }
}

pub fn canonical_cwd(p: &str) -> String {
    let Some(path) = crate::wsl::win_to_wsl_path(p) else {
        return norm_cwd(p);
    };
    let path = path.trim_end_matches('/');
    if let Some(rest) = path.strip_prefix("/mnt/")
        && matches!(rest.as_bytes(),[drive] | [drive,b'/',..] if drive.is_ascii_alphabetic())
    {
        path.to_lowercase()
    } else if path.is_empty() {
        "/".into()
    } else {
        path.into()
    }
}

fn source_for_app(app: &str) -> Option<&'static str> {
    match app {
        "codex" => Some("codex"),
        "claude-code" => Some("claude"),
        "opencode" => Some("opencode"),
        "antigravity" => Some("agy"),
        _ => None,
    }
}

/// Ghép mọi terminal đang sống chưa có phiên. Trả số liên kết mới.
/// Bỏ qua terminal có nhãn `agm.parent_rotation` (để vòng xoay tự ghép chính xác, không ghép non theo cwd+time).
pub fn link_all(store: &Store) -> Result<usize> {
    // terminal → danh sách phiên ứng viên
    let mut cands: Vec<(String, Vec<i64>)> = Vec::new();
    for t in store.terminals(true)? {
        if t.labels.contains_key("agm.parent_rotation") {
            continue;
        }
        let app = t
            .app
            .as_deref()
            .filter(|a| source_for_app(a).is_some())
            .or_else(|| t.labels.get("agm.app").map(String::as_str));
        let account = t
            .labels
            .get("agm.account")
            .map(String::as_str)
            .unwrap_or(crate::config::DEFAULT_ACCOUNT);
        let (Some(app), Some(cwd)) = (app, t.cwd.as_deref()) else {
            continue;
        };
        let Some(source) = source_for_app(app) else {
            continue;
        };
        // One OpenCode TUI hosts many sessions over its life: opened now, first prompt much later, `/new` anytime.
        let multi = source == "opencode";
        // Already linked: only an automatic OpenCode link may move on, to a session newer than the current one.
        let newer_than = match t.session {
            None => None,
            Some(sid) if multi && t.link_source.as_deref() == Some("auto") => Some(
                store
                    .conn()
                    .query_row(
                        "SELECT COALESCE(started_ms, 0) FROM sessions WHERE id = ?1",
                        [sid],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap_or(0),
            ),
            Some(_) => continue,
        };
        let want = canonical_cwd(cwd);
        let until = if multi {
            i64::MAX
        } else {
            t.created_ms + AFTER_MS
        };
        let mut stmt = store.conn().prepare(
            "SELECT s.id, s.cwd FROM sessions s
             WHERE s.source = ?1 AND s.account = ?5 AND s.started_ms BETWEEN ?2 AND ?3 AND s.started_ms > ?4
               AND NOT EXISTS (SELECT 1 FROM terminals x WHERE x.session = s.id)
             ORDER BY s.started_ms DESC, s.id DESC",
        )?;
        let mut ids: Vec<i64> = stmt
            .query_map(
                params![
                    source,
                    t.created_ms - BEFORE_MS,
                    until,
                    newer_than.unwrap_or(i64::MIN),
                    account
                ],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)),
            )?
            .filter_map(|r| r.ok())
            .filter(|(_, c)| c.as_deref().map(canonical_cwd).as_deref() == Some(want.as_str()))
            .map(|(id, _)| id)
            .collect();
        if multi {
            ids.truncate(1); // the newest session is the one this OpenCode terminal is working in
        }
        cands.push((t.address, ids));
    }
    // Mỗi phiên là ứng viên của bao nhiêu terminal.
    let mut claims: HashMap<i64, usize> = HashMap::new();
    for (_, ids) in &cands {
        for id in ids {
            *claims.entry(*id).or_default() += 1;
        }
    }
    let mut linked = 0;
    for (addr, ids) in &cands {
        if let [only] = ids.as_slice()
            && claims.get(only) == Some(&1)
        {
            store.link_terminal(addr, *only, "auto")?;
            linked += 1;
        }
    }
    Ok(linked)
}

/// Ghép phiên kế nhiệm Codex dựa vào thẻ `[agm-rot:<rot_id>]` ở đầu một lượt user bất kỳ từ `requested_ms`,
/// cùng `cwd` chuẩn hóa (không quy về repo root) và chưa gắn với terminal nào.
pub fn link_codex_rotation(
    store: &Store,
    terminal_addr: &str,
    rot_id: i64,
    cwd: &str,
    requested_ms: i64,
) -> Result<Option<i64>> {
    let want = canonical_cwd(cwd);
    let account = store
        .terminal(terminal_addr)?
        .and_then(|t| t.labels.get("agm.account").cloned())
        .unwrap_or_else(|| crate::config::DEFAULT_ACCOUNT.into());
    let tag = format!("[agm-rot:{rot_id}]");
    let tx = store.conn().unchecked_transaction()?;
    let already: Option<i64> = tx
        .query_row(
            "SELECT session FROM terminals WHERE address = ?1",
            [terminal_addr],
            |r| r.get(0),
        )
        .ok()
        .flatten();
    if let Some(sid) = already {
        return Ok(Some(sid));
    }
    let mut stmt = tx.prepare(
        "SELECT DISTINCT s.id, s.cwd
         FROM sessions s
         JOIN turns t ON t.session = s.id
         WHERE s.source = 'codex' AND s.account=?3
           AND COALESCE(s.started_ms, 0) >= ?1
           AND t.role = 'user'
           AND t.ts_ms >= ?1
           AND substr(t.summary, 1, length(?2)) = ?2
           AND NOT EXISTS (SELECT 1 FROM terminals x WHERE x.session = s.id)",
    )?;
    let matches: Vec<i64> = stmt
        .query_map(params![requested_ms, tag, account], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .filter_map(|r| r.ok())
        .filter(|(_, c)| c.as_deref().map(canonical_cwd).as_deref() == Some(want.as_str()))
        .map(|(id, _)| id)
        .collect();
    drop(stmt);
    if let [only] = matches.as_slice() {
        let updated = tx.execute(
            "UPDATE terminals SET session = ?2, link_source = 'rotation'
             WHERE address = ?1 AND session IS NULL
               AND NOT EXISTS (SELECT 1 FROM terminals x WHERE x.session = ?2)",
            params![terminal_addr, only],
        )?;
        tx.commit()?;
        if updated > 0 {
            return Ok(Some(*only));
        }
    }
    Ok(None)
}

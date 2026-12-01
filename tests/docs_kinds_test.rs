use std::fs;
use std::path::Path;

const DOCS: [&str; 6] = [
    "AGENTS-TUTORIAL.md",
    "BOT-CEO.md",
    "HERDR-CORE-BOT.md",
    "README.md",
    "README_vi.md",
    "docs/AGM-0.4.0-GUIDE.md",
];

const VIETNAMESE_KINDS: [&str; 7] = ["GIAO", "BÁO CÁO", "LỖI", "HỎI", "CHẶN", "ĐẠT", "CHƯA ĐẠT"];

fn read_doc(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

/// The kind a `--type` flag would carry: the token following `--type`, quotes/backticks trimmed.
fn vietnamese_kind_after_type_flag(line: &str) -> Option<String> {
    let marker = "--type";
    let mut search_from = 0;
    while let Some(rel) = line[search_from..].find(marker) {
        let start = search_from + rel;
        let tail = &line[start + marker.len()..];
        let chars: Vec<char> = tail.chars().collect();
        let mut i = 0;
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '`' || chars[i] == '\'') {
            i += 1;
        }
        let mut token = String::new();
        while i < chars.len()
            && (chars[i].is_alphabetic()
                || (chars[i].is_whitespace()
                    && i + 1 < chars.len()
                    && chars[i + 1].is_alphabetic()))
        {
            if chars[i].is_whitespace() {
                token.push(' ');
            } else {
                token.push(chars[i]);
            }
            i += 1;
        }
        let token = token.trim().to_string();
        if !token.is_empty()
            && VIETNAMESE_KINDS
                .iter()
                .any(|k| token.eq_ignore_ascii_case(k))
        {
            return Some(token);
        }
        search_from = start + marker.len();
    }
    None
}

/// A legacy kind presented as part of a joined list (`GIAO|BÁO CÁO`, `` `GIAO`, `BÁO CÁO`, `` …`).
fn legacy_kind_listed(line: &str) -> bool {
    VIETNAMESE_KINDS
        .iter()
        .any(|k| line.contains(&format!("{k}|")) || line.contains(&format!("`{k},")))
}

#[test]
fn operational_docs_teach_english_kinds() {
    for name in DOCS {
        let doc = read_doc(name);
        for (idx, line) in doc.lines().enumerate() {
            let n = idx + 1;
            if let Some(kind) = vietnamese_kind_after_type_flag(line) {
                panic!("{name}:{n}: --type example teaches Vietnamese kind {kind}: {line}");
            }
            if legacy_kind_listed(line) {
                panic!("{name}:{n}: legacy kind listed as canonical: {line}");
            }
        }
    }
    let readme = read_doc("README.md");
    for token in ["agm run show", "scripts/agm-run.sh", "agm messages prune"] {
        assert!(readme.contains(token), "README.md must teach {token}");
    }
}

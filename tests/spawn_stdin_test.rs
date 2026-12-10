use std::fs;
use std::path::Path;

use walkdir::WalkDir;

#[test]
fn spawned_children_never_inherit_stdin() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let proc_source = root.join("src").join("proc.rs");
    let mut failures = Vec::new();
    for entry in WalkDir::new(root.join("src")).sort_by_file_name() {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let source = fs::read_to_string(path)?;
        let lines: Vec<_> = source
            .lines()
            .take_while(|line| !line.trim_start().starts_with("#[cfg(test)]"))
            .collect();
        for (index, line) in lines.iter().enumerate() {
            // Only the factory itself is exempt: it returns a builder without spawning it.
            if path == proc_source
                && (line.trim_start().starts_with("pub fn quiet_command(")
                    || line.trim() == "let command = Command::new(program);")
            {
                continue;
            }
            let constructors = line
                .match_indices("quiet_command(")
                .chain(line.match_indices("Command::new("));
            for (offset, constructor) in constructors {
                let indent = line.len() - line.trim_start().len();
                let rest = &line[offset + constructor.len()..];
                let next_lines = lines[index + 1..].iter().take(79).take_while(|next| {
                    let trimmed = next.trim_start();
                    let starts_function = ["fn ", "pub fn ", "pub(crate) fn "]
                        .iter()
                        .any(|prefix| trimmed.starts_with(prefix));
                    // Attributes inside a function can precede the stdin setting.
                    let starts_item =
                        trimmed.starts_with("#[") && next.len() - trimmed.len() < indent;
                    !starts_function && !starts_item
                });
                let isolated = std::iter::once(rest)
                    .chain(next_lines.copied())
                    .any(|line| line.contains(".stdin(") || line.contains(".output()"));
                if !isolated {
                    let relative = path.strip_prefix(root)?;
                    failures.push(format!("{}:{}", relative.display(), index + 1));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Commands missing explicit stdin or .output():\n{}",
        failures.join("\n")
    );
    Ok(())
}

use std::fs;
use std::path::Path;

use agmag::proc::quiet_command;
use walkdir::WalkDir;

fn raw_spawns(src_root: &Path) -> Vec<String> {
    let mut hits = Vec::new();
    for entry in WalkDir::new(src_root).sort_by_file_name() {
        let entry = entry.expect("walk Rust source tree");
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let relative = path.strip_prefix(src_root).expect("path under source root");
        if relative == Path::new("daemon_ctl.rs") {
            continue;
        }
        let in_proc = relative == Path::new("proc.rs");
        let source = fs::read_to_string(path).expect("read Rust source file");
        for (index, line) in source.lines().enumerate() {
            // In proc.rs only the factory line may build a raw Command.
            if in_proc && line.trim() == "let command = Command::new(program);" {
                continue;
            }
            if line.contains("Command::new(") {
                hits.push(format!("{}:{}", relative.display(), index + 1));
            }
        }
    }
    hits
}

#[test]
fn spawn_sites_use_quiet_command() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let hits = raw_spawns(&src);
    assert!(
        hits.is_empty(),
        "Raw command constructors:\n{}",
        hits.join("\n")
    );
}

#[test]
fn scan_flags_a_raw_spawn() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(src.join("x.rs"), r#"Command::new("git")"#)?;
    assert_eq!(raw_spawns(&src), ["x.rs:1"]);
    Ok(())
}

#[test]
fn scan_allows_proc_and_daemon_ctl() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(src.join("daemon_ctl.rs"), r#"Command::new("git")"#)?;
    fs::write(
        src.join("proc.rs"),
        "pub fn quiet_command() {\n    let command = Command::new(program);\n}\n#[cfg(test)]\nmod tests {\n    fn t() { quiet_command(\"ping\"); }\n}\n",
    )?;
    assert!(raw_spawns(&src).is_empty());
    Ok(())
}

#[test]
fn scan_flags_a_raw_spawn_after_proc_test_module() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("proc.rs"),
        "pub fn quiet_command() {\n    let command = Command::new(program);\n}\n#[cfg(test)]\nmod tests {\n    fn t() { quiet_command(\"ping\"); }\n}\npub fn kill() {\n    Command::new(\"git\");\n}\n",
    )?;
    assert_eq!(raw_spawns(&src), ["proc.rs:9"]);
    Ok(())
}

#[test]
fn scan_flags_a_raw_spawn_in_proc_production_code() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let src = temp.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("proc.rs"),
        "pub fn kill() {\n    Command::new(\"taskkill\");\n}\n#[cfg(test)]\nmod tests {}\n",
    )?;
    assert_eq!(raw_spawns(&src), ["proc.rs:2"]);
    Ok(())
}

#[test]
fn quiet_command_output_is_captured() -> anyhow::Result<()> {
    #[cfg(windows)]
    let output = quiet_command("cmd").args(["/C", "echo hi"]).output()?;
    #[cfg(unix)]
    let output = quiet_command("sh").args(["-c", "echo hi"]).output()?;
    assert!(output.status.success());
    assert_eq!(std::str::from_utf8(&output.stdout)?.trim(), "hi");
    Ok(())
}

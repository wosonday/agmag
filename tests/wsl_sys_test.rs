use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use agmag::config::Config;
use agmag::wsl::check_accounts;
use anyhow::Result;

// Re-enter only this test with a private environment. No process-global env mutations.
fn fixture(test: &str) -> Result<Option<PathBuf>> {
    if let Some(root) = std::env::var_os("AGM_SYS_FIXTURE_ROOT") {
        return Ok(Some(root.into()));
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let source = root.join("fake_wsl.rs");
    let bin = root.join(format!("fake_wsl{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(
        &source,
        r#"
use std::{env, fs, process, thread, time::Duration};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let root = std::path::PathBuf::from(env::var_os("AGM_SYS_FIXTURE_ROOT").unwrap());
    if args[0] == "holder" {
        fs::write(root.join("holder"), process::id().to_string()).unwrap();
        thread::sleep(Duration::from_secs(30));
        return;
    }
    assert_eq!(args[0], "-d");
    assert_eq!(&args[2..5], ["--cd", "/tmp", "--exec"]);
    assert!(args[5].ends_with("timeout"));
    let login = args.iter().position(|s| s == "-lc").unwrap();
    assert!(args[login+1].contains("type -P"));
    let tools = &args[login+3..];
    match args[1].as_str() {
        #[cfg(target_os = "linux")]
        "Bash" => {
            use std::os::unix::process::CommandExt;
            // Run the real probe without sourcing the tester's login profile.
            let err = process::Command::new(&args[5])
                .args(&args[6..login]).arg("-c").args(&args[login+1..])
                .env_clear().env("HOME", "/tmp").env("PATH", root.join("bin"))
                .exec();
            panic!("{:?}", err);
        }
        "Offline" => {
            use std::io::Write;
            // A failing wsl.exe can print a UTF-16 diagnostic on stdout.
            std::io::stdout().write_all(&[0xff, 0xfe, b'X', 0]).unwrap();
            eprintln!("private diagnostic");
            process::exit(1)
        }
        "GuestTimeout" => process::exit(124),
        "Slow" => {
            fs::write(root.join("parent"), process::id().to_string()).unwrap();
            let mut holder = process::Command::new(env::current_exe().unwrap()).arg("holder").spawn().unwrap();
            holder.wait().unwrap();
            return;
        }
        "BadHome" => { println!("AGM_HOME\t../bad"); return; }
        "Snap" => assert_eq!(tools, ["agy", "codex"]),
        _ => assert_eq!(tools, ["codex"]),
    }
    println!("login banner\nAGM_HOME\t/home/dev");
    for tool in tools {
        if args[1] != "Missing" {
            println!("AGM_TOOL\t{tool}\t/usr/bin/{tool}");
        }
    }
}
"#,
    )?;
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    assert!(
        Command::new(compiler)
            .arg(source)
            .arg("-o")
            .arg(&bin)
            .status()?
            .success()
    );
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .env("AGM_SYS_FIXTURE_ROOT", root)
        .env("AGM_WSL_ROOT", root)
        .env("AGM_WSL_BIN", bin)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(None)
}

#[test]
fn local_only_needs_no_wsl() {
    assert!(check_accounts(&Config::builtin()).is_empty());
}

#[test]
fn diagnoses_accounts_independently() -> Result<()> {
    let Some(root) = fixture("diagnoses_accounts_independently")? else {
        return Ok(());
    };
    std::fs::create_dir_all(
        root.join("home/dev/snap/antigravity-cli/common/.gemini/antigravity-cli/brain"),
    )?;
    std::fs::create_dir_all(root.join("home/dev/.codex/sessions"))?;
    std::fs::create_dir_all(root.join("custom/logs"))?;
    let config: Config = toml::from_str(
        r#"
        [accounts.local]
        env = "windows"
        [accounts.a]
        env = "wsl"
        distro = "Offline"
        home = "/home/dev"
        tools = ["codex"]
        [accounts.b]
        env = "wsl"
        distro = "Missing"
        tools = ["codex"]
        [accounts.c]
        env = "wsl"
        distro = "Snap"
        tools = ["agy","codex"]
        [accounts.d]
        env = "wsl"
        distro = "Override"
        home = "/custom"
        codex_dir = "/custom/logs"
        tools = ["codex"]
        [accounts.e]
        env = "wsl"
        distro = "MissingRoot"
        codex_dir = "/absent"
        tools = ["codex"]
        [accounts.f]
        env = "wsl"
        distro = "BadHome"
        tools = ["codex"]
        [accounts.g]
        env = "wsl"
        distro = "GuestTimeout"
        tools = ["codex"]
    "#,
    )?;
    let checks = check_accounts(&config);
    assert_eq!(checks.len(), 7, "{checks:?}");
    let json = serde_json::to_value(&checks)?;
    assert_eq!(json[0]["account"], "a");
    assert_eq!(json[0]["distro"], "Offline");
    assert!(!json.to_string().contains("private diagnostic"));
    assert!(checks[0].warnings.join(" ").contains("distro"));
    assert_eq!(checks[1].warnings.len(), 1, "{checks:?}");
    assert!(checks[1].warnings[0].contains("codex"));
    assert!(checks[1].warnings[0].contains("PATH"));
    assert!(checks[2].warnings.is_empty(), "{checks:?}");
    assert_eq!(checks[2].home.as_deref(), Some("/home/dev"));
    assert_eq!(checks[2].tools["agy"], "/usr/bin/agy");
    assert!(checks[2].roots["agy"].starts_with(root.join("home/dev/snap")));
    assert!(checks[3].warnings.is_empty(), "{checks:?}");
    assert_eq!(checks[3].roots["codex"], root.join("custom/logs"));
    assert!(checks[4].warnings.join(" ").contains("UNC"));
    assert!(checks[5].warnings.join(" ").contains("HOME"));
    assert!(checks[6].warnings.join(" ").contains("login timeout"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn bash_probe_reads_only_enabled_tools() -> Result<()> {
    let Some(root) = fixture("bash_probe_reads_only_enabled_tools")? else {
        return Ok(());
    };
    std::fs::create_dir_all(root.join("tmp/.codex/sessions"))?;
    std::fs::create_dir_all(root.join("bin"))?;
    std::os::unix::fs::symlink("/bin/false", root.join("bin/codex"))?;
    let config: Config = toml::from_str(
        r#"
        [accounts.linux]
        env = "wsl"
        distro = "Bash"
        tools = ["codex", "claude"]
    "#,
    )?;
    let checks = check_accounts(&config);
    assert_eq!(checks[0].home.as_deref(), Some("/tmp"), "{checks:?}");
    assert_eq!(
        checks[0].tools["codex"],
        root.join("bin/codex").to_string_lossy()
    );
    assert_eq!(checks[0].warnings, ["claude missing from WSL login PATH"]);
    Ok(())
}

#[test]
fn host_timeout_cleans_up_wrapper_and_descendant() -> Result<()> {
    let Some(root) = fixture("host_timeout_cleans_up_wrapper_and_descendant")? else {
        return Ok(());
    };
    let config: Config = toml::from_str(
        r#"
        [accounts.slow]
        env = "wsl"
        distro = "Slow"
        tools = ["codex"]
    "#,
    )?;
    let start = Instant::now();
    let checks = check_accounts(&config);
    assert!(start.elapsed() < Duration::from_secs(12));
    assert!(
        checks[0].warnings.join(" ").contains("timeout"),
        "{checks:?}"
    );
    for file in ["parent", "holder"] {
        let pid: u32 = std::fs::read_to_string(root.join(file))?.parse()?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while agmag::proc::snapshot().iter().any(|node| node.pid == pid) {
            assert!(Instant::now() < deadline, "{file} {pid} survived");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

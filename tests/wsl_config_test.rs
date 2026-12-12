use std::path::PathBuf;

use agmag::config::{AccountEnv, Config, DEFAULT_ACCOUNT};
use agmag::wsl;

fn load(text: &str) -> anyhow::Result<Config> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.toml");
    std::fs::write(&path, text).unwrap();
    Config::load(&path)
}

#[test]
fn accounts_parse_windows_and_wsl() {
    let cfg = load(
        r#"
[accounts.work]
env = "windows"
label = "Work laptop"

[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"
home = "/home/sundayyyy"
"#,
    )
    .unwrap();
    assert_eq!(cfg.accounts.len(), 2);
    let work = &cfg.accounts["work"];
    assert_eq!(work.env, AccountEnv::Windows);
    assert_eq!(work.label.as_deref(), Some("Work laptop"));
    let wsl = &cfg.accounts["wsl"];
    assert_eq!(wsl.env, AccountEnv::Wsl);
    assert_eq!(wsl.distro.as_deref(), Some("Ubuntu-D"));
    assert_eq!(wsl.home.as_deref(), Some("/home/sundayyyy"));
    assert_eq!(wsl.tools, ["agy", "codex", "claude", "opencode"]);
}

#[test]
fn effective_accounts_adds_implicit_win() {
    let cfg = load("[accounts.wsl]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\n").unwrap();
    let accounts = cfg.effective_accounts();
    assert_eq!(accounts.len(), 2);
    let win = &accounts[DEFAULT_ACCOUNT];
    assert_eq!(win.env, AccountEnv::Windows);
    assert_eq!(win.distro, None);
    assert_eq!(win.tools, ["agy", "codex", "claude", "opencode"]);
}

#[test]
fn effective_accounts_keeps_explicit_win() {
    let cfg = load("[accounts.win]\nenv = \"windows\"\nlabel = \"Local\"\n").unwrap();
    let accounts = cfg.effective_accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[DEFAULT_ACCOUNT].label.as_deref(), Some("Local"));
}

#[test]
fn invalid_account_names_rejected() {
    for name in [
        "Bad",
        "a:b",
        "a@b",
        "",
        "A1",
        "-lead",
        "a_b",
        &"a".repeat(33),
    ] {
        let text = format!("[accounts.\"{name}\"]\nenv = \"windows\"\n");
        let err = load(&text).expect_err(name);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [accounts]"), "{name:?}: {msg}");
    }
    assert!(load("[accounts.ok]\nenv = \"windows\"\n").is_ok());
}

#[test]
fn account_environment_rules_rejected() {
    for (text, needle) in [
        ("[accounts.w]\nenv = \"wsl\"\n", "distro is required"),
        (
            "[accounts.w]\nenv = \"windows\"\ndistro = \"Ubuntu-D\"\n",
            "must not be set",
        ),
        (
            "[accounts.w]\nenv = \"wsl\"\ndistro = \"Ubuntu D\"\n",
            "unsafe characters",
        ),
        (
            "[accounts.w]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\nhome = \"home/user\"\n",
            "home",
        ),
        (
            "[accounts.w]\nenv = \"wsl\"\ndistro = \"Ubuntu-D\"\nhome = \"/home/../root\"\n",
            "home",
        ),
        (
            "[accounts.w]\nenv = \"windows\"\ntools = [\"agy\", \"bogus\"]\n",
            "unknown tool",
        ),
        (
            "[accounts.w]\nenv = \"windows\"\ntools = [\"agy\", \"agy\"]\n",
            "duplicate tool",
        ),
        (
            "[accounts.w]\nenv = \"windows\"\ntools = []\n",
            "must not be empty",
        ),
        (
            "[accounts.w]\nenv = \"windows\"\nbogus = 1\n",
            "unknown field",
        ),
    ] {
        let err = load(text).expect_err(text);
        let msg = format!("{err:#}");
        assert!(msg.contains(needle), "{text}: {msg}");
    }
}

#[test]
fn template_account_validation() {
    let cfg = load(
        r#"
[accounts.wsl]
env = "wsl"
distro = "Ubuntu-D"

[templates.mid]
provider = "codex"
account = "wsl"
"#,
    )
    .unwrap();
    assert_eq!(cfg.templates["mid"].account.as_deref(), Some("wsl"));
    assert!(load("[templates.mid]\naccount = \"win\"\n").is_ok());

    for (account, needle) in [
        ("Bad", "not a valid account name"),
        ("ghost", "not declared"),
    ] {
        let text = format!("[templates.mid]\naccount = \"{account}\"\n");
        let err = load(&text).expect_err(account);
        let msg = format!("{err:#}");
        assert!(msg.contains("Invalid [templates]"), "{account}: {msg}");
        assert!(msg.contains(needle), "{account}: {msg}");
    }
}

#[test]
fn provider_names_per_account() {
    assert_eq!(Config::provider_for_account("codex", "win"), "codex");
    assert_eq!(Config::provider_for_account("codex", "wsl"), "codex@wsl");
    assert_eq!(Config::provider_for_account("agy", "home"), "agy@home");
    for (base, account) in [("codex", "win"), ("codex", "wsl"), ("agy", "home")] {
        let provider = Config::provider_for_account(base, account);
        assert_eq!(Config::split_account_provider(&provider), (base, account));
    }
    assert_eq!(Config::split_account_provider("codex"), ("codex", "win"));
    assert_eq!(Config::split_account_provider("@wsl"), ("@wsl", "win"));
    assert_eq!(Config::split_account_provider("codex@"), ("codex@", "win"));
}

#[test]
fn win_to_wsl_path_maps_drives_and_wsl_shares() {
    for path in [
        r"D:\Project\agmag",
        "D:/Project/agmag",
        r"D:\Project\agmag\",
        r"\\?\D:\Project\agmag",
    ] {
        assert_eq!(
            wsl::win_to_wsl_path(path).as_deref(),
            Some("/mnt/d/Project/agmag"),
            "{path}"
        );
    }
    assert_eq!(wsl::win_to_wsl_path(r"D:\").as_deref(), Some("/mnt/d"));
    assert_eq!(wsl::win_to_wsl_path("C:").as_deref(), Some("/mnt/c"));
    for share in [
        r"\\wsl.localhost\Ubuntu-D\home\user",
        r"\\wsl$\Ubuntu-D\home\user",
        r"\\?\UNC\wsl.localhost\Ubuntu-D\home\user",
        r"\\?\UNC\wsl$\Ubuntu-D\home\user",
    ] {
        assert_eq!(
            wsl::win_to_wsl_path(share).as_deref(),
            Some("/home/user"),
            "{share}"
        );
    }
    for (path, expected) in [
        ("/mnt/d/x/", "/mnt/d/x"),
        ("/home/user", "/home/user"),
        ("/", "/"),
    ] {
        assert_eq!(
            wsl::win_to_wsl_path(path).as_deref(),
            Some(expected),
            "{path}"
        );
    }
    for bad in ["", "relative/path", r"D:relative", r"\\server\share"] {
        assert_eq!(wsl::win_to_wsl_path(bad), None, "{bad}");
    }
}

#[test]
fn wsl_to_win_path_maps_mnt_and_unc() {
    assert_eq!(
        wsl::wsl_to_win_path("Ubuntu-D", "/mnt/d").as_deref(),
        Some(r"D:\")
    );
    assert_eq!(
        wsl::wsl_to_win_path("Ubuntu-D", "/mnt/d/Project/agmag").as_deref(),
        Some(r"D:\Project\agmag")
    );
    assert_eq!(
        wsl::wsl_to_win_path("Ubuntu-D", "/home/user/.codex").as_deref(),
        Some(r"\\wsl.localhost\Ubuntu-D\home\user\.codex")
    );
    assert_eq!(
        wsl::wsl_to_win_path("Ubuntu-D", "/").as_deref(),
        Some(r"\\wsl.localhost\Ubuntu-D\")
    );
    for bad in ["relative", "/home/../x", "/home/\u{7}x"] {
        assert_eq!(wsl::wsl_to_win_path("Ubuntu-D", bad), None, "{bad:?}");
    }
    for distro in ["", "Ubuntu D"] {
        assert_eq!(
            wsl::wsl_to_win_path(distro, "/home/user"),
            None,
            "{distro:?}"
        );
    }
}

#[test]
fn shell_quote_escapes_single_quotes() {
    assert_eq!(wsl::shell_single_quote("plain"), "'plain'");
    assert_eq!(wsl::shell_single_quote("it's"), r"'it'\''s'");
    assert_eq!(wsl::shell_single_quote(""), "''");
}

#[test]
fn timeout_argv_and_command_shape() {
    assert_eq!(
        wsl::build_wsl_timeout_argv("Ubuntu-D", "/tmp", 20, "agy --print /usage"),
        [
            "-d",
            "Ubuntu-D",
            "--cd",
            "/tmp",
            "--",
            "bash",
            "-lc",
            "timeout 20 agy --print /usage",
        ]
    );
    let command = wsl::build_wsl_command("Ubuntu-D", Some("/tmp"), "echo hi");
    let args: Vec<&str> = command
        .get_args()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        args,
        [
            "-d", "Ubuntu-D", "--cd", "/tmp", "--", "bash", "-lc", "echo hi"
        ]
    );
}

#[test]
fn agy_root_prefers_standard_then_snap() {
    let tmp = tempfile::tempdir().unwrap();
    let home = "/home/user";
    let unc = |_: &str, path: &str| wsl::unc_path_under(tmp.path(), path);
    let standard = tmp.path().join("home/user/.gemini/antigravity-cli");
    let snap = tmp
        .path()
        .join("home/user/snap/antigravity-cli/common/.gemini/antigravity-cli");

    assert_eq!(
        wsl::resolve_wsl_agy_root_with("Ubuntu-D", home, None, unc),
        Some(standard.clone())
    );

    std::fs::create_dir_all(&snap).unwrap();
    assert_eq!(
        wsl::resolve_wsl_agy_root_with("Ubuntu-D", home, None, unc),
        Some(snap)
    );

    std::fs::create_dir_all(&standard).unwrap();
    assert_eq!(
        wsl::resolve_wsl_agy_root_with("Ubuntu-D", home, None, unc),
        Some(standard)
    );
}

#[test]
fn agy_root_override_and_unc_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let unc = |_: &str, path: &str| wsl::unc_path_under(tmp.path(), path);
    assert_eq!(
        wsl::resolve_wsl_agy_root_with("Ubuntu-D", "/home/user", Some("/custom/agy"), unc),
        Some(tmp.path().join("custom/agy"))
    );
    assert_eq!(
        wsl::resolve_wsl_agy_root_with("Ubuntu-D", "/home/user", Some(r"D:\agy"), unc),
        Some(PathBuf::from(r"D:\agy"))
    );
    assert_eq!(
        wsl::unc_path_under(tmp.path(), "/home/user/.codex"),
        Some(tmp.path().join("home/user/.codex"))
    );
    for bad in ["relative", "/home/../x", "/home/\u{0}x"] {
        assert_eq!(wsl::unc_path_under(tmp.path(), bad), None, "{bad:?}");
    }
}

use agmag::workflow::receipt::config_hash;

#[test]
fn config_hash_matches_fnv1a_over_pairs_sorted_by_path_and_content() {
    let files = [
        ("ruff.toml", "line-length = 88\n"),
        ("Cargo.toml", "z\0extra"),
        ("Cargo.toml", "a"),
    ];
    let bytes = b"\x0a\0\0\0\0\0\0\0Cargo.toml\x01\0\0\0\0\0\0\0a\x0a\0\0\0\0\0\0\0Cargo.toml\x07\0\0\0\0\0\0\0z\0extra\x09\0\0\0\0\0\0\0ruff.toml\x11\0\0\0\0\0\0\0line-length = 88\n";
    let mut expected = 14_695_981_039_346_656_037u64;
    for &byte in bytes {
        expected ^= u64::from(byte);
        expected = expected.wrapping_mul(1_099_511_628_211);
    }
    assert_eq!(config_hash(files), format!("{expected:016x}"));
}

#[test]
fn config_hash_framing_distinguishes_nul_in_content() {
    assert_ne!(
        config_hash([("eslint.config.a", "b\0c")]),
        config_hash([("eslint.config.a\0b", "c")])
    );
}

#[test]
fn config_hash_is_sorted_and_changes_with_config_content_or_path() {
    let files = [
        ("src/main.rs", "ignored"),
        ("Cargo.toml", "[package]\nname = 'a'\n"),
        (".github/workflows/ci.yml", "jobs: {}"),
        ("nested/tsconfig.build.json", "{}"),
    ];
    let hash = config_hash(files);
    assert_eq!(hash, config_hash(files.into_iter().rev()));
    assert_ne!(
        hash,
        config_hash([("Cargo.toml", "[package]\nname = 'b'\n")])
    );
    assert_ne!(
        config_hash([("ruff.toml", "x")]),
        config_hash([(".ruff.toml", "x")])
    );
    assert_eq!(
        config_hash([("src/main.rs", "ignored")]),
        "cbf29ce484222325"
    );
    assert_eq!(
        hash,
        config_hash(files.into_iter().filter(|(p, _)| *p != "src/main.rs"))
    );
}

#[test]
fn config_hash_covers_all_guard_configs_but_not_unrelated_files() {
    for path in [
        "eslint.config.js",
        ".eslintrc",
        ".eslintrc.json",
        "nested/eslint.config.mjs",
        "tsconfig.json",
        "tsconfig.build.json",
        "ruff.toml",
        ".ruff.toml",
        "clippy.toml",
        ".clippy.toml",
        "rustfmt.toml",
        ".rustfmt.toml",
        ".github/workflows/ci.yml",
        ".github/workflows/ci.yaml",
        "pyproject.toml",
        "Cargo.toml",
        "package.json",
        "nested/Cargo.toml",
        "mypy.ini",
        "pytest.ini",
        ".flake8",
        "setup.cfg",
        "tox.ini",
    ] {
        assert_ne!(
            config_hash([(path, "before")]),
            config_hash([(path, "after")]),
            "{path}"
        );
    }
    for path in [
        "src/main.rs",
        "Cargo.lock",
        ".github/workflows/nested/ci.yml",
    ] {
        assert_eq!(
            config_hash([(path, "before")]),
            "cbf29ce484222325",
            "{path}"
        );
    }
}

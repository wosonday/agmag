use agmag::workflow::receipt::config_hash;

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

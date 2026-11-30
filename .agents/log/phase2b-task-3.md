# Phase 2b Task 3

Added machine-health config (`Policy` spawn_max_ram_pct/spawn_warn_cpu_pct/spawn_cpu_samples/spawn_cpu_interval_ms/spawn_min_free_disk_gb: defaults 95/95/5/1000ms/None, validated; samples/interval clamped when sampling). `sysmon` gained `Health`, `average`, `health_verdict` (RAM/disk busy, CPU advisory-only) and `sample_health`. `agm sys --check [--samples N] [--json]` prints ok/warn/busy, exits 0 or 7; READMEs note exit 7.

Tests written first: average and verdict table (spike vs sustained, None-disabled, missing data), config default/round-trip/old-file/invalid values, CLI JSON shape with `--samples 1`. All 8 new tests pass; full suite green (49 test binaries).

Gates passed: `cargo fmt`, `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, `cargo test --offline`.

Note: the plan has no "Review focus" section or design-spec reference; only Global constraints and Task 3 were present.

use agmag::config::{Config, Policy};
use agmag::dashboard::{Section, parse_view, render_sys_report, render_view, snapshot};
use agmag::store::Store;
#[cfg(windows)]
use agmag::sysmon::volume_id;
use agmag::sysmon::{
    AgentLoad, CpuStats, DiskStats, LOAD_HIGH_PCT, LOAD_WARN_PCT, Load, MemStats, ProcInfo,
    SysStats, agent_of, attribute, average, health_verdict, human_bytes, load_level, load_verdict,
    merge_disks, pct,
};

const GB: u64 = 1024 * 1024 * 1024;

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn proc(
    pid: u32,
    parent: Option<u32>,
    start_s: u64,
    agent: Option<&'static str>,
    mem_gb: u64,
    cpu: f32,
) -> ProcInfo {
    ProcInfo {
        pid,
        parent,
        start_s,
        agent,
        memory_bytes: mem_gb * GB,
        cpu_percent: cpu,
    }
}

#[test]
fn classifies_agent_processes_by_name_path_and_npm_entry() {
    assert_eq!(
        agent_of("claude.exe", Some(r"C:\Users\u\.local\bin\claude.exe"), ""),
        Some("claude-code")
    );
    assert_eq!(
        agent_of(
            "claude.exe",
            Some(r"C:\Program Files\WindowsApps\Claude_6.6_x64\app\claude.exe"),
            ""
        ),
        Some("claude-app")
    );
    assert_eq!(
        agent_of(
            "Codex.exe",
            Some(r"C:\Program Files\WindowsApps\OpenAI.Codex\codex.exe"),
            ""
        ),
        Some("codex-app")
    );
    assert_eq!(
        agent_of("codex", Some("/usr/local/bin/codex"), ""),
        Some("codex")
    );
    assert_eq!(agent_of("opencode.exe", None, ""), Some("opencode"));
    assert_eq!(agent_of("agy.exe", None, ""), Some("agy"));
    assert_eq!(agent_of("Antigravity.exe", None, ""), Some("agy-app"));
    assert_eq!(
        agent_of(
            "Claude",
            Some("/Applications/Claude.app/Contents/MacOS/Claude"),
            ""
        ),
        Some("claude-app")
    );
    // npm installs: the agent is the JS entry point under node.
    assert_eq!(
        agent_of(
            "node.exe",
            None,
            r"node C:\npm\node_modules\@anthropic-ai\claude-code\cli.js"
        ),
        Some("claude-code")
    );
    assert_eq!(
        agent_of(
            "node",
            None,
            "node /usr/lib/node_modules/@openai/codex/bin/codex.js"
        ),
        Some("codex")
    );
    // Edge: an MCP server under node, or a lookalike name, is not an agent by itself.
    assert_eq!(
        agent_of(
            "node.exe",
            None,
            "node @modelcontextprotocol/server-filesystem"
        ),
        None
    );
    assert_eq!(agent_of("claude-helper.exe", None, ""), None);
    assert_eq!(agent_of("cargo.exe", None, ""), None);
}

#[test]
fn attributes_descendants_to_the_nearest_agent() {
    let procs = vec![
        proc(1, None, 0, None, 1, 50.0), // explorer: no agent
        proc(10, Some(1), 10, Some("claude-code"), 1, 100.0), // CEO session
        proc(11, Some(10), 11, None, 2, 200.0), // its cargo build
        proc(20, Some(10), 12, Some("opencode"), 1, 0.0), // worker spawned by the CEO
        proc(21, Some(20), 13, None, 1, 100.0), // worker's shell
    ];
    let loads = attribute(&procs, 4, true);
    assert_eq!(
        loads,
        vec![
            AgentLoad {
                agent: "claude-code".into(),
                processes: 2,
                memory_bytes: 3 * GB,
                cpu_percent: Some(75.0)
            },
            AgentLoad {
                agent: "opencode".into(),
                processes: 2,
                memory_bytes: 2 * GB,
                cpu_percent: Some(25.0)
            },
        ]
    );
}

#[test]
fn attribute_survives_pid_reuse_cycles_and_unready_cpu() {
    let procs = vec![
        // Parent pid 10 was reused by an agent that started *after* this orphan: not its real parent.
        proc(10, None, 500, Some("codex"), 1, 0.0),
        proc(11, Some(10), 100, None, 4, 0.0),
        // A parent loop (corrupt table) must terminate and attribute nothing.
        proc(30, Some(31), 1, None, 1, 0.0),
        proc(31, Some(30), 1, None, 1, 0.0),
        // A process that is its own parent.
        proc(40, Some(40), 1, None, 1, 0.0),
    ];
    let loads = attribute(&procs, 0, false);
    assert_eq!(
        loads,
        vec![AgentLoad {
            agent: "codex".into(),
            processes: 1,
            memory_bytes: GB,
            cpu_percent: None
        }]
    );
    assert!(attribute(&[], 8, true).is_empty());
}

#[test]
fn percentages_and_units() {
    assert_eq!(pct(1, 4), Some(25.0));
    assert_eq!(pct(5, 0), None, "unknown total must not read as 0%");
    assert_eq!(pct(9, 4), Some(100.0));
    assert_eq!(human_bytes(512), "512 B");
    assert_eq!(human_bytes(3 * 1024 * 1024), "3 MB");
    assert_eq!(human_bytes(31 * GB + GB / 2), "31.5 GB");
    assert_eq!(human_bytes(2 * 1024 * GB), "2.0 TB");
    let d = DiskStats::new("C:\\", "NTFS", 100 * GB, 25 * GB, false);
    assert_eq!(
        (d.label(), d.used_bytes(), d.used_percent),
        ("C:".to_string(), 75 * GB, Some(75.0))
    );
    assert_eq!(DiskStats::new("/", "ext4", 0, 0, false).label(), "/");
}

#[test]
fn merge_disks_uses_volume_identity() {
    // Two disks with identical fs/size/free but different volume ids: must stay separate.
    let merged = merge_disks(vec![
        DiskStats::new("G:\\", "FAT32", 474 * GB, 127 * GB, false).with_volume_id("vol-g"),
        DiskStats::new("H:\\", "FAT32", 474 * GB, 127 * GB, false).with_volume_id("vol-h"),
    ]);
    let mounts: Vec<&str> = merged.iter().map(|d| d.mount.as_str()).collect();
    assert_eq!(mounts, ["G:\\", "H:\\"]);
    assert!(merged.iter().all(|d| d.also_mounted_at.is_empty()));

    // Different mounts, same volume id: merged into one row (mount-sorted), also_mounted_at correct.
    let merged = merge_disks(vec![
        DiskStats::new("H:\\", "FAT32", 474 * GB, 127 * GB, false).with_volume_id("vol-shared"),
        DiskStats::new("G:\\", "FAT32", 474 * GB, 127 * GB, false).with_volume_id("vol-shared"),
    ]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].mount, "G:\\");
    assert_eq!(merged[0].also_mounted_at, vec!["H:\\"]);

    // Both volume_id None and identical stats: must NOT merge.
    let merged = merge_disks(vec![
        DiskStats::new("G:\\", "FAT32", 474 * GB, 127 * GB, false),
        DiskStats::new("H:\\", "FAT32", 474 * GB, 127 * GB, false),
    ]);
    assert_eq!(merged.len(), 2);

    // Same mount listed twice: one row. Empty list: empty.
    let merged = merge_disks(vec![
        DiskStats::new("C:\\", "NTFS", 474 * GB, 134 * GB, false).with_volume_id("vol-c"),
        DiskStats::new("C:\\", "NTFS", 474 * GB, 134 * GB, false).with_volume_id("vol-c"),
    ]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].mount, "C:\\");
    assert!(merged[0].also_mounted_at.is_empty());
    assert!(merge_disks(Vec::new()).is_empty());
}

#[cfg(windows)]
#[test]
fn volume_id_reads_windows_guid_path() {
    let id = volume_id("C:\\");
    let s = id.expect("C:\\ should have a volume id");
    assert!(s.starts_with(r"\\?\Volume{"), "got: {s}");

    // Non-existent mount / garbage path should return None, not panic.
    assert!(volume_id("not-a-mount").is_none());

    // The API needs a trailing backslash; a mount given without one resolves to the same volume.
    assert_eq!(volume_id("C:"), Some(s));
}

#[test]
fn volume_id_never_reaches_json() {
    let mut s = sample_stats();
    s.disks = s
        .disks
        .into_iter()
        .map(|d| d.with_volume_id("vol-secret"))
        .collect();
    let json = serde_json::to_string(&s).unwrap();
    assert!(!json.contains("volume_id"), "{json}");
    assert!(!json.contains("vol-secret"), "{json}");
}

fn sample_stats() -> SysStats {
    let mut c = DiskStats::new("C:\\", "NTFS", 476 * GB, 136 * GB, false);
    c.read_bytes_per_s = Some(2.0 * 1024.0 * 1024.0);
    c.write_bytes_per_s = Some(0.0);
    c.also_mounted_at = vec!["K:\\".into()];
    SysStats {
        memory: Some(MemStats::new(32 * GB, 29 * GB, 8 * GB, GB)),
        cpu: Some(CpuStats {
            usage_percent: 23.0,
            logical_cores: 4,
            per_core_percent: vec![3.0, 97.0, 45.0, 70.0],
        }),
        disks: vec![c, DiskStats::new("E:\\", "FAT32", 64 * GB, 60 * GB, true)],
        agents: vec![AgentLoad {
            agent: "claude-code".into(),
            processes: 35,
            memory_bytes: 3 * GB,
            cpu_percent: Some(4.6),
        }],
    }
}

#[test]
fn fullest_disk_ignores_removable_drives() {
    let s = sample_stats();
    assert_eq!(s.fullest_disk().map(|d| d.mount.as_str()), Some("C:\\"));
    assert!(SysStats::default().fullest_disk().is_none());
}

#[test]
fn tui_shows_system_summary_in_header_and_system_section() -> anyhow::Result<()> {
    let store = Store::open_in_memory()?;
    let mut s = snapshot(&store, &Config::builtin(), 1_000_000)?;
    assert!(s.system.is_none(), "the database has no system readings");
    let plain = strip_ansi(&render_view(&s, 120, &[Section::System], None));
    assert!(
        !plain.contains("cpu "),
        "no header summary when nothing was measured"
    );
    assert!(plain.contains("system metrics unavailable"));

    s.system = Some(sample_stats());
    let raw = render_view(&s, 120, &[Section::System], None);
    let plain = strip_ansi(&raw);
    // Header: CPU, RAM (91% → red) and the fullest fixed disk.
    assert!(plain.contains("cpu 23% ram 91% C: 71%"), "{plain}");
    assert!(raw.contains("\x1b[91m91%"), "RAM above 85% must be red");
    for needle in [
        "SYSTEM",
        "● HIGH LOAD  cpu 23% · ram 91%  → hold off spawning new workers",
        "▣ CPU",
        "4 cores · busiest #1 97% · 1 idle",
        "┊ cores  ▁█▄▆",
        "▤ RAM",
        "29.0 GB / 32.0 GB",
        "↺ swap",
        "1.0 GB / 8.0 GB",
        "◫ C:",
        "136.0 GB free of 476.0 GB",
        "↓ 2 MB/s  ↑ 0 B/s",
        "(also K:)",
        "E:",
        "removable",
        "share of RAM",
        "● claude-code",
        "9%",
        "3.0 GB",
        "35",
        "4.6%",
        "Σ SUM",
        "9% of RAM",
    ] {
        assert!(plain.contains(needle), "missing {needle:?} in:\n{plain}");
    }
    // claude-code keeps its TERMINALS color (bright magenta) for the dot, name and RAM-share bar.
    assert!(
        raw.contains("\x1b[95m●"),
        "agent dot must use the agent's color"
    );

    // CPU not ready yet (first frame) and no agents: n/a, never a fake 0%.
    let mut early = sample_stats();
    early.cpu = None;
    early.agents.clear();
    s.system = Some(early);
    let plain = strip_ansi(&render_view(&s, 120, &[Section::System], None));
    assert!(plain.contains("cpu n/a"), "{plain}");
    assert!(plain.contains("(no agent processes running)"));
    // Narrow pane: every line stays within the width.
    s.system = Some(sample_stats());
    for line in strip_ansi(&render_view(&s, 40, &[Section::System], None)).lines() {
        assert!(
            unicode_width::UnicodeWidthStr::width(line) <= 39,
            "too wide: {line:?}"
        );
    }
    Ok(())
}

#[test]
fn sys_report_has_sections_verdicts_and_fits_width() {
    // Calm machine: green OK verdict and all three sections.
    let mut calm = sample_stats();
    calm.memory = Some(MemStats::new(32 * GB, 8 * GB, 0, 0));
    let raw = render_sys_report(&calm, 120);
    let plain = strip_ansi(&raw);
    for needle in [
        "◉ MACHINE",
        "◫ DISKS",
        "◆ AGENTS (each with its whole process tree)",
        "● OK",
        "room for more workers",
    ] {
        assert!(plain.contains(needle), "missing {needle:?} in:\n{plain}");
    }
    assert!(
        raw.contains("\x1b[1;92m● OK"),
        "OK verdict must be bold green"
    );
    // RAM-share bar has 1/8-cell steps: 5% is half a cell, 0% is empty, not a rounded-away blank.
    calm.agents = vec![
        AgentLoad {
            agent: "opencode".into(),
            processes: 9,
            memory_bytes: 32 * GB / 20,
            cpu_percent: Some(1.7),
        },
        AgentLoad {
            agent: "codex".into(),
            processes: 1,
            memory_bytes: 0,
            cpu_percent: Some(0.0),
        },
    ];
    let plain = strip_ansi(&render_sys_report(&calm, 120));
    assert!(plain.contains("● opencode     ▌░░░░░░░░░   5%"), "{plain}");
    assert!(plain.contains("● codex        ░░░░░░░░░░   0%"), "{plain}");
    assert!(!plain.contains("↺ swap"), "no swap row without swap");
    // `agm sys` shows every core as a grid under the CPU bar (TUI keeps the one-line spark instead).
    assert!(!plain.contains("┊ cores"), "{plain}");
    assert!(
        plain.contains(
            "           #0 ▎░░░░░░░   3%   #1 ███████▊  97%   #2 ███▋░░░░  45%   #3 █████▋░░  70%"
        ),
        "{plain}"
    );
    let narrow = strip_ansi(&render_sys_report(&calm, 40));
    let rows: Vec<&str> = narrow
        .lines()
        .filter(|l| l.trim_start().starts_with('#'))
        .collect();
    assert_eq!(
        rows.len(),
        4,
        "one core per row when only one fits:\n{narrow}"
    );

    // Busy (60–85%) is yellow; a fixed disk at 90%+ adds a red warning.
    let mut busy = sample_stats();
    busy.memory = Some(MemStats::new(32 * GB, 22 * GB, 0, 0));
    busy.disks = vec![DiskStats::new("/", "ext4", 100 * GB, 5 * GB, false)];
    let raw = render_sys_report(&busy, 120);
    let plain = strip_ansi(&raw);
    assert!(raw.contains("\x1b[1;93m● BUSY"), "{plain}");
    assert!(
        plain.contains("spawn new workers with care") && plain.contains("⚠ / nearly full"),
        "{plain}"
    );

    // Nothing measured yet: no fake figures.
    let unknown = SysStats::default();
    let plain = strip_ansi(&render_sys_report(&unknown, 120));
    assert!(
        plain.contains("○ UNKNOWN")
            && plain.contains("cpu n/a")
            && plain.contains("(no agent processes running)")
    );
    assert!(!plain.contains("◫ DISKS"), "no DISKS section without disks");

    for width in [60, 80] {
        for line in strip_ansi(&render_sys_report(&sample_stats(), width)).lines() {
            assert!(
                unicode_width::UnicodeWidthStr::width(line) < width,
                "too wide at {width}: {line:?}"
            );
        }
    }
}

#[test]
fn system_is_a_selectable_view() {
    assert_eq!(
        parse_view("system quota"),
        Ok(vec![Section::Quota, Section::System])
    );
    assert!(Section::names().contains("system"));
    assert!(!Section::DEFAULT.contains(&Section::System));
}

fn health_policy() -> Policy {
    Policy {
        spawn_max_ram_pct: Some(95.0),
        spawn_warn_cpu_pct: Some(95.0),
        spawn_cpu_samples: 5,
        spawn_cpu_interval_ms: 1000,
        spawn_min_free_disk_gb: Some(5.0),
        ..Policy::default()
    }
}

fn disk_with_free_gb(free_gb: u64) -> DiskStats {
    DiskStats::new("C:\\", "NTFS", 100 * GB, free_gb * GB, false)
}

#[test]
fn load_level_thresholds() {
    assert_eq!(LOAD_WARN_PCT, 60.0);
    assert_eq!(LOAD_HIGH_PCT, 85.0);
    assert_eq!(load_level(59.9), Load::Ok);
    assert_eq!(load_level(60.0), Load::Busy);
    assert_eq!(load_level(84.9), Load::Busy);
    assert_eq!(load_level(85.0), Load::High);
    assert_eq!(load_level(100.0), Load::High);
}

#[test]
fn load_verdict_uses_the_busiest() {
    assert_eq!(load_verdict(Some(10.0), Some(70.0)), Some(Load::Busy));
    assert_eq!(load_verdict(Some(90.0), None), Some(Load::High));
    assert_eq!(load_verdict(None, None), None);
}

#[test]
fn health_average_of_samples() {
    assert_eq!(average(&[]), None);
    assert_eq!(average(&[42.0]), Some(42.0));
    assert_eq!(average(&[90.0, 100.0, 110.0]), Some(100.0));

    // A single spike averaged over five samples must not trip the CPU warning,
    // while the same load sustained over all samples must.
    let spike = [40.0, 99.5, 40.0, 40.0, 40.0];
    let sustained = [97.4, 97.4, 97.4, 97.4, 97.4];
    let spike_avg = average(&spike).unwrap();
    let sustained_avg = average(&sustained).unwrap();
    assert!((spike_avg - 51.9).abs() < 1e-9, "{spike_avg}");
    assert!((sustained_avg - 97.4).abs() < 1e-9, "{sustained_avg}");
    let p = health_policy();
    assert!(
        health_verdict(Some(50.0), Some(spike_avg), &[], &p)
            .warnings
            .is_empty()
    );
    assert_eq!(
        health_verdict(Some(50.0), Some(sustained_avg), &[], &p).warnings,
        vec!["cpu avg 97.4% > 95% (5 samples)".to_string()]
    );
}

#[test]
fn health_verdict_table() {
    let p = health_policy();
    let full = [disk_with_free_gb(50)];

    let ok = health_verdict(Some(50.0), Some(60.0), &full, &p);
    assert!(!ok.is_busy());
    assert!(ok.busy.is_empty() && ok.warnings.is_empty());

    let ram = health_verdict(Some(96.1), Some(60.0), &full, &p);
    assert!(ram.is_busy());
    assert_eq!(ram.busy, vec!["ram 96.1% > 95%".to_string()]);
    assert!(ram.warnings.is_empty());

    // CPU is advisory: it never makes the machine busy.
    let cpu = health_verdict(Some(50.0), Some(97.4), &full, &p);
    assert!(!cpu.is_busy());
    assert_eq!(
        cpu.warnings,
        vec!["cpu avg 97.4% > 95% (5 samples)".to_string()]
    );

    let disk = health_verdict(Some(50.0), Some(60.0), &[disk_with_free_gb(3)], &p);
    assert!(disk.is_busy());
    assert_eq!(disk.busy, vec!["disk C: 3.0 GB free < 5 GB".to_string()]);

    // At the threshold nothing fires; missing readings never imply busy.
    let edge = health_verdict(Some(95.0), Some(95.0), &[disk_with_free_gb(5)], &p);
    assert!(!edge.is_busy());
    assert!(edge.warnings.is_empty());
    let missing = health_verdict(None, None, &[], &p);
    assert!(!missing.is_busy());
    assert!(missing.busy.is_empty() && missing.warnings.is_empty());
}

#[test]
fn health_verdict_none_disables_each_check() {
    let p = Policy {
        spawn_max_ram_pct: None,
        spawn_warn_cpu_pct: None,
        spawn_min_free_disk_gb: None,
        ..health_policy()
    };
    let v = health_verdict(Some(100.0), Some(100.0), &[disk_with_free_gb(0)], &p);
    assert!(!v.is_busy());
    assert!(v.busy.is_empty() && v.warnings.is_empty());
}

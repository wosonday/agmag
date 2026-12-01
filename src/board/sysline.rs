//! One-line machine summary for the top bar. No I/O.

use unicode_width::UnicodeWidthStr;

use super::topbar::{SysForm, SysWidths};
use crate::dashboard::sanitize_one_line;
use crate::sysmon::{Load, SysStats, load_level, load_verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysSpan {
    pub text: String,
    pub tone: Tone,
    pub bold: bool,
}

fn tone_for(pct: f64) -> Tone {
    match load_level(pct) {
        Load::High => Tone::Error,
        Load::Busy => Tone::Warn,
        Load::Ok => Tone::Ok,
    }
}

fn badge(verdict: Option<Load>, ascii: bool) -> SysSpan {
    let (text, tone) = match verdict {
        Some(Load::High) => (
            if ascii {
                "[HIGH LOAD]"
            } else {
                "● HIGH LOAD"
            },
            Tone::Error,
        ),
        Some(Load::Busy) => (if ascii { "[BUSY]" } else { "● BUSY" }, Tone::Warn),
        Some(Load::Ok) => (if ascii { "[OK]" } else { "● OK" }, Tone::Ok),
        None => (if ascii { "[..]" } else { "○ measuring…" }, Tone::Muted),
    };
    SysSpan {
        text: text.to_string(),
        tone,
        bold: true,
    }
}

/// `  label value`: the label stays muted, the value carries its load band.
fn figure(label: &str, value: Option<f64>) -> Vec<SysSpan> {
    let label = SysSpan {
        text: format!("  {label} "),
        tone: Tone::Muted,
        bold: false,
    };
    let value = match value {
        Some(pct) => SysSpan {
            text: format!("{pct:.0}%"),
            tone: tone_for(pct),
            bold: false,
        },
        None => SysSpan {
            text: "n/a".to_string(),
            tone: Tone::Muted,
            bold: false,
        },
    };
    vec![label, value]
}

/// The three forms of the one-line summary, from widest to narrowest.
pub fn sys_line(sys: Option<&SysStats>, form: SysForm, ascii: bool) -> Vec<SysSpan> {
    let Some(sys) = sys else {
        return vec![badge(None, ascii)];
    };
    let cpu = sys.cpu.as_ref().map(|c| c.usage_percent);
    let ram = sys.memory.as_ref().and_then(|m| m.used_percent);
    let mut spans = vec![badge(load_verdict(cpu, ram), ascii)];
    if form == SysForm::Badge {
        return spans;
    }
    spans.extend(figure("cpu", cpu));
    spans.extend(figure("ram", ram));
    if form == SysForm::Full
        && let Some(disk) = sys.fullest_disk()
    {
        spans.extend(figure(&sanitize_one_line(&disk.label()), disk.used_percent));
    }
    spans
}

pub fn spans_width(spans: &[SysSpan]) -> u16 {
    spans.iter().map(|s| s.text.width() as u16).sum()
}

/// Display widths of the three forms, used by the top-bar planner.
pub fn sys_widths(sys: Option<&SysStats>, ascii: bool) -> SysWidths {
    SysWidths {
        full: spans_width(&sys_line(sys, SysForm::Full, ascii)),
        no_disk: spans_width(&sys_line(sys, SysForm::NoDisk, ascii)),
        badge: spans_width(&sys_line(sys, SysForm::Badge, ascii)),
    }
}

#[cfg(test)]
mod tests {
    use super::{SysSpan, Tone, spans_width, sys_line, sys_widths};
    use crate::board::topbar::SysForm;
    use crate::sysmon::{CpuStats, DiskStats, MemStats, SysStats};

    fn stats(cpu: f64, ram_pct: u64, disk_pct: u64) -> SysStats {
        SysStats {
            cpu: Some(CpuStats {
                usage_percent: cpu,
                logical_cores: 4,
                per_core_percent: vec![cpu; 4],
            }),
            memory: Some(MemStats::new(100, ram_pct, 0, 0)),
            disks: vec![DiskStats::new("C:\\", "NTFS", 100, 100 - disk_pct, false)],
            agents: Vec::new(),
        }
    }

    fn concat(spans: &[SysSpan]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    fn tone_of(spans: &[SysSpan], text: &str) -> Tone {
        spans
            .iter()
            .find(|s| s.text == text)
            .unwrap_or_else(|| panic!("no span {text:?} in {spans:?}"))
            .tone
    }

    #[test]
    fn full_line_text() {
        // The design mockup shows `● OK` for ram 61%, but the shared verdict rule makes it BUSY.
        let spans = sys_line(Some(&stats(23.0, 61, 78)), SysForm::Full, false);
        assert_eq!(concat(&spans), "● BUSY  cpu 23%  ram 61%  C: 78%");
        assert_eq!(spans_width(&spans), 32);
        assert_eq!(tone_of(&spans, "● BUSY"), Tone::Warn);
        assert_eq!(tone_of(&spans, "23%"), Tone::Ok);
        assert_eq!(tone_of(&spans, "61%"), Tone::Warn);
        assert_eq!(tone_of(&spans, "78%"), Tone::Warn);
        assert!(spans.iter().any(|s| s.text == "● BUSY" && s.bold));
    }

    #[test]
    fn high_load_tones() {
        let spans = sys_line(Some(&stats(91.0, 61, 50)), SysForm::Full, false);
        assert_eq!(tone_of(&spans, "● HIGH LOAD"), Tone::Error);
        assert_eq!(tone_of(&spans, "91%"), Tone::Error);
        assert_eq!(tone_of(&spans, "61%"), Tone::Warn);
    }

    #[test]
    fn missing_values_are_na_muted() {
        let spans = sys_line(Some(&SysStats::default()), SysForm::Full, false);
        assert_eq!(concat(&spans), "○ measuring…  cpu n/a  ram n/a");
        assert_eq!(tone_of(&spans, "○ measuring…"), Tone::Muted);
        for span in spans.iter().filter(|s| s.text == "n/a") {
            assert_eq!(span.tone, Tone::Muted);
        }
    }

    #[test]
    fn no_stats_is_measuring() {
        for form in [SysForm::Full, SysForm::NoDisk, SysForm::Badge] {
            let spans = sys_line(None, form, false);
            assert_eq!(concat(&spans), "○ measuring…");
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].tone, Tone::Muted);
            assert!(spans[0].bold);
        }
    }

    #[test]
    fn ascii_badges() {
        for (cpu, badge, tone) in [
            (10.0, "[OK]", Tone::Ok),
            (70.0, "[BUSY]", Tone::Warn),
            (90.0, "[HIGH LOAD]", Tone::Error),
        ] {
            let spans = sys_line(Some(&stats(cpu, 10, 10)), SysForm::Badge, true);
            assert_eq!(concat(&spans), badge);
            assert_eq!(tone_of(&spans, badge), tone);
        }
        assert_eq!(concat(&sys_line(None, SysForm::Badge, true)), "[..]");
        assert_eq!(
            tone_of(
                &sys_line(Some(&SysStats::default()), SysForm::Badge, true),
                "[..]"
            ),
            Tone::Muted
        );
        assert_eq!(
            concat(&sys_line(Some(&stats(23.0, 61, 78)), SysForm::Full, true)),
            "[BUSY]  cpu 23%  ram 61%  C: 78%"
        );
    }

    #[test]
    fn widths_match_spans() {
        let sys = stats(23.0, 61, 78);
        for ascii in [false, true] {
            for sample in [None, Some(&sys)] {
                let w = sys_widths(sample, ascii);
                assert_eq!(w.full, spans_width(&sys_line(sample, SysForm::Full, ascii)));
                assert_eq!(
                    w.no_disk,
                    spans_width(&sys_line(sample, SysForm::NoDisk, ascii))
                );
                assert_eq!(
                    w.badge,
                    spans_width(&sys_line(sample, SysForm::Badge, ascii))
                );
                if sample.is_some() {
                    assert!(w.full > w.no_disk && w.no_disk > w.badge, "{w:?}");
                }
            }
        }
    }

    #[test]
    fn no_disk_and_badge_forms() {
        let sys = stats(23.0, 61, 78);
        assert_eq!(
            concat(&sys_line(Some(&sys), SysForm::NoDisk, false)),
            "● BUSY  cpu 23%  ram 61%"
        );
        let badge = sys_line(Some(&sys), SysForm::Badge, false);
        assert_eq!(concat(&badge), "● BUSY");
        assert_eq!(spans_width(&badge), 6);
    }
}

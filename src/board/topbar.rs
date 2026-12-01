//! View tabs and the pure layout of the one-row top bar.

use crate::dashboard::Section;

/// One tab of the full-screen app's top bar: today's Overview plus one per section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewTab {
    Overview,
    Section(Section),
}

impl ViewTab {
    pub const ALL: [ViewTab; 9] = [
        ViewTab::Overview,
        ViewTab::Section(Section::Quota),
        ViewTab::Section(Section::Usage),
        ViewTab::Section(Section::Terminals),
        ViewTab::Section(Section::Budgets),
        ViewTab::Section(Section::Inbox),
        ViewTab::Section(Section::System),
        ViewTab::Section(Section::Workflows),
        ViewTab::Section(Section::Messages),
    ];

    pub fn name(self) -> &'static str {
        match self {
            ViewTab::Overview => "overview",
            ViewTab::Section(section) => section.name(),
        }
    }

    pub fn label(self, set: LabelSet) -> &'static str {
        match set {
            LabelSet::Full => match self {
                ViewTab::Overview => "Overview",
                ViewTab::Section(Section::Quota) => "Quota",
                ViewTab::Section(Section::Usage) => "Usage",
                ViewTab::Section(Section::Terminals) => "Terminals",
                ViewTab::Section(Section::Budgets) => "Budgets",
                ViewTab::Section(Section::Inbox) => "Inbox",
                ViewTab::Section(Section::System) => "System",
                ViewTab::Section(Section::Workflows) => "Workflows",
                ViewTab::Section(Section::Messages) => "Messages",
            },
            LabelSet::Compact => match self {
                ViewTab::Overview => "Over",
                ViewTab::Section(Section::Quota) => "Quota",
                ViewTab::Section(Section::Usage) => "Usage",
                ViewTab::Section(Section::Terminals) => "Terms",
                ViewTab::Section(Section::Budgets) => "Budg",
                ViewTab::Section(Section::Inbox) => "Inbox",
                ViewTab::Section(Section::System) => "Sys",
                ViewTab::Section(Section::Workflows) => "Flows",
                ViewTab::Section(Section::Messages) => "Msgs",
            },
            LabelSet::Numbered => {
                const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
                DIGITS[self.index()]
            }
        }
    }

    pub fn index(self) -> usize {
        ViewTab::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or_default()
    }

    pub fn next(self) -> ViewTab {
        ViewTab::ALL[(self.index() + 1) % ViewTab::ALL.len()]
    }

    pub fn prev(self) -> ViewTab {
        ViewTab::ALL[(self.index() + ViewTab::ALL.len() - 1) % ViewTab::ALL.len()]
    }

    pub fn from_digit(c: char) -> Option<ViewTab> {
        match c {
            '1'..='9' => ViewTab::ALL.get(c as usize - '1' as usize).copied(),
            _ => None,
        }
    }

    /// Trim, then try a digit, an exact name, then a unique case-insensitive prefix.
    pub fn parse(arg: &str) -> Result<ViewTab, String> {
        let arg = arg.trim();
        if arg.is_empty() {
            return Err("usage: tab <name|prefix|digit>".to_string());
        }
        if let Some(tab) = ViewTab::from_digit(arg.chars().next().unwrap_or(' '))
            && arg.len() == 1
        {
            return Ok(tab);
        }
        let needle = arg.to_ascii_lowercase();
        if let Some(tab) = ViewTab::ALL.iter().find(|tab| tab.name() == needle) {
            return Ok(*tab);
        }
        let matches: Vec<ViewTab> = ViewTab::ALL
            .iter()
            .filter(|tab| tab.name().starts_with(&needle))
            .copied()
            .collect();
        if let [only] = matches.as_slice() {
            return Ok(*only);
        }
        Err(format!(
            "unknown tab '{arg}'; choose from {}",
            ViewTab::names()
        ))
    }

    pub fn names() -> String {
        ViewTab::ALL.map(ViewTab::name).join("|")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSet {
    Full,
    Compact,
    Numbered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SysForm {
    Full,
    NoDisk,
    Badge,
}

/// Display widths of each sys summary form (widest first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SysWidths {
    pub full: u16,
    pub no_disk: u16,
    pub badge: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabSlot {
    pub tab: ViewTab,
    pub x: u16,
    pub width: u16,
    /// The label without padding.
    pub text_label: &'static str,
}

/// A fully planned top bar: slots share their x/width with the hit map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopBar {
    pub labels: LabelSet,
    pub slots: Vec<TabSlot>,
    /// `(form, x)` of the right-aligned sys summary.
    pub sys: Option<(SysForm, u16)>,
}

pub fn slot_text(tab: ViewTab, set: LabelSet, active: bool, ascii: bool) -> String {
    if !active {
        return tab.label(set).to_string();
    }
    let base = match set {
        LabelSet::Numbered => format!(
            "{} {}",
            tab.label(LabelSet::Numbered),
            tab.label(LabelSet::Compact)
        ),
        _ => tab.label(set).to_string(),
    };
    if ascii {
        format!("[{base}]")
    } else {
        format!(" {base} ")
    }
}

/// Picks the widest label/sys combination that fits, degrading along the design ladder.
pub fn plan_top_bar(width: u16, active: ViewTab, ascii: bool, sys: SysWidths) -> TopBar {
    let ladder = [
        (LabelSet::Full, Some((SysForm::Full, sys.full))),
        (LabelSet::Full, Some((SysForm::NoDisk, sys.no_disk))),
        (LabelSet::Compact, Some((SysForm::Full, sys.full))),
        (LabelSet::Compact, Some((SysForm::NoDisk, sys.no_disk))),
        (LabelSet::Compact, Some((SysForm::Badge, sys.badge))),
        (LabelSet::Numbered, Some((SysForm::Badge, sys.badge))),
        (LabelSet::Numbered, None),
    ];
    for (labels, choice) in ladder {
        let mut slots = Vec::with_capacity(ViewTab::ALL.len());
        let mut x = 1u16;
        for tab in ViewTab::ALL {
            let slot_width = slot_text(tab, labels, tab == active, ascii).len() as u16;
            slots.push(TabSlot {
                tab,
                x,
                width: slot_width,
                text_label: tab.label(labels),
            });
            x = x.saturating_add(slot_width).saturating_add(1);
        }
        let last_end = slots.last().map(|slot| slot.x + slot.width).unwrap_or(0);
        match choice {
            Some((form, sys_width)) => {
                // One trailing space after the summary.
                let sys_x = width.saturating_sub(1).saturating_sub(sys_width);
                if sys_x >= last_end.saturating_add(2) {
                    return TopBar {
                        labels,
                        slots,
                        sys: Some((form, sys_x)),
                    };
                }
            }
            None => {
                let kept: Vec<TabSlot> = slots
                    .into_iter()
                    .take_while(|slot| slot.x + slot.width <= width)
                    .collect();
                return TopBar {
                    labels,
                    slots: kept,
                    sys: None,
                };
            }
        }
    }
    // The last rung always returns.
    TopBar {
        labels: LabelSet::Numbered,
        slots: Vec::new(),
        sys: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::Section;

    #[test]
    fn all_has_nine_tabs_in_order() {
        assert_eq!(
            ViewTab::ALL,
            [
                ViewTab::Overview,
                ViewTab::Section(Section::Quota),
                ViewTab::Section(Section::Usage),
                ViewTab::Section(Section::Terminals),
                ViewTab::Section(Section::Budgets),
                ViewTab::Section(Section::Inbox),
                ViewTab::Section(Section::System),
                ViewTab::Section(Section::Workflows),
                ViewTab::Section(Section::Messages),
            ]
        );
        for (i, tab) in ViewTab::ALL.into_iter().enumerate() {
            assert_eq!(tab.index(), i);
        }
    }

    #[test]
    fn next_prev_wrap() {
        assert_eq!(
            ViewTab::Overview.prev(),
            ViewTab::Section(Section::Messages)
        );
        assert_eq!(
            ViewTab::Section(Section::Messages).next(),
            ViewTab::Overview
        );
        assert_eq!(ViewTab::Overview.next(), ViewTab::Section(Section::Quota));
        assert_eq!(
            ViewTab::Section(Section::Terminals).next(),
            ViewTab::Section(Section::Budgets)
        );
        assert_eq!(
            ViewTab::Section(Section::Terminals).prev(),
            ViewTab::Section(Section::Usage)
        );
    }

    #[test]
    fn from_digit() {
        assert_eq!(ViewTab::from_digit('1'), Some(ViewTab::Overview));
        assert_eq!(
            ViewTab::from_digit('4'),
            Some(ViewTab::Section(Section::Terminals))
        );
        assert_eq!(
            ViewTab::from_digit('9'),
            Some(ViewTab::Section(Section::Messages))
        );
        assert_eq!(ViewTab::from_digit('0'), None);
        assert_eq!(ViewTab::from_digit('a'), None);
    }

    #[test]
    fn parse_names_prefixes_digits() {
        let terminals = ViewTab::Section(Section::Terminals);
        assert_eq!(ViewTab::parse("terminals"), Ok(terminals));
        assert_eq!(ViewTab::parse("T"), Ok(terminals));
        assert_eq!(
            ViewTab::parse("w"),
            Ok(ViewTab::Section(Section::Workflows))
        );
        assert_eq!(ViewTab::parse("4"), Ok(terminals));
        assert_eq!(
            ViewTab::parse(" Inbox "),
            Ok(ViewTab::Section(Section::Inbox))
        );

        let empty = ViewTab::parse("").unwrap_err();
        assert!(empty.contains("usage: tab"), "{empty}");
        let bad = ViewTab::parse("x").unwrap_err();
        assert!(bad.contains("unknown tab"), "{bad}");
        assert!(bad.contains(&ViewTab::names()), "{bad}");
        assert_eq!(
            ViewTab::names(),
            "overview|quota|usage|terminals|budgets|inbox|system|workflows|messages"
        );
    }

    #[test]
    fn plan_110_full_everything() {
        let bar = plan_top_bar(
            110,
            ViewTab::Overview,
            false,
            SysWidths {
                full: 30,
                no_disk: 22,
                badge: 4,
            },
        );
        assert_eq!(bar.labels, LabelSet::Full);
        assert_eq!(bar.sys, Some((SysForm::Full, 79)));
        assert_eq!(bar.slots.len(), 9);
        assert_eq!(bar.slots[0].x, 1);
        assert_eq!(bar.slots[0].width, 10);
        assert_eq!(bar.slots[8].x + bar.slots[8].width, 73);
    }

    #[test]
    fn plan_110_high_load_drops_disk() {
        let bar = plan_top_bar(
            110,
            ViewTab::Overview,
            false,
            SysWidths {
                full: 40,
                no_disk: 31,
                badge: 11,
            },
        );
        assert_eq!(bar.labels, LabelSet::Full);
        assert_eq!(bar.sys.map(|(form, _)| form), Some(SysForm::NoDisk));
    }

    #[test]
    fn plan_80_compact_no_disk() {
        let bar = plan_top_bar(
            80,
            ViewTab::Overview,
            false,
            SysWidths {
                full: 30,
                no_disk: 22,
                badge: 4,
            },
        );
        assert_eq!(bar.labels, LabelSet::Compact);
        assert_eq!(bar.sys.map(|(form, _)| form), Some(SysForm::NoDisk));
        assert_eq!(bar.sys.map(|(_, x)| x), Some(57));
    }

    #[test]
    fn plan_40_numbered_badge() {
        let active = ViewTab::Section(Section::Terminals);
        let bar = plan_top_bar(
            40,
            active,
            false,
            SysWidths {
                full: 30,
                no_disk: 22,
                badge: 4,
            },
        );
        assert_eq!(bar.labels, LabelSet::Numbered);
        assert_eq!(bar.sys.map(|(form, _)| form), Some(SysForm::Badge));
        assert_eq!(
            slot_text(active, LabelSet::Numbered, true, false),
            " 4 Terms "
        );
    }

    #[test]
    fn plan_never_overlaps() {
        let sys_sets = [
            SysWidths {
                full: 30,
                no_disk: 22,
                badge: 4,
            },
            SysWidths {
                full: 40,
                no_disk: 31,
                badge: 11,
            },
        ];
        for width in 1..=200u16 {
            for active in ViewTab::ALL {
                for sys in sys_sets {
                    let bar = plan_top_bar(width, active, false, sys);
                    for pair in bar.slots.windows(2) {
                        assert!(
                            pair[0].x + pair[0].width <= pair[1].x,
                            "overlap at width {width}, active {active:?}, sys {sys:?}"
                        );
                    }
                    for slot in &bar.slots {
                        assert!(
                            slot.x + slot.width <= width,
                            "slot past right edge at width {width}, active {active:?}, sys {sys:?}"
                        );
                    }
                    if let Some((_, sys_x)) = bar.sys {
                        let last_end = bar.slots.last().map(|s| s.x + s.width).unwrap_or(0);
                        assert!(
                            sys_x >= last_end + 2,
                            "sys too close at width {width}, active {active:?}, sys {sys:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ascii_active_slot_uses_brackets() {
        assert_eq!(
            slot_text(ViewTab::Overview, LabelSet::Full, true, true),
            "[Overview]"
        );
    }

    #[test]
    fn mockups_match_the_design() {
        // The three tab rows in the design §Top bar layout (110/80/40 columns):
        //  " [Overview] Quota Usage Terminals Budgets Inbox System Workflows Messages      ● OK  cpu 23%  ram 61%  C: 78%"
        //  " [Over] Quota Usage Terms Budg Inbox Sys Flows Msgs      ● OK  cpu 23%  ram 61%"
        //  " 1 2 3 [4 Terms] 5 6 7 8 9         ● OK"
        let cases = [
            (
                110,
                ViewTab::Overview,
                " [Overview] Quota Usage Terminals Budgets Inbox System Workflows Messages",
            ),
            (
                80,
                ViewTab::Overview,
                " [Over] Quota Usage Terms Budg Inbox Sys Flows Msgs",
            ),
            (
                40,
                ViewTab::Section(Section::Terminals),
                " 1 2 3 [4 Terms] 5 6 7 8 9",
            ),
        ];
        let sys = SysWidths {
            full: 30,
            no_disk: 22,
            badge: 4,
        };
        for (width, active, expected) in cases {
            let bar = plan_top_bar(width, active, true, sys);
            let joined = format!(
                " {}",
                bar.slots
                    .iter()
                    .map(|slot| slot_text(slot.tab, bar.labels, slot.tab == active, true))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            assert_eq!(joined, expected, "mockup at width {width}");
        }
    }
}

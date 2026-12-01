//! View tabs and the pure layout of the one-row top bar.

use unicode_width::UnicodeWidthStr;

use super::global::is_plain_shell;
use crate::actions::kind_to_english;
use crate::dashboard::{Section, Snapshot};
use crate::workflow::ACTIVE_STATES;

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
pub enum TabForm {
    FullHints,
    Full,
    CompactHints,
    Compact,
    Icons,
    Numbered,
}

impl TabForm {
    fn gap(self) -> u16 {
        match self {
            Self::FullHints | Self::Full | Self::CompactHints => 2,
            Self::Compact | Self::Icons | Self::Numbered => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabCounts {
    pub terminals: u16,
    pub inbox: u16,
    pub inbox_urgent: bool,
    pub workflows: u16,
}

impl TabCounts {
    pub fn from_snapshot(snapshot: Option<&Snapshot>) -> Self {
        let Some(snap) = snapshot else {
            return Self::default();
        };
        let mut counts = Self {
            // The snapshot only loads live terminals, including plain shells.
            terminals: u16::try_from(snap.terminals.iter().filter(|t| !is_plain_shell(t)).count())
                .unwrap_or(u16::MAX),
            workflows: u16::try_from(
                snap.workflows
                    .iter()
                    .filter(|run| ACTIVE_STATES.contains(&run.state.as_str()))
                    .count(),
            )
            .unwrap_or(u16::MAX),
            ..Self::default()
        };
        for item in snap.inbox.iter().filter(|item| item.resolved_ms.is_none()) {
            counts.inbox = counts.inbox.saturating_add(1);
            counts.inbox_urgent |= item.source == "blocked"
                || item
                    .kind
                    .as_deref()
                    .map(kind_to_english)
                    .is_some_and(|kind| {
                        kind.eq_ignore_ascii_case("BLOCKED")
                            || kind.eq_ignore_ascii_case("QUESTION")
                    });
        }
        counts
    }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotParts {
    pub hint: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub count: String,
    left: &'static str,
    right: &'static str,
}

impl SlotParts {
    pub fn segments(&self) -> [&str; 8] {
        let before_label =
            if !self.label.is_empty() && (!self.icon.is_empty() || !self.hint.is_empty()) {
                " "
            } else {
                ""
            };
        let before_count = if self.count.is_empty() { "" } else { " " };
        [
            self.left,
            self.hint,
            self.icon,
            before_label,
            self.label,
            before_count,
            &self.count,
            self.right,
        ]
    }

    pub fn width(&self) -> u16 {
        self.segments().iter().map(|part| part.width() as u16).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSlot {
    pub tab: ViewTab,
    pub x: u16,
    pub width: u16,
    pub parts: SlotParts,
}

/// A fully planned top bar: slots share their x/width with the hit map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopBar {
    pub form: TabForm,
    pub slots: Vec<TabSlot>,
    /// `(form, x)` of the right-aligned sys summary.
    pub sys: Option<(SysForm, u16)>,
}

pub fn slot_parts(
    tab: ViewTab,
    form: TabForm,
    active: bool,
    ascii: bool,
    counts: TabCounts,
) -> SlotParts {
    if form == TabForm::Numbered {
        let digit = tab.label(LabelSet::Numbered);
        let (left, right) = match (active, ascii) {
            (true, true) => ("[", "]"),
            (true, false) => (" ", " "),
            (false, _) => ("", ""),
        };
        return SlotParts {
            hint: if active { digit } else { "" },
            icon: "",
            label: if active {
                tab.label(LabelSet::Compact)
            } else {
                digit
            },
            count: String::new(),
            left,
            right,
        };
    }

    const ICONS: [&str; 9] = ["⌂", "◔", "∑", "▣", "$", "✉", "⚙", "⇄", "≡"];
    const HINTS: [&str; 9] = ["¹", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸", "⁹"];
    const ASCII_HINTS: [&str; 9] = ["1:", "2:", "3:", "4:", "5:", "6:", "7:", "8:", "9:"];
    let index = tab.index();
    let hint = match (form, ascii) {
        (TabForm::FullHints | TabForm::CompactHints, true) => ASCII_HINTS[index],
        (TabForm::FullHints | TabForm::CompactHints, false) => HINTS[index],
        _ => "",
    };
    let label = match form {
        TabForm::FullHints | TabForm::Full => tab.label(LabelSet::Full),
        TabForm::Icons if !active && !ascii => "",
        _ => tab.label(LabelSet::Compact),
    };
    let count = match tab {
        _ if form == TabForm::Icons && active && !ascii => 0,
        ViewTab::Section(Section::Terminals) => counts.terminals,
        ViewTab::Section(Section::Inbox) => counts.inbox,
        ViewTab::Section(Section::Workflows) => counts.workflows,
        _ => 0,
    };
    SlotParts {
        hint,
        icon: if ascii { "" } else { ICONS[index] },
        label,
        count: if count > 0 {
            count.to_string()
        } else {
            String::new()
        },
        left: " ",
        right: " ",
    }
}

/// Picks the first tab and sys summary combination that fits in display cells.
pub fn plan_top_bar(
    width: u16,
    active: ViewTab,
    ascii: bool,
    sys: SysWidths,
    counts: TabCounts,
) -> TopBar {
    let ladder = [
        (TabForm::FullHints, Some((SysForm::Full, sys.full))),
        (TabForm::FullHints, Some((SysForm::NoDisk, sys.no_disk))),
        (TabForm::Full, Some((SysForm::NoDisk, sys.no_disk))),
        (TabForm::CompactHints, Some((SysForm::NoDisk, sys.no_disk))),
        (TabForm::Compact, Some((SysForm::NoDisk, sys.no_disk))),
        (TabForm::Compact, Some((SysForm::Badge, sys.badge))),
        (TabForm::Icons, Some((SysForm::Badge, sys.badge))),
        (TabForm::Numbered, Some((SysForm::Badge, sys.badge))),
        (TabForm::Numbered, None),
    ];
    for (form, summary) in ladder {
        if ascii && form == TabForm::Icons {
            continue;
        }
        let mut slots = Vec::with_capacity(ViewTab::ALL.len());
        let mut x = u16::from(form == TabForm::Numbered);
        for tab in ViewTab::ALL {
            let parts = slot_parts(tab, form, tab == active, ascii, counts);
            let slot_width = parts.width();
            slots.push(TabSlot {
                tab,
                x,
                width: slot_width,
                parts,
            });
            x += slot_width + form.gap();
        }
        let Some((sys_form, sys_width)) = summary else {
            slots.retain(|slot| slot.x + slot.width <= width);
            return TopBar {
                form,
                slots,
                sys: None,
            };
        };
        let last_end = x - form.gap();
        // Keep two cells before the summary and one trailing cell after it.
        let sys_x = width.saturating_sub(1).saturating_sub(sys_width);
        if sys_x >= last_end + 2 {
            return TopBar {
                form,
                slots,
                sys: Some((sys_form, sys_x)),
            };
        }
    }
    // The last rung always returns.
    TopBar {
        form: TabForm::Numbered,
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

    const SYS: SysWidths = SysWidths {
        full: 30,
        no_disk: 22,
        badge: 4,
    };
    const COUNTS: TabCounts = TabCounts {
        terminals: 5,
        inbox: 3,
        inbox_urgent: true,
        workflows: 1,
    };

    #[test]
    fn each_tab_has_a_single_cell_icon_and_key_hint() {
        let expected = [
            ("¹", "⌂", "Overview"),
            ("²", "◔", "Quota"),
            ("³", "∑", "Usage"),
            ("⁴", "▣", "Terminals"),
            ("⁵", "$", "Budgets"),
            ("⁶", "✉", "Inbox"),
            ("⁷", "⚙", "System"),
            ("⁸", "⇄", "Workflows"),
            ("⁹", "≡", "Messages"),
        ];
        for (tab, (hint, icon, label)) in ViewTab::ALL.into_iter().zip(expected) {
            let parts = slot_parts(tab, TabForm::FullHints, false, false, COUNTS);
            assert_eq!((parts.hint, parts.icon, parts.label), (hint, icon, label));
            assert_eq!(parts.icon.width(), 1);
            assert_eq!(parts.hint.width(), 1);
        }
    }

    #[test]
    fn counts_are_shown_only_on_counted_tabs_with_positive_values() {
        for (tab, expected) in ViewTab::ALL
            .into_iter()
            .zip(["", "", "", "5", "", "3", "", "1", ""])
        {
            let parts = slot_parts(tab, TabForm::Full, tab == ViewTab::Overview, false, COUNTS);
            assert_eq!(parts.count, expected);
            assert!(
                slot_parts(tab, TabForm::Full, false, false, TabCounts::default())
                    .count
                    .is_empty()
            );
        }
        let terminals = ViewTab::Section(Section::Terminals);
        let inactive = slot_parts(terminals, TabForm::Icons, false, false, COUNTS);
        assert_eq!(inactive.segments().concat(), " ▣ 5 ");
        let active = slot_parts(terminals, TabForm::Icons, true, false, COUNTS);
        assert_eq!(active.segments().concat(), " ▣ Terms ");
    }

    #[test]
    fn ascii_forms_use_digit_hints_and_the_numbered_fallback_keeps_brackets() {
        for (tab, hint) in ViewTab::ALL
            .into_iter()
            .zip(["1:", "2:", "3:", "4:", "5:", "6:", "7:", "8:", "9:"])
        {
            let parts = slot_parts(tab, TabForm::FullHints, false, true, COUNTS);
            assert_eq!(parts.hint, hint);
            assert!(parts.icon.is_empty());
            assert!(parts.segments().concat().is_ascii());
        }
        let terminals = ViewTab::Section(Section::Terminals);
        let active = slot_parts(terminals, TabForm::Numbered, true, true, COUNTS);
        assert_eq!(active.segments().concat(), "[4 Terms]");
        let inactive = slot_parts(terminals, TabForm::Numbered, false, true, COUNTS);
        assert_eq!(inactive.segments().concat(), "4");
    }

    #[test]
    fn slot_width_is_measured_in_display_cells() {
        let parts = slot_parts(ViewTab::Overview, TabForm::FullHints, true, false, COUNTS);
        assert_eq!(parts.segments().concat(), " ¹⌂ Overview ");
        assert_eq!(parts.width(), 13);
    }

    #[test]
    fn plan_chooses_the_first_fitting_rung() {
        let cases = [
            (156, TabForm::FullHints, Some(SysForm::Full)),
            (155, TabForm::FullHints, Some(SysForm::NoDisk)),
            (147, TabForm::Full, Some(SysForm::NoDisk)),
            (138, TabForm::CompactHints, Some(SysForm::NoDisk)),
            (125, TabForm::Compact, Some(SysForm::NoDisk)),
            (108, TabForm::Compact, Some(SysForm::Badge)),
            (90, TabForm::Icons, Some(SysForm::Badge)),
            (46, TabForm::Numbered, Some(SysForm::Badge)),
            (31, TabForm::Numbered, None),
        ];
        for (width, form, sys) in cases {
            let bar = plan_top_bar(width, ViewTab::Overview, false, SYS, TabCounts::default());
            assert_eq!(
                (bar.form, bar.sys.map(|(f, _)| f)),
                (form, sys),
                "width {width}"
            );
        }
    }

    #[test]
    fn plan_never_overlaps() {
        let sys_sets = [
            SYS,
            SysWidths {
                full: 40,
                no_disk: 31,
                badge: 11,
            },
        ];
        for width in 0..=220u16 {
            for active in ViewTab::ALL {
                for (ascii, sys) in [false, true]
                    .into_iter()
                    .flat_map(|ascii| sys_sets.into_iter().map(move |sys| (ascii, sys)))
                {
                    let bar = plan_top_bar(width, active, ascii, sys, COUNTS);
                    for pair in bar.slots.windows(2) {
                        assert_eq!(pair[0].x + pair[0].width + bar.form.gap(), pair[1].x);
                    }
                    for slot in &bar.slots {
                        let text = slot.parts.segments().concat();
                        assert!(slot.x + slot.width <= width, "width {width}, {slot:?}");
                        assert_eq!(usize::from(slot.width), text.width());
                        assert!(!text.trim().is_empty());
                        if ascii {
                            assert!(text.is_ascii());
                            assert_ne!(bar.form, TabForm::Icons);
                        }
                    }
                    if let Some((form, sys_x)) = bar.sys {
                        let last = bar.slots.last().unwrap();
                        assert!(sys_x >= last.x + last.width + 2);
                        let sys_width = match form {
                            SysForm::Full => sys.full,
                            SysForm::NoDisk => sys.no_disk,
                            SysForm::Badge => sys.badge,
                        };
                        assert_eq!(sys_x + sys_width + 1, width);
                        assert_eq!(bar.slots.len(), ViewTab::ALL.len());
                    }
                }
            }
        }
    }

    #[test]
    fn mockups_match_the_design() {
        let cases = [
            (
                200,
                ViewTab::Overview,
                " ¹⌂ Overview    ²◔ Quota    ³∑ Usage    ⁴▣ Terminals 5    ⁵$ Budgets    ⁶✉ Inbox 3    ⁷⚙ System    ⁸⇄ Workflows 1    ⁹≡ Messages ",
                Some((SysForm::Full, 169)),
            ),
            (
                110,
                ViewTab::Overview,
                " ⌂ Over   ◔ Quota   ∑ Usage   ▣ Terms 5   $ Budg   ✉ Inbox 3   ⚙ Sys   ⇄ Flows 1   ≡ Msgs ",
                Some((SysForm::Badge, 105)),
            ),
            (
                80,
                ViewTab::Overview,
                " ⌂ Over   ◔   ∑   ▣ 5   $   ✉ 3   ⚙   ⇄ 1   ≡ ",
                Some((SysForm::Badge, 75)),
            ),
            (
                40,
                ViewTab::Section(Section::Terminals),
                " 1 2 3  4 Terms  5 6 7 8 9",
                Some((SysForm::Badge, 35)),
            ),
        ];
        for (width, active, expected_tabs, expected_sys) in cases {
            let bar = plan_top_bar(width, active, false, SYS, COUNTS);
            let mut tabs = String::new();
            for slot in &bar.slots {
                tabs.push_str(&" ".repeat(usize::from(slot.x) - tabs.width()));
                tabs.push_str(&slot.parts.segments().concat());
            }
            assert_eq!(tabs, expected_tabs, "mockup at width {width}");
            assert_eq!(bar.sys, expected_sys);
        }
    }
}

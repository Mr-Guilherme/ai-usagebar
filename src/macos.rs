//! macOS status-item presentation helpers.
//!
//! The native AppKit frontend consumes the existing widget output, but AppKit
//! does not understand Pango markup. Keep the conversion here small and pure so
//! tests cover the macOS-visible text without needing a GUI session.

use crate::waybar::{Class, WaybarOutput};

const MAX_TITLE_CHARS: usize = 48;
const MAX_MENU_LINES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub title: String,
    pub lines: Vec<String>,
    pub class: Class,
}

impl StatusSnapshot {
    pub fn from_waybar(output: &WaybarOutput) -> Self {
        let title = truncate_title(&plain_text(&output.text));
        let mut lines = plain_text(&output.tooltip)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(MAX_MENU_LINES)
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();

        if lines.is_empty() {
            lines.push(title.clone());
        }

        Self {
            title,
            lines,
            class: output.class,
        }
    }
}

pub fn plain_text(markup: &str) -> String {
    let without_tags = strip_tags(markup);
    decode_entities(&without_tags)
}

fn strip_tags(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut in_tag = false;

    for ch in markup.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }

    out
}

fn decode_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn truncate_title(title: &str) -> String {
    let mut chars = title.chars();
    let truncated = chars.by_ref().take(MAX_TITLE_CHARS).collect::<String>();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else if truncated.is_empty() {
        "AI Usage".to_string()
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_removes_pango_and_decodes_entities() {
        let text = "<span foreground='#fff'>a &lt; b &amp; c</span>";

        assert_eq!(plain_text(text), "a < b & c");
    }

    #[test]
    fn snapshot_uses_plain_title_and_menu_lines() {
        let output = WaybarOutput {
            text: "<span foreground='#fff'>42% · 1h</span>".into(),
            tooltip: "<b>Plan</b>\n\nUsage &gt; limit".into(),
            class: Class::Mid,
        };

        let snapshot = StatusSnapshot::from_waybar(&output);

        assert_eq!(snapshot.title, "42% · 1h");
        assert_eq!(snapshot.lines, vec!["Plan", "Usage > limit"]);
        assert_eq!(snapshot.class, Class::Mid);
    }

    #[test]
    fn empty_title_falls_back() {
        let output = WaybarOutput {
            text: "".into(),
            tooltip: "".into(),
            class: Class::Low,
        };

        let snapshot = StatusSnapshot::from_waybar(&output);

        assert_eq!(snapshot.title, "AI Usage");
        assert_eq!(snapshot.lines, vec!["AI Usage"]);
    }
}

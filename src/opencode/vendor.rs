use std::collections::HashMap;

use chrono::{DateTime, Utc};

use crate::countdown;
use crate::format::{placeholders, substitute, updated_at_hm};
use crate::pacing::PaceSeverity;
use crate::pango::{self, color_span, escape, severity_color, severity_for};
use crate::theme::Theme;
use crate::tooltip::{Line as TooltipLine, render_bordered};
use crate::usage::{OpenCodeSnapshot, UsageWindow};
use crate::vendor::{RenderOpts, VendorOutcome};
use crate::waybar::{Class, WaybarOutput};

use super::fetch::FetchOutcome;

pub const DEFAULT_FORMAT: &str = "{opencode_session_pct}% · {opencode_session_reset}";

pub fn build_placeholders(
    snap: &OpenCodeSnapshot,
    now: DateTime<Utc>,
) -> HashMap<&'static str, String> {
    placeholders(vec![
        ("icon", "󰚩".to_string()),
        ("vendor_short", "oc".to_string()),
        ("plan", snap.plan.clone()),
        ("session_pct", snap.rolling.utilization_pct.to_string()),
        (
            "session_reset",
            countdown::format(snap.rolling.resets_at, now),
        ),
        ("weekly_pct", snap.weekly.utilization_pct.to_string()),
        (
            "weekly_reset",
            countdown::format(snap.weekly.resets_at, now),
        ),
        ("opencode_plan", snap.plan.clone()),
        (
            "opencode_session_pct",
            snap.rolling.utilization_pct.to_string(),
        ),
        (
            "opencode_session_reset",
            countdown::format(snap.rolling.resets_at, now),
        ),
        (
            "opencode_weekly_pct",
            snap.weekly.utilization_pct.to_string(),
        ),
        (
            "opencode_weekly_reset",
            countdown::format(snap.weekly.resets_at, now),
        ),
        (
            "opencode_monthly_pct",
            snap.monthly.utilization_pct.to_string(),
        ),
        (
            "opencode_monthly_reset",
            countdown::format(snap.monthly.resets_at, now),
        ),
        ("opencode_use_balance", snap.use_balance.to_string()),
    ])
}

pub fn severity(snap: &OpenCodeSnapshot) -> PaceSeverity {
    severity_for(
        [
            snap.rolling.utilization_pct,
            snap.weekly.utilization_pct,
            snap.monthly.utilization_pct,
        ]
        .into_iter()
        .max()
        .unwrap_or(0),
    )
}

pub fn render(
    outcome: &VendorOutcome,
    snap: &OpenCodeSnapshot,
    theme: &Theme,
    opts: &RenderOpts,
    now: DateTime<Utc>,
) -> WaybarOutput {
    let class = Class::from(severity(snap));
    let format = opts
        .format
        .clone()
        .unwrap_or_else(|| DEFAULT_FORMAT.to_string());
    let values = build_placeholders(snap, now);

    let mut text = substitute(&format, &values);
    if outcome.stale {
        text.push_str(" ⏸");
    }
    let wrapper_color = severity_color(severity(snap), theme).to_string();
    let icon_prefix = match opts.icon.as_deref() {
        Some(ic) if !ic.is_empty() => format!("{ic} "),
        _ => String::new(),
    };
    let bar_text = color_span(&wrapper_color, &format!("{icon_prefix}{text}"));
    let tooltip = if let Some(fmt) = opts.tooltip_format.as_deref() {
        substitute(fmt, &values)
    } else {
        render_tooltip(outcome, snap, theme, now)
    };

    WaybarOutput {
        text: bar_text,
        tooltip,
        class,
    }
}

fn render_tooltip(
    outcome: &VendorOutcome,
    snap: &OpenCodeSnapshot,
    theme: &Theme,
    now: DateTime<Utc>,
) -> String {
    let blue = &theme.blue;
    let dim = &theme.dim;
    let mut lines = vec![
        TooltipLine::Center(format!(
            "<span font_weight='bold' foreground='{blue}'>{}</span>",
            escape(&snap.plan)
        )),
        TooltipLine::Sep,
        TooltipLine::Body("".into()),
    ];

    push_window(&mut lines, "  󰔟  Rolling (5h)", &snap.rolling, theme, now);
    lines.push(TooltipLine::Body("".into()));
    push_window(&mut lines, "  󰃰  Weekly", &snap.weekly, theme, now);
    lines.push(TooltipLine::Body("".into()));
    push_window(&mut lines, "  󰸗  Monthly", &snap.monthly, theme, now);

    lines.push(TooltipLine::Body("".into()));
    lines.push(TooltipLine::Sep);
    lines.push(TooltipLine::Body(format!(
        " <span foreground='{dim}'>  Balance fallback: {}</span>",
        if snap.use_balance { "on" } else { "off" }
    )));

    if let Some((code, msg)) = outcome.last_error.as_ref()
        && *code != 0
    {
        lines.push(TooltipLine::Body("".into()));
        lines.push(TooltipLine::Sep);
        lines.push(TooltipLine::Body(format!(
            " <span foreground='{color}'>  󰀪  HTTP {code}</span>",
            color = theme.orange
        )));
        lines.push(TooltipLine::Body(format!(
            "     <span foreground='{dim}'>{}</span>",
            escape(msg)
        )));
    }

    let updated = updated_at_hm(now, outcome.cache_age);
    lines.push(TooltipLine::Body("".into()));
    lines.push(TooltipLine::Sep);
    lines.push(TooltipLine::Body(format!(
        " <span foreground='{dim}'>  󰅐  Updated {updated}</span>"
    )));

    render_bordered(&lines, theme)
}

fn push_window(
    lines: &mut Vec<TooltipLine>,
    label: &str,
    w: &UsageWindow,
    theme: &Theme,
    now: DateTime<Utc>,
) {
    let color = severity_color(severity_for(w.utilization_pct), theme);
    let bar = pango::progress_bar(w.utilization_pct, color, theme, None);
    lines.push(TooltipLine::Body(format!(
        " <span foreground='{fg}'>{label}</span>",
        fg = theme.fg
    )));
    lines.push(TooltipLine::Body(format!(
        "   {bar}  <span font_weight='bold' foreground='{color}'>{}%</span>",
        w.utilization_pct
    )));
    lines.push(TooltipLine::Body(format!(
        " <span foreground='{dim}'>  ⏱  Resets in {}</span>",
        escape(&countdown::format(w.resets_at, now)),
        dim = theme.dim
    )));
}

impl From<FetchOutcome> for VendorOutcome {
    fn from(o: FetchOutcome) -> Self {
        Self {
            snapshot: crate::usage::VendorSnapshot::Opencode(o.snapshot),
            stale: o.stale,
            last_error: o.last_error,
            cache_age: o.cache_age,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snap() -> OpenCodeSnapshot {
        let now = Utc::now();
        OpenCodeSnapshot {
            plan: "OpenCode Go".into(),
            mine: true,
            use_balance: false,
            rolling: UsageWindow {
                utilization_pct: 0,
                resets_at: Some(now + chrono::Duration::hours(5)),
                window_duration: chrono::Duration::hours(5),
            },
            weekly: UsageWindow {
                utilization_pct: 16,
                resets_at: Some(now + chrono::Duration::days(3)),
                window_duration: chrono::Duration::days(7),
            },
            monthly: UsageWindow {
                utilization_pct: 30,
                resets_at: Some(now + chrono::Duration::days(16)),
                window_duration: chrono::Duration::days(30),
            },
        }
    }

    #[test]
    fn default_format_renders_rolling_pct() {
        let snap = sample_snap();
        let outcome = VendorOutcome {
            snapshot: crate::usage::VendorSnapshot::Opencode(snap.clone()),
            stale: false,
            last_error: None,
            cache_age: Some(std::time::Duration::ZERO),
        };
        let opts = RenderOpts {
            format: None,
            tooltip_format: None,
            icon: None,
            pace_tolerance: 5,
            format_pace_color: false,
            tooltip_pace_pts: false,
        };
        let out = render(&outcome, &snap, &Theme::default(), &opts, Utc::now());
        assert!(out.text.contains("0%"));
        assert!(out.tooltip.contains("OpenCode Go"));
    }
}

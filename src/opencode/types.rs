use chrono::{Duration as ChronoDuration, Utc};

use crate::error::{AppError, Result};
use crate::usage::{OpenCodeSnapshot, UsageWindow};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Response {
    pub mine: bool,
    pub use_balance: bool,
    pub rolling_usage: Usage,
    pub weekly_usage: Usage,
    pub monthly_usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub status: String,
    pub reset_in_sec: i64,
    pub usage_percent: i32,
}

impl Response {
    pub fn into_snapshot(self) -> OpenCodeSnapshot {
        OpenCodeSnapshot {
            plan: "OpenCode Go".into(),
            mine: self.mine,
            use_balance: self.use_balance,
            rolling: window(self.rolling_usage, ChronoDuration::hours(5)),
            weekly: window(self.weekly_usage, ChronoDuration::days(7)),
            monthly: window(self.monthly_usage, ChronoDuration::days(30)),
        }
    }
}

fn window(usage: Usage, duration: ChronoDuration) -> UsageWindow {
    UsageWindow {
        utilization_pct: usage.usage_percent.clamp(0, 100),
        resets_at: Some(Utc::now() + ChronoDuration::seconds(usage.reset_in_sec.max(0))),
        window_duration: duration,
    }
}

pub fn parse_server_function_body(body: &str) -> Result<Response> {
    if body.trim() == "null" {
        return Err(AppError::Credentials(
            "opencode: not authenticated or workspace not found".into(),
        ));
    }
    Ok(Response {
        mine: parse_bool(body, "mine")?,
        use_balance: parse_bool(body, "useBalance")?,
        rolling_usage: parse_usage(body, "rollingUsage")?,
        weekly_usage: parse_usage(body, "weeklyUsage")?,
        monthly_usage: parse_usage(body, "monthlyUsage")?,
    })
}

fn parse_bool(body: &str, key: &str) -> Result<bool> {
    let value = after_key(body, key)?;
    if value.starts_with("!0") {
        return Ok(true);
    }
    if value.starts_with("!1") {
        return Ok(false);
    }
    Err(AppError::Schema(format!("opencode: missing boolean {key}")))
}

fn parse_usage(body: &str, key: &str) -> Result<Usage> {
    let start = after_key(body, key)?;
    let open = start
        .find('{')
        .ok_or_else(|| AppError::Schema(format!("opencode: missing {key} object")))?;
    let rest = &start[open + 1..];
    let close = rest
        .find('}')
        .ok_or_else(|| AppError::Schema(format!("opencode: unterminated {key} object")))?;
    let object = &rest[..close];
    Ok(Usage {
        status: parse_string_field(object, "status")?,
        reset_in_sec: parse_i64_field(object, "resetInSec")?,
        usage_percent: parse_i64_field(object, "usagePercent")? as i32,
    })
}

fn after_key<'a>(body: &'a str, key: &str) -> Result<&'a str> {
    let needle = format!("{key}:");
    let pos = body
        .find(&needle)
        .ok_or_else(|| AppError::Schema(format!("opencode: missing {key}")))?;
    Ok(&body[pos + needle.len()..])
}

fn parse_string_field(object: &str, key: &str) -> Result<String> {
    let value = after_key(object, key)?.trim_start();
    let value = value
        .strip_prefix('"')
        .ok_or_else(|| AppError::Schema(format!("opencode: {key} is not a string")))?;
    let end = value
        .find('"')
        .ok_or_else(|| AppError::Schema(format!("opencode: unterminated {key}")))?;
    Ok(value[..end].to_string())
}

fn parse_i64_field(object: &str, key: &str) -> Result<i64> {
    let value = after_key(object, key)?.trim_start();
    let end = value
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(value.len());
    value[..end]
        .parse::<i64>()
        .map_err(|e| AppError::Schema(format!("opencode: invalid {key}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_solid_server_function_body() {
        let body = r#";0x00000127;((self.$R=self.$R||{})["server-fn:0"]=[],($R=>$R[0]={mine:!0,useBalance:!1,rollingUsage:$R[1]={status:"ok",resetInSec:18000,usagePercent:0},weeklyUsage:$R[2]={status:"ok",resetInSec:243598,usagePercent:16},monthlyUsage:$R[3]={status:"ok",resetInSec:1439755,usagePercent:30}})($R["server-fn:0"]))"#;
        let parsed = parse_server_function_body(body).unwrap();
        assert!(parsed.mine);
        assert!(!parsed.use_balance);
        assert_eq!(parsed.rolling_usage.usage_percent, 0);
        assert_eq!(parsed.weekly_usage.usage_percent, 16);
        assert_eq!(parsed.monthly_usage.reset_in_sec, 1439755);
    }
}

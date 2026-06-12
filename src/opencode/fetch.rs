use std::time::Duration;

use crate::cache::{Cache, acquire_lock};
use crate::error::{AppError, Result};
use crate::usage::OpenCodeSnapshot;

use super::types::{Response, parse_server_function_body};

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const LOCK_TIMEOUT: Duration = Duration::from_secs(15);
const SERVER_FUNCTION_ID: &str = "c7389bd0e731f80f49593e5ee53835475f4e28594dd6bd83eb229bab753498cd";

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub server: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            server: "https://opencode.ai/_server".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchOutcome {
    pub snapshot: OpenCodeSnapshot,
    pub stale: bool,
    pub last_error: Option<(u16, String)>,
    pub cache_age: Option<Duration>,
}

pub async fn fetch_snapshot(
    client: &reqwest::Client,
    workspace_id: &str,
    auth_cookie: &str,
    cache: &Cache,
    endpoints: &Endpoints,
    cache_ttl: Duration,
) -> Result<FetchOutcome> {
    cache.ensure_dir()?;
    let _lock = acquire_lock(&cache.lock_path(), LOCK_TIMEOUT)?;

    if let Some(bytes) = cache.fresh_payload(cache_ttl)? {
        return Ok(reuse(bytes, cache, false));
    }

    match fetch_live(client, workspace_id, auth_cookie, &endpoints.server).await {
        Ok(bytes) => {
            cache.write_payload(&bytes)?;
            let env: Response = serde_json::from_slice(&bytes)?;
            Ok(FetchOutcome {
                snapshot: env.into_snapshot(),
                stale: false,
                last_error: None,
                cache_age: Some(Duration::ZERO),
            })
        }
        Err(e) if e.is_transient() => fallback_silent(cache),
        Err(AppError::Http { status, body }) => {
            cache.mark_stale();
            cache.write_last_error(status, &body);
            fallback_with_error(cache, Some((status, body)))
        }
        Err(e) => {
            cache.mark_stale();
            cache.write_last_error(0, &e.to_string());
            fallback_with_error(cache, Some((0, e.to_string())))
        }
    }
}

fn reuse(bytes: Vec<u8>, cache: &Cache, stale: bool) -> FetchOutcome {
    let snapshot = serde_json::from_slice::<Response>(&bytes)
        .map(Response::into_snapshot)
        .unwrap_or_else(|_| OpenCodeSnapshot::empty());
    FetchOutcome {
        snapshot,
        stale,
        last_error: cache.read_last_error(),
        cache_age: cache.payload_age(),
    }
}

fn fallback_silent(cache: &Cache) -> Result<FetchOutcome> {
    let Some(bytes) = cache.maybe_payload()? else {
        return Err(AppError::Transport(
            "opencode: no cache and network unreachable".into(),
        ));
    };
    Ok(reuse(bytes, cache, true))
}

fn fallback_with_error(cache: &Cache, last_error: Option<(u16, String)>) -> Result<FetchOutcome> {
    let Some(bytes) = cache.maybe_payload()? else {
        return Err(AppError::Other("opencode: no usable cache".into()));
    };
    let mut out = reuse(bytes, cache, true);
    out.last_error = last_error;
    Ok(out)
}

async fn fetch_live(
    client: &reqwest::Client,
    workspace_id: &str,
    auth_cookie: &str,
    server_url: &str,
) -> Result<Vec<u8>> {
    let url = format!(
        "{}?id={}&args={}",
        server_url,
        SERVER_FUNCTION_ID,
        percent_encode(&server_args(workspace_id))
    );
    let resp = tokio::time::timeout(
        HTTP_TIMEOUT,
        client
            .get(url)
            .header("X-Server-Id", SERVER_FUNCTION_ID)
            .header("X-Server-Instance", "server-fn:0")
            .header("Cookie", format!("auth={auth_cookie}"))
            .send(),
    )
    .await
    .map_err(|_| AppError::Transport("opencode timeout".into()))??;

    let status = resp.status();
    let x_error = resp.headers().contains_key("x-error");
    let bytes = resp.bytes().await?.to_vec();
    let body = String::from_utf8_lossy(&bytes).to_string();
    if !status.is_success() {
        return Err(AppError::Http {
            status: status.as_u16(),
            body: body.chars().take(200).collect(),
        });
    }
    if x_error || body.contains("/auth/authorize") {
        return Err(AppError::Credentials(
            "opencode: console auth cookie is expired or missing".into(),
        ));
    }
    let parsed = parse_server_function_body(&body)?;
    serde_json::to_vec(&parsed).map_err(AppError::from)
}

fn server_args(workspace_id: &str) -> String {
    serde_json::json!({
        "t": { "t": 9, "i": 0, "l": 1, "a": [{ "t": 1, "s": workspace_id }], "o": 0 },
        "f": 31,
        "m": []
    })
    .to_string()
}

fn percent_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn cache_fixture() -> (TempDir, Cache) {
        let td = TempDir::new().unwrap();
        let cache = Cache::at(td.path().join("opencode"));
        cache.ensure_dir().unwrap();
        (td, cache)
    }

    #[tokio::test]
    async fn live_200_parses_server_function_shape() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/_server")
            .match_query(mockito::Matcher::Any)
            .with_status(200)
            .with_body(r#";0x00000127;((self.$R=self.$R||{})["server-fn:0"]=[],($R=>$R[0]={mine:!0,useBalance:!1,rollingUsage:$R[1]={status:"ok",resetInSec:18000,usagePercent:0},weeklyUsage:$R[2]={status:"ok",resetInSec:243598,usagePercent:16},monthlyUsage:$R[3]={status:"ok",resetInSec:1439755,usagePercent:30}})($R["server-fn:0"]))"#)
            .create_async()
            .await;

        let (_td, cache) = cache_fixture();
        let client = reqwest::Client::new();
        let endpoints = Endpoints {
            server: format!("{}/_server", server.url()),
        };
        let out = fetch_snapshot(
            &client,
            "wrk_test",
            "cookie",
            &cache,
            &endpoints,
            Duration::from_secs(0),
        )
        .await
        .unwrap();
        assert_eq!(out.snapshot.rolling.utilization_pct, 0);
        assert_eq!(out.snapshot.weekly.utilization_pct, 16);
        assert_eq!(out.snapshot.monthly.utilization_pct, 30);
    }
}

#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
use base64::Engine;

use crate::error::{AppError, Result};

pub fn resolve_auth_cookie(
    env_var: &str,
    inline: Option<&str>,
    chrome_profile: Option<&str>,
) -> Result<String> {
    if !env_var.is_empty()
        && let Ok(v) = std::env::var(env_var)
        && !v.is_empty()
    {
        return Ok(v);
    }
    if let Some(v) = inline
        && !v.is_empty()
    {
        return Ok(v.to_string());
    }
    chrome_auth_cookie(chrome_profile)
}

#[cfg(target_os = "macos")]
fn chrome_auth_cookie(chrome_profile: Option<&str>) -> Result<String> {
    let home = crate::cache::home_dir()?;
    let profiles: Vec<String> = match chrome_profile {
        Some(p) if !p.is_empty() => vec![p.to_string()],
        _ => vec!["Default".into(), "Profile 1".into(), "Profile 2".into()],
    };
    let password = chrome_safe_storage_password()?;
    for profile in profiles {
        let path = home
            .join("Library/Application Support/Google/Chrome")
            .join(&profile)
            .join("Cookies");
        if !path.exists() {
            continue;
        }
        if let Ok(cookie) = read_chrome_cookie(&path, &password)
            && !cookie.is_empty()
        {
            return Ok(cookie);
        }
    }
    Err(AppError::Credentials(
        "opencode: no opencode.ai auth cookie found. Log in at https://opencode.ai or set OPENCODE_AUTH_COOKIE."
            .into(),
    ))
}

#[cfg(not(target_os = "macos"))]
fn chrome_auth_cookie(_chrome_profile: Option<&str>) -> Result<String> {
    Err(AppError::Credentials(
        "opencode: set OPENCODE_AUTH_COOKIE or `auth_cookie` under [opencode]".into(),
    ))
}

#[cfg(target_os = "macos")]
fn chrome_safe_storage_password() -> Result<String> {
    for args in [
        vec!["find-generic-password", "-w", "-s", "Chrome Safe Storage"],
        vec![
            "find-generic-password",
            "-w",
            "-a",
            "Chrome",
            "-s",
            "Chrome Safe Storage",
        ],
    ] {
        let output = Command::new("security")
            .args(args)
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = output
            && output.status.success()
        {
            let password = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !password.is_empty() {
                return Ok(password);
            }
        }
    }
    Err(AppError::Credentials(
        "opencode: could not read Chrome Safe Storage from Keychain".into(),
    ))
}

#[cfg(target_os = "macos")]
fn read_chrome_cookie(path: &Path, password: &str) -> Result<String> {
    let sql = "select hex(encrypted_value) from cookies where host_key='opencode.ai' and name='auth' limit 1;";
    let db = format!("file:{}?mode=ro&immutable=1", path.display());
    let output = Command::new("sqlite3")
        .arg(db)
        .arg(sql)
        .stderr(Stdio::null())
        .output()
        .map_err(|e| AppError::io_at(PathBuf::from("sqlite3"), e))?;
    if !output.status.success() {
        return Err(AppError::Credentials(
            "opencode: sqlite3 could not read Chrome cookies".into(),
        ));
    }
    let hex = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if hex.is_empty() {
        return Err(AppError::Credentials(
            "opencode: auth cookie missing".into(),
        ));
    }
    decrypt_chrome_v10_cookie(&hex, password)
}

#[cfg(target_os = "macos")]
fn decrypt_chrome_v10_cookie(hex: &str, password: &str) -> Result<String> {
    let encrypted = decode_hex(hex)?;
    let payload = encrypted
        .strip_prefix(b"v10")
        .or_else(|| encrypted.strip_prefix(b"v11"))
        .unwrap_or(&encrypted);
    let key = derive_chrome_key(password)?;
    let output = Command::new("openssl")
        .args([
            "enc",
            "-d",
            "-aes-128-cbc",
            "-K",
            &hex_encode(&key),
            "-iv",
            "20202020202020202020202020202020",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            if let Some(stdin) = child.stdin.as_mut() {
                stdin.write_all(payload)?;
            }
            child.wait_with_output()
        })
        .map_err(|e| AppError::io_at(PathBuf::from("openssl"), e))?;
    if !output.status.success() {
        return Err(AppError::Credentials(
            "opencode: openssl could not decrypt Chrome cookie".into(),
        ));
    }
    let plaintext = if output.stdout.len() > 32 {
        &output.stdout[32..]
    } else {
        &output.stdout
    };
    String::from_utf8(plaintext.to_vec())
        .map_err(|e| AppError::Credentials(format!("opencode: Chrome cookie is not UTF-8: {e}")))
}

#[cfg(target_os = "macos")]
fn derive_chrome_key(password: &str) -> Result<[u8; 16]> {
    let script = "import base64,hashlib,os; print(base64.b64encode(hashlib.pbkdf2_hmac('sha1', os.environ['PASS'].encode(), b'saltysalt', 1003, 16)).decode())";
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .env("PASS", password)
        .stderr(Stdio::null())
        .output()
        .map_err(|e| AppError::io_at(PathBuf::from("python3"), e))?;
    if !output.status.success() {
        return Err(AppError::Credentials(
            "opencode: python3 could not derive Chrome key".into(),
        ));
    }
    let b64 = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| AppError::Credentials(format!("opencode: invalid derived key: {e}")))?;
    bytes
        .try_into()
        .map_err(|_| AppError::Credentials("opencode: invalid derived key length".into()))
}

#[cfg(target_os = "macos")]
fn decode_hex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return Err(AppError::Credentials("opencode: invalid hex cookie".into()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| AppError::Credentials(format!("opencode: invalid hex cookie: {e}")))
}

#[cfg(target_os = "macos")]
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

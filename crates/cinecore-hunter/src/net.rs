use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 CineCore/3.0";

pub const WIKIMEDIA_USER_AGENT: &str =
    "CineCore/3.0 (https://github.com/cinecore; contact@cinecore.local)";

fn select_user_agent(url: &str) -> &'static str {
    let low = url.to_ascii_lowercase();
    if low.contains("wikimedia.org") || low.contains("wikipedia.org") {
        WIKIMEDIA_USER_AGENT
    } else {
        BROWSER_USER_AGENT
    }
}

/// Execute any external command with a hard deadline, draining stdout/stderr on scoped threads
/// to avoid pipe deadlocks and killing the process if it hangs.
pub fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().context("Failed to spawn external command")?;

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();

    let (status, stdout, stderr) = thread::scope(|s| -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>)> {
        let out_handle = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut p) = out_pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });
        let err_handle = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut p) = err_pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });

        let start = Instant::now();
        let exit_status = loop {
            if let Some(st) = child.try_wait().context("Failed waiting on child process")? {
                break st;
            }
            if start.elapsed() >= timeout {
                #[cfg(windows)]
                {
                    let _ = Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &child.id().to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                bail!("Command timed out after {}s", timeout.as_secs());
            }
            thread::sleep(Duration::from_millis(25));
        };

        let out_bytes = out_handle.join().unwrap_or_default();
        let err_bytes = err_handle.join().unwrap_or_default();
        Ok((exit_status, out_bytes, err_bytes))
    })?;

    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub fn http_get_bytes(
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: u64,
    max_bytes: Option<u64>,
) -> Result<Vec<u8>> {
    let mut cmd = Command::new("curl.exe");
    let max_t = timeout_secs.max(3).to_string();
    cmd.args([
        "-sSL",
        "--fail",
        "--connect-timeout",
        "6",
        "--max-time",
        &max_t,
        "-A",
        select_user_agent(url),
    ]);
    if let Some(limit) = max_bytes {
        cmd.args(["--max-filesize", &limit.to_string()]);
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.arg(url);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(timeout_secs.max(3) + 3))?;
    if !out.status.success() {
        let err_msg = String::from_utf8_lossy(&out.stderr);
        bail!("HTTP fetch failed for {url}: {}", err_msg.trim());
    }
    if let Some(limit) = max_bytes {
        if (out.stdout.len() as u64) > limit {
            return Ok(out.stdout[..(limit as usize)].to_vec());
        }
    }
    Ok(out.stdout)
}

pub fn http_get_text(
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: u64,
    max_bytes: Option<u64>,
) -> Result<String> {
    let bytes = http_get_bytes(url, headers, timeout_secs, max_bytes)?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

pub fn http_get_json(url: &str, headers: &[(&str, &str)], timeout_secs: u64) -> Result<Value> {
    let bytes = http_get_bytes(url, headers, timeout_secs, Some(8_000_000))?;
    let val: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("Invalid JSON response from {url}"))?;
    Ok(val)
}

pub fn http_download_file(url: &str, dest: &Path, timeout_secs: u64, max_bytes: Option<u64>) -> Result<u64> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_dest = dest.with_extension("part");
    let _ = fs::remove_file(&tmp_dest);

    let mut cmd = Command::new("curl.exe");
    let max_t = timeout_secs.max(5).to_string();
    cmd.args([
        "-sSL",
        "--fail",
        "--connect-timeout",
        "6",
        "--max-time",
        &max_t,
        "-A",
        select_user_agent(url),
        "-o",
    ])
    .arg(&tmp_dest);
    if let Some(limit) = max_bytes {
        cmd.args(["--max-filesize", &limit.to_string()]);
    }
    cmd.arg(url);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(timeout_secs.max(5) + 4));
    match out {
        Ok(o) if o.status.success() && tmp_dest.is_file() => {
            let sz = fs::metadata(&tmp_dest)?.len();
            if sz == 0 {
                let _ = fs::remove_file(&tmp_dest);
                bail!("Downloaded 0 bytes from {url}");
            }
            if dest.exists() {
                let _ = fs::remove_file(dest);
            }
            fs::rename(&tmp_dest, dest)?;
            Ok(sz)
        }
        Ok(o) => {
            let _ = fs::remove_file(&tmp_dest);
            bail!(
                "Download failed for {url}: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            );
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp_dest);
            Err(e)
        }
    }
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn html_unescape(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    html_unescape(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn extract_domain(url: &str) -> String {
    let stripped = url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("//");
    stripped
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn resolve_url(base_url: &str, raw_href: &str) -> Option<String> {
    let href = html_unescape(raw_href.trim());
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with("javascript:")
        || href.starts_with("data:")
    {
        return None;
    }
    if href.starts_with("https://") || href.starts_with("http://") {
        return Some(href);
    }
    let scheme = if base_url.starts_with("http://") {
        "http:"
    } else {
        "https:"
    };
    if href.starts_with("//") {
        return Some(format!("{scheme}{href}"));
    }
    let domain = extract_domain(base_url);
    if domain.is_empty() {
        return None;
    }
    let origin = format!("{scheme}//{domain}");
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    let without_query = base_url.split(['?', '#']).next().unwrap_or(base_url);
    let base_dir = match without_query.rfind('/') {
        Some(pos) if pos > "https://".len() => &without_query[..=pos],
        _ => return Some(format!("{origin}/{href}")),
    };
    Some(format!("{base_dir}{href}"))
}

pub fn stable_id(prefix: &str, key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{prefix}_{:010x}", h & 0xffff_ffff_ff)
}

pub fn fnv1a_bytes_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

pub fn load_env_map() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let cwd_env = PathBuf::from(".env");
    let exe_env = env::current_exe()
        .ok()
        .and_then(|p| p.parent()?.parent()?.parent().map(|r| r.join(".env")));
    for p in [Some(cwd_env), exe_env].into_iter().flatten() {
        if let Ok(raw) = fs::read_to_string(&p) {
            for ln in raw.lines() {
                let s = ln.trim();
                if s.is_empty() || s.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = s.split_once('=') {
                    let key = k.trim().to_string();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if !key.is_empty() && !val.is_empty() {
                        out.entry(key).or_insert(val);
                    }
                }
            }
        }
    }
    for k in [
        "TMDB_API_KEY",
        "PEXELS_API_KEY",
        "BRAVE_API_KEY",
        "SEARXNG_URL",
        "YOUTUBE_API_KEY",
        "CINECORE_COOKIES_BROWSER",
    ] {
        if let Ok(val) = env::var(k) {
            if !val.trim().is_empty() {
                out.insert(k.to_string(), val.trim().to_string());
            }
        }
    }
    out
}

use anyhow::{bail, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_CONNS_PER_HOST: usize = 2;
pub const CIRCUIT_BREAKER_THRESHOLD: u32 = 2;
pub const CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 300;
pub const DEFAULT_QUERY_CACHE_TTL_SECS: u64 = 86_400;

pub const DEFAULT_URL_CACHE_TTL_SECS: u64 = 14 * 86_400;

pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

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

// ---------------------------------------------------------------------------
// Per-Host Concurrency Semaphore (max MAX_CONNS_PER_HOST active per domain)
// ---------------------------------------------------------------------------

struct HostSlot {
    active: Mutex<usize>,
    cv: Condvar,
}

pub struct HostPermit {
    slot: Arc<HostSlot>,
}

impl Drop for HostPermit {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.slot.active.lock() {
            *guard = guard.saturating_sub(1);
            self.slot.cv.notify_one();
        }
    }
}

fn host_slots_map() -> &'static Mutex<HashMap<String, Arc<HostSlot>>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, Arc<HostSlot>>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn acquire_host_permit(domain_or_key: &str) -> HostPermit {
    let key = if domain_or_key.trim().is_empty() {
        "default".to_string()
    } else {
        domain_or_key.trim().to_ascii_lowercase()
    };
    let slot = {
        let mut map = host_slots_map().lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key)
            .or_insert_with(|| {
                Arc::new(HostSlot {
                    active: Mutex::new(0),
                    cv: Condvar::new(),
                })
            })
            .clone()
    };
    let mut guard = slot.active.lock().unwrap_or_else(|e| e.into_inner());
    while *guard >= MAX_CONNS_PER_HOST {
        guard = slot.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
    *guard += 1;
    drop(guard);
    HostPermit { slot }
}

// ---------------------------------------------------------------------------
// Circuit Breaker (2 consecutive 403/429/503/timeout failures -> 300s cooldown)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct BreakerState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
    last_reason: String,
}

fn circuit_breakers_map() -> &'static Mutex<HashMap<String, BreakerState>> {
    static BREAKERS: OnceLock<Mutex<HashMap<String, BreakerState>>> = OnceLock::new();
    BREAKERS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_circuit_open(key: &str) -> bool {
    let k = key.trim().to_ascii_lowercase();
    if k.is_empty() {
        return false;
    }
    let mut map = circuit_breakers_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = map.get_mut(&k) {
        if let Some(until) = st.open_until {
            if Instant::now() < until {
                return true;
            }
            st.open_until = None;
            st.consecutive_failures = 0;
        }
    }
    false
}

pub fn record_provider_failure(key: &str, reason: &str) {
    let k = key.trim().to_ascii_lowercase();
    if k.is_empty() {
        return;
    }
    let mut map = circuit_breakers_map().lock().unwrap_or_else(|e| e.into_inner());
    let st = map.entry(k).or_default();
    st.consecutive_failures = st.consecutive_failures.saturating_add(1);
    st.last_reason = reason.to_string();
    if st.consecutive_failures >= CIRCUIT_BREAKER_THRESHOLD {
        st.open_until = Some(Instant::now() + Duration::from_secs(CIRCUIT_BREAKER_COOLDOWN_SECS));
    }
}

pub fn record_provider_success(key: &str) {
    let k = key.trim().to_ascii_lowercase();
    if k.is_empty() {
        return;
    }
    let mut map = circuit_breakers_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = map.get_mut(&k) {
        st.consecutive_failures = 0;
        st.open_until = None;
        st.last_reason.clear();
    }
}

pub fn reset_circuit_breakers_for_test() {
    let mut map = circuit_breakers_map().lock().unwrap_or_else(|e| e.into_inner());
    map.clear();
}

// ---------------------------------------------------------------------------
// Persistent Query Cache (atomic JSON files, 24h default TTL)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedPayload<T> {
    stored_at_epoch_s: u64,
    payload: T,
}

fn now_epoch_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn query_cache_dir() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_CACHE_DIR") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let default_root = Path::new(r"C:\Users\Admin\.gemini\antigravity\scratch\cinecore\global_cache\hunter_query_cache");
    if default_root.parent().map(|p| p.exists()).unwrap_or(false) {
        default_root.to_path_buf()
    } else {
        PathBuf::from("global_cache").join("hunter_query_cache")
    }
}

fn cache_entry_path(provider: &str, query: &str) -> PathBuf {
    let norm_q: String = query.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let key = format!("{}|{}", provider.trim().to_ascii_lowercase(), norm_q);
    let id = stable_id("qc", &key);
    query_cache_dir().join(format!("{id}.json"))
}

pub fn query_cache_get<T: DeserializeOwned>(provider: &str, query: &str, ttl_secs: u64) -> Option<T> {
    let path = cache_entry_path(provider, query);
    let raw = fs::read_to_string(&path).ok()?;
    let env: CachedPayload<T> = serde_json::from_str(&raw).ok()?;
    if ttl_secs > 0 && now_epoch_s().saturating_sub(env.stored_at_epoch_s) > ttl_secs {
        return None;
    }
    Some(env.payload)
}

pub fn query_cache_put<T: Serialize>(provider: &str, query: &str, val: &T) -> Result<()> {
    let path = cache_entry_path(provider, query);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let wrapped = CachedPayload {
        stored_at_epoch_s: now_epoch_s(),
        payload: val,
    };
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, serde_json::to_string(&wrapped)?)?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Polite Domain Jitter + 14-Day URL Cache + Persistent Cookie Jar
// ---------------------------------------------------------------------------

fn cache_root_parent() -> PathBuf {
    query_cache_dir()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("global_cache"))
}

static DOMAIN_LAST_HIT: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

pub fn domain_polite_delay(domain: &str) {
    let min_ms: u64 = env::var("CINECORE_DOMAIN_JITTER_MS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1_200);
    if min_ms == 0 || domain.is_empty() || domain == "127.0.0.1" || domain == "localhost" {
        return;
    }
    let key = domain.trim().to_ascii_lowercase();
    let map = DOMAIN_LAST_HIT.get_or_init(|| Mutex::new(HashMap::new()));
    let jitter = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.subsec_nanos() % 800) as u64)
        .unwrap_or(200))
        + min_ms;
    let wait_dur = {
        let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let need = g
            .get(&key)
            .and_then(|prev| Duration::from_millis(jitter).checked_sub(now.saturating_duration_since(*prev)));
        g.insert(key, now + need.unwrap_or(Duration::ZERO));
        need
    };
    if let Some(d) = wait_dur {
        if !d.is_zero() {
            thread::sleep(d);
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CookieEntry {
    pub cookie_header: String,
    pub user_agent: String,
    pub updated_epoch_s: u64,
}

fn cookie_jar_path() -> PathBuf {
    cache_root_parent().join("cookie_jar.json")
}

pub fn cookie_jar_get(domain: &str) -> Option<CookieEntry> {
    let raw = fs::read_to_string(cookie_jar_path()).ok()?;
    let map: HashMap<String, CookieEntry> = serde_json::from_str(&raw).ok()?;
    map.get(&domain.trim().to_ascii_lowercase()).cloned()
}

pub fn cookie_jar_put(domain: &str, cookie_header: &str, user_agent: &str) -> Result<()> {
    let key = domain.trim().to_ascii_lowercase();
    if key.is_empty() || cookie_header.trim().is_empty() {
        return Ok(());
    }
    let path = cookie_jar_path();
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let mut map: HashMap<String, CookieEntry> = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    map.insert(
        key,
        CookieEntry {
            cookie_header: cookie_header.to_string(),
            user_agent: user_agent.to_string(),
            updated_epoch_s: now_epoch_s(),
        },
    );
    fs::write(&path, serde_json::to_string_pretty(&map)?)?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UrlCacheEntry {
    pub payload: String,
    pub stored_epoch_s: u64,
}

fn url_cache_path() -> PathBuf {
    cache_root_parent().join("url_cache.json")
}

pub fn url_cache_get(url: &str, ttl_secs: u64) -> Option<String> {
    let raw = fs::read_to_string(url_cache_path()).ok()?;
    let map: HashMap<String, UrlCacheEntry> = serde_json::from_str(&raw).ok()?;
    let key = stable_id("u", url.trim());
    let ent = map.get(&key)?;
    if ttl_secs > 0 && now_epoch_s().saturating_sub(ent.stored_epoch_s) > ttl_secs {
        return None;
    }
    Some(ent.payload.clone())
}

pub fn url_cache_put(url: &str, payload: &str) -> Result<()> {
    let path = url_cache_path();
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let mut map: HashMap<String, UrlCacheEntry> = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let key = stable_id("u", url.trim());
    map.insert(
        key,
        UrlCacheEntry {
            payload: payload.to_string(),
            stored_epoch_s: now_epoch_s(),
        },
    );
    fs::write(&path, serde_json::to_string(&map)?)?;
    Ok(())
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
    let domain = extract_domain(url);
    if is_circuit_open(&domain) {
        bail!("Circuit breaker open for domain {domain}");
    }
    let _permit = acquire_host_permit(&domain);
    domain_polite_delay(&domain);

    let mut cmd = Command::new("curl.exe");
    let cookie_entry = cookie_jar_get(&domain);
    let ua = cookie_entry
        .as_ref()
        .filter(|e| !e.user_agent.is_empty())
        .map(|e| e.user_agent.as_str())
        .unwrap_or_else(|| select_user_agent(url));
    let max_t = timeout_secs.max(3).min(12).to_string();
    cmd.args([
        "-sSL",
        "--connect-timeout",
        "3",
        "--max-time",
        &max_t,
        "-A",
        ua,
        "-w",
        "\n__CC_HTTP__:%{http_code}",
    ]);
    let has_explicit_cookie = headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
    if !has_explicit_cookie {
        if let Some(ce) = &cookie_entry {
            if !ce.cookie_header.is_empty() {
                cmd.arg("-H").arg(format!("Cookie: {}", ce.cookie_header));
            }
        }
    }
    if let Some(limit) = max_bytes {
        cmd.args(["--max-filesize", &limit.to_string()]);
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.arg(url);

    let out = match run_command_with_timeout(&mut cmd, Duration::from_secs(timeout_secs.max(3).min(12) + 3)) {
        Ok(o) => o,
        Err(e) => {
            record_provider_failure(&domain, &e.to_string());
            return Err(e);
        }
    };
    let marker = b"\n__CC_HTTP__:";
    let (body, http_code) = if let Some(pos) = out.stdout.windows(marker.len()).rposition(|w| w == marker) {
        let code_str = String::from_utf8_lossy(&out.stdout[pos + marker.len()..]);
        let code = code_str.trim().parse::<u16>().unwrap_or(0);
        (&out.stdout[..pos], code)
    } else {
        (out.stdout.as_slice(), if out.status.success() { 200 } else { 0 })
    };

    if !out.status.success() || http_code >= 400 || http_code == 0 {
        let err_msg = String::from_utf8_lossy(&out.stderr);
        if matches!(http_code, 403 | 429 | 503 | 0) {
            record_provider_failure(&domain, &format!("HTTP {http_code}: {}", err_msg.trim()));
        }
        bail!("HTTP fetch failed ({http_code}) for {url}: {}", err_msg.trim());
    }
    record_provider_success(&domain);
    if let Some(limit) = max_bytes {
        if (body.len() as u64) > limit {
            return Ok(body[..(limit as usize)].to_vec());
        }
    }
    Ok(body.to_vec())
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
    let domain = extract_domain(url);
    if is_circuit_open(&domain) {
        bail!("Circuit breaker open for domain {domain}");
    }
    let _permit = acquire_host_permit(&domain);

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
        "3",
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    static TEST_CACHE_MUTEX: Mutex<()> = Mutex::new(());

    #[test]
    fn host_permit_caps_concurrency_at_two() {
        let cur = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..6 {
            let cur_c = cur.clone();
            let max_c = max_seen.clone();
            handles.push(thread::spawn(move || {
                let _p = acquire_host_permit("unit-test-semaphore.local");
                let now = cur_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_c.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(35));
                cur_c.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(max_seen.load(Ordering::SeqCst) <= MAX_CONNS_PER_HOST);
    }

    #[test]
    fn circuit_breaker_trips_on_two_failures() {
        reset_circuit_breakers_for_test();
        let key = "breaker-test.example.org";
        assert!(!is_circuit_open(key));
        record_provider_failure(key, "HTTP 429");
        assert!(!is_circuit_open(key));
        record_provider_failure(key, "HTTP 429");
        assert!(is_circuit_open(key));
        record_provider_success(key);
        assert!(!is_circuit_open(key));
    }

    #[test]
    fn persistent_query_cache_roundtrips() {
        let _guard = TEST_CACHE_MUTEX.lock().unwrap();
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let tmp_dir = env::temp_dir().join(format!("cinecore_qcache_{uniq}"));
        env::set_var("CINECORE_CACHE_DIR", &tmp_dir);
        let sample = vec!["item_a".to_string(), "item_b".to_string()];
        query_cache_put("wikipedia", "Age of Empires 1997", &sample).unwrap();
        let got: Option<Vec<String>> = query_cache_get("wikipedia", "  age of   empires 1997 ", 60);
        assert_eq!(got, Some(sample));
        env::remove_var("CINECORE_CACHE_DIR");
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_clean_user_agent_url_cache_and_cookie_jar() {
        assert!(!BROWSER_USER_AGENT.contains("CineCore"));
        assert!(BROWSER_USER_AGENT.contains("Mozilla/5.0") && BROWSER_USER_AGENT.contains("Chrome/"));

        let _guard = TEST_CACHE_MUTEX.lock().unwrap();
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let tmp_dir = env::temp_dir().join(format!("cinecore_stealth_cache_{uniq}"));
        env::set_var("CINECORE_CACHE_DIR", &tmp_dir);

        let url = "https://example.org/watch?v=stealth_demo";
        let payload = "MP4_HEADER_BYTES_TEST";
        url_cache_put(url, payload).unwrap();
        assert_eq!(url_cache_get(url, DEFAULT_URL_CACHE_TTL_SECS), Some(payload.to_string()));

        cookie_jar_put("example.org", "session_id=abc123; theme=dark", BROWSER_USER_AGENT).unwrap();
        let got_cookie = cookie_jar_get("example.org").unwrap();
        assert!(got_cookie.cookie_header.contains("session_id=abc123"));

        env::remove_var("CINECORE_CACHE_DIR");
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

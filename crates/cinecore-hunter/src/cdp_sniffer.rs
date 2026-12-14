use crate::firewall::is_clean_media_url;
use crate::net::{cookie_jar_put, extract_domain, query_cache_dir};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdpMediaHit {
    pub media_url: String,
    pub kind: String, // "video" | "photo"
    pub content_type: String,
    pub content_length: u64,
    pub page_url: String,
    pub referer: String,
    pub cookies: String,
    pub ephemeral: bool,
}

pub fn is_ephemeral_signed_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    if let Some((_, qs)) = low.split_once('?') {
        return [
            "exp=",
            "expires=",
            "expire=",
            "signature=",
            "sig=",
            "token=",
            "policy=",
            "x-amz-expires=",
            "x-goog-expires=",
            "hdnts=",
        ]
        .iter()
        .any(|k| qs.contains(k));
    }
    false
}

fn resolve_chrome_bin() -> Result<PathBuf> {
    if let Ok(p) = env::var("CINECORE_CHROME") {
        let trimmed = p.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
    }
    bail!("Headless Chrome or Edge not found. Set CINECORE_CHROME to chrome.exe/msedge.exe.")
}

struct ChromeProcGuard {
    child: Child,
}

impl Drop for ChromeProcGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pick_free_port() -> Result<u16> {
    let base_off = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u16)
        .unwrap_or(0))
        % 800;
    for i in 0..800u16 {
        let port = 19800 + ((base_off + i) % 800);
        if TcpListener::bind(("127.0.0.1", port)).is_ok()
            && TcpListener::bind(("::1", port)).is_ok()
        {
            return Ok(port);
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").context("Bind ephemeral CDP port")?;
    Ok(listener.local_addr()?.port())
}

fn http_get_local(port: u16, path: &str) -> Result<String> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    stream.set_read_timeout(Some(Duration::from_millis(1200)))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes())?;
    let mut hdr = Vec::with_capacity(512);
    let mut one = [0u8; 1];
    while hdr.len() < 8192 {
        match stream.read_exact(&mut one) {
            Ok(()) => {
                hdr.push(one[0]);
                if hdr.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) if !hdr.is_empty() => break,
            Err(e) => return Err(e.into()),
        }
    }
    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}

fn wait_for_ws_path(port: u16, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(body) = http_get_local(port, "/json/list") {
            if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&body) {
                if let Some(ws_url) = arr
                    .iter()
                    .find(|v| v["type"].as_str() == Some("page"))
                    .or_else(|| arr.first())
                    .and_then(|v| v["webSocketDebuggerUrl"].as_str())
                {
                    if let Some(idx) = ws_url.find("/devtools/") {
                        return Ok(ws_url[idx..].to_string());
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(120));
    }
    bail!("Timed out waiting for Chrome DevTools /json/list on port {port}")
}

fn connect_ws(port: u16, ws_path: &str) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let req = format!(
        "GET {ws_path} HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes())?;
    let mut hdr = Vec::with_capacity(512);
    let mut b = [0u8; 1];
    while hdr.len() < 8192 {
        stream.read_exact(&mut b)?;
        hdr.push(b[0]);
        if hdr.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    if !String::from_utf8_lossy(&hdr).starts_with("HTTP/1.1 101") {
        bail!("CDP WebSocket upgrade failed");
    }
    Ok(stream)
}

fn ws_send_text(stream: &mut TcpStream, txt: &str) -> Result<()> {
    let payload = txt.as_bytes();
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.push(0x81);
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | (len as u8));
    } else if len <= 65535 {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mask = [0x37u8, 0xFA, 0x21, 0x3D];
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i & 3]);
    }
    stream.write_all(&frame)?;
    Ok(())
}

fn ws_recv_next(stream: &mut TcpStream) -> std::result::Result<String, std::io::Error> {
    let mut msg_buf = Vec::new();
    let mut reading = false;
    loop {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head)?;
        let fin = (head[0] & 0x80) != 0;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        let mut len = (head[1] & 0x7f) as u64;
        if len == 126 {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext)?;
            len = u16::from_be_bytes(ext) as u64;
        } else if len == 127 {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext)?;
            len = u64::from_be_bytes(ext);
        }
        let mut mask = [0u8; 4];
        if masked {
            stream.read_exact(&mut mask)?;
        }
        let mut payload = vec![0u8; len as usize];
        if !payload.is_empty() {
            stream.read_exact(&mut payload)?;
            if masked {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i & 3];
                }
            }
        }
        match opcode {
            0x8 => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed")),
            0x9 => {
                // Best effort Pong
                let _ = stream.write_all(&[0x8A, 0x80, 0, 0, 0, 0]);
            }
            0x1 => {
                msg_buf.clear();
                msg_buf.extend_from_slice(&payload);
                reading = true;
                if fin {
                    return Ok(String::from_utf8_lossy(&msg_buf).to_string());
                }
            }
            0x0 if reading => {
                msg_buf.extend_from_slice(&payload);
                if fin {
                    return Ok(String::from_utf8_lossy(&msg_buf).to_string());
                }
            }
            _ => {}
        }
    }
}

fn send_cdp_cmd(stream: &mut TcpStream, id: &mut u64, method: &str, params: Value) -> Result<u64> {
    *id += 1;
    let cur = *id;
    let req = json!({ "id": cur, "method": method, "params": params });
    ws_send_text(stream, &req.to_string())?;
    Ok(cur)
}

fn classify_network_response(
    url: &str,
    mime: &str,
    content_length: u64,
) -> Option<&'static str> {
    if !is_clean_media_url(url) {
        return None;
    }
    let ulow = url.to_ascii_lowercase();
    let mlow = mime.to_ascii_lowercase();
    let is_video_mime = mlow.contains("video/mp4")
        || mlow.contains("video/webm")
        || mlow.contains("application/vnd.apple.mpegurl")
        || mlow.contains("application/x-mpegurl")
        || mlow.contains("application/dash+xml");
    let is_video_ext = ulow.contains(".mp4")
        || ulow.contains(".m3u8")
        || ulow.contains(".mpd")
        || ulow.contains(".webm");
    if is_video_mime || is_video_ext {
        return Some("video");
    }
    let is_img_mime = mlow.starts_with("image/jpeg")
        || mlow.starts_with("image/jpg")
        || mlow.starts_with("image/webp")
        || mlow.starts_with("image/png");
    let is_img_ext =
        ulow.ends_with(".jpg") || ulow.ends_with(".jpeg") || ulow.ends_with(".webp") || ulow.ends_with(".png");
    if (is_img_mime || is_img_ext) && (content_length == 0 || content_length >= 50_000) {
        if content_length >= 50_000 || ulow.contains("1080") || ulow.contains("large") || ulow.contains("orig") {
            return Some("photo");
        }
    }
    None
}

/// Real Chrome/Edge CDP Network Interception Sniffer:
/// Opens `page_url` with ads/fonts/CSS blocked, auto-scrolls & triggers `<video>` play,
/// intercepts real `.mp4`/`.m3u8`/HD images via `Network.responseReceived`, and caches cookies.
pub fn cdp_sniff_page_media(page_url: &str, timeout_secs: u64) -> Result<Vec<CdpMediaHit>> {
    let chrome = resolve_chrome_bin()?;
    let port = pick_free_port()?;
    let profile_dir = query_cache_dir()
        .parent()
        .unwrap_or(Path::new("global_cache"))
        .join("cdp_profile");
    let _ = fs::create_dir_all(&profile_dir);

    let child = Command::new(&chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--mute-audio",
            "--disable-blink-features=AutomationControlled",
            "--disable-background-networking",
            &format!("--remote-debugging-port={port}"),
            &format!("--user-data-dir={}", profile_dir.display()),
            "--window-size=1366,768",
            "about:blank",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Failed to spawn Chrome for cdp_sniff_page_media")?;
    let _guard = ChromeProcGuard { child };

    let ws_path = wait_for_ws_path(port, Duration::from_secs(10))?;
    let mut ws = connect_ws(port, &ws_path)?;
    let mut id = 0u64;

    let _ = send_cdp_cmd(&mut ws, &mut id, "Network.enable", json!({}))?;
    let _ = send_cdp_cmd(
        &mut ws,
        &mut id,
        "Network.setBlockedURLs",
        json!({
            "urls": [
                "*.woff", "*.woff2", "*.ttf", "*.css",
                "*doubleclick*", "*google-analytics*", "*googletagmanager*",
                "*googlesyndication*", "*facebook.net*"
            ]
        }),
    )?;
    let _ = send_cdp_cmd(&mut ws, &mut id, "Page.enable", json!({}))?;
    let _ = send_cdp_cmd(&mut ws, &mut id, "Page.navigate", json!({ "url": page_url }))?;

    let budget = Duration::from_secs(timeout_secs.clamp(4, 30));
    let start = Instant::now();
    let mut interacted = false;
    let mut cookie_req_id: Option<u64> = None;
    let mut cookie_header = String::new();
    let mut hits: Vec<CdpMediaHit> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    while start.elapsed() < budget {
        if !interacted && start.elapsed() >= Duration::from_millis(2_200) {
            interacted = true;
            let js = r#"
                try {
                  window.scrollTo(0, document.body.scrollHeight * 0.45);
                  document.querySelectorAll('video').forEach(v => { v.muted = true; try { v.play(); } catch(e){} });
                  document.querySelectorAll('[class*="play"], button[aria-label*="Play"]').forEach(b => { try { b.click(); } catch(e){} });
                } catch(e) {}
            "#;
            let _ = send_cdp_cmd(&mut ws, &mut id, "Runtime.evaluate", json!({ "expression": js }));
        }
        if interacted && cookie_req_id.is_none() && start.elapsed() >= budget.saturating_sub(Duration::from_millis(1200)) {
            cookie_req_id = send_cdp_cmd(&mut ws, &mut id, "Network.getCookies", json!({ "urls": [page_url] })).ok();
        }

        match ws_recv_next(&mut ws) {
            Ok(msg) => {
                let Ok(v) = serde_json::from_str::<Value>(&msg) else {
                    continue;
                };
                if let Some(cid) = cookie_req_id {
                    if v.get("id").and_then(|x| x.as_u64()) == Some(cid) {
                        if let Some(arr) = v.pointer("/result/cookies").and_then(|x| x.as_array()) {
                            let pairs: Vec<String> = arr
                                .iter()
                                .filter_map(|c| {
                                    let n = c["name"].as_str()?;
                                    let val = c["value"].as_str()?;
                                    Some(format!("{n}={val}"))
                                })
                                .collect();
                            cookie_header = pairs.join("; ");
                            if !cookie_header.is_empty() {
                                let dom = extract_domain(page_url);
                                let _ = cookie_jar_put(&dom, &cookie_header, crate::net::BROWSER_USER_AGENT);
                            }
                        }
                        break;
                    }
                }
                if v.get("method").and_then(|x| x.as_str()) == Some("Network.responseReceived") {
                    if let Some(resp) = v.pointer("/params/response") {
                        let url = resp["url"].as_str().unwrap_or("");
                        let mime = resp["mimeType"].as_str().unwrap_or("");
                        let clen = resp
                            .pointer("/headers/content-length")
                            .or_else(|| resp.pointer("/headers/Content-Length"))
                            .and_then(|x| x.as_str())
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .or_else(|| resp["encodedDataLength"].as_u64())
                            .unwrap_or(0);
                        if let Some(kind) = classify_network_response(url, mime, clen) {
                            if seen_urls.insert(url.to_string()) {
                                hits.push(CdpMediaHit {
                                    media_url: url.to_string(),
                                    kind: kind.to_string(),
                                    content_type: mime.to_string(),
                                    content_length: clen,
                                    page_url: page_url.to_string(),
                                    referer: page_url.to_string(),
                                    cookies: cookie_header.clone(),
                                    ephemeral: is_ephemeral_signed_url(url),
                                });
                            }
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {
                if start.elapsed() >= budget.saturating_sub(Duration::from_millis(900)) && cookie_req_id.is_none() {
                    cookie_req_id = send_cdp_cmd(&mut ws, &mut id, "Network.getCookies", json!({ "urls": [page_url] })).ok();
                }
            }
            Err(_) => break,
        }
    }

    if !cookie_header.is_empty() {
        for h in &mut hits {
            if h.cookies.is_empty() {
                h.cookies = cookie_header.clone();
            }
        }
    }
    hits.sort_by(|a, b| {
        let av = if a.kind == "video" { 1 } else { 0 };
        let bv = if b.kind == "video" { 1 } else { 0 };
        bv.cmp(&av).then_with(|| b.content_length.cmp(&a.content_length))
    });
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ephemeral_signed_url_detector_catches_tokens() {
        assert!(is_ephemeral_signed_url("https://cdn.example.com/v.mp4?expires=1739999&sig=abc"));
        assert!(is_ephemeral_signed_url("https://s3.example.com/v.mp4?X-Amz-Expires=300&X-Amz-Signature=123"));
        assert!(!is_ephemeral_signed_url("https://assets.mixkit.co/videos/preview/mixkit-ocean-123-720.mp4"));
    }
}

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WordEvent {
    pub word: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HtmlRenderOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_s: f64,
    pub transparent: bool,
    #[serde(default)]
    pub word_events: Vec<WordEvent>,
}

impl Default for HtmlRenderOptions {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 30,
            duration_s: 3.5,
            transparent: false,
            word_events: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HtmlRenderReport {
    pub out_path: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: usize,
    pub transparent: bool,
}

pub fn resolve_chrome_bin() -> Result<PathBuf> {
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
    bail!("Headless Chrome or Edge not found. Set CINECORE_CHROME env var to chrome.exe/msedge.exe.")
}

struct ChromeGuard {
    child: Child,
    user_data_dir: PathBuf,
}

impl Drop for ChromeGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.user_data_dir);
    }
}

fn pick_free_port() -> Result<u16> {
    // Prefer safe user-space range below Windows Hyper-V/WinNAT ephemeral exclusions (49152..65535)
    // and ensure BOTH IPv4 127.0.0.1 and IPv6 ::1 can bind cleanly.
    let base_off = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u16)
        .unwrap_or(0))
        % 800;
    for i in 0..800u16 {
        let port = 19200 + ((base_off + i) % 800);
        if TcpListener::bind(("127.0.0.1", port)).is_ok()
            && TcpListener::bind(("::1", port)).is_ok()
        {
            return Ok(port);
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").context("Bind ephemeral port")?;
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
            Err(e) if !hdr.is_empty() && (e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock) => {
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }

    let hdr_str = String::from_utf8_lossy(&hdr);
    let content_len: Option<usize> = hdr_str
        .lines()
        .find_map(|line| {
            let low = line.to_ascii_lowercase();
            low.strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<usize>().ok())
        });

    if let Some(len) = content_len {
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body)?;
        return Ok(String::from_utf8_lossy(&body).to_string());
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) if !body.is_empty() && (e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock) => {
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}

fn wait_for_cdp_ws_path(port: u16, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    let mut last_err = String::new();
    while Instant::now() < deadline {
        match http_get_local(port, "/json/list") {
            Ok(body) => {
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
            Err(e) => last_err = e.to_string(),
        }
        thread::sleep(Duration::from_millis(120));
    }
    bail!("Timed out waiting for Chrome DevTools /json/list on port {port}: {last_err}")
}

fn connect_cdp_websocket(port: u16, ws_path: &str) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .with_context(|| format!("Connect CDP WebSocket 127.0.0.1:{port}{ws_path}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;

    let req = format!(
        "GET {ws_path} HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes())?;

    // Read HTTP response header 1 byte at a time so zero WebSocket frame bytes are pre-consumed.
    let mut hdr = Vec::with_capacity(512);
    let mut b = [0u8; 1];
    while hdr.len() < 8192 {
        stream.read_exact(&mut b)?;
        hdr.push(b[0]);
        if hdr.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let hdr_str = String::from_utf8_lossy(&hdr);
    if !hdr_str.starts_with("HTTP/1.1 101") {
        bail!("CDP WebSocket handshake failed: {hdr_str}");
    }
    Ok(stream)
}

fn ws_send_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<()> {
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.push(0x80 | (opcode & 0x0f));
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
    for (i, byte) in payload.iter().enumerate() {
        frame.push(byte ^ mask[i & 3]);
    }
    stream.write_all(&frame)?;
    Ok(())
}

fn ws_recv_text(stream: &mut TcpStream) -> Result<String> {
    let mut msg_buf: Vec<u8> = Vec::new();
    let mut reading_text = false;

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
            0x8 => bail!("CDP WebSocket closed by Chrome"),
            0x9 => {
                // Ping -> Pong
                ws_send_frame(stream, 0xA, &payload)?;
            }
            0xA => {} // Pong -> ignore
            0x1 => {
                msg_buf.clear();
                msg_buf.extend_from_slice(&payload);
                reading_text = true;
                if fin {
                    return Ok(String::from_utf8_lossy(&msg_buf).to_string());
                }
            }
            0x0 if reading_text => {
                msg_buf.extend_from_slice(&payload);
                if fin {
                    return Ok(String::from_utf8_lossy(&msg_buf).to_string());
                }
            }
            _ => {}
        }
    }
}

fn cdp_call(stream: &mut TcpStream, msg_id: &mut u64, method: &str, params: Value) -> Result<Value> {
    *msg_id += 1;
    let id = *msg_id;
    let req = json!({
        "id": id,
        "method": method,
        "params": params,
    });
    ws_send_frame(stream, 0x1, req.to_string().as_bytes())?;

    loop {
        let txt = ws_recv_text(stream)?;
        let val: Value = match serde_json::from_str(&txt) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if val.get("id").and_then(|x| x.as_u64()) == Some(id) {
            if let Some(err) = val.get("error") {
                bail!("CDP {method} error: {err}");
            }
            if let Some(exc) = val["result"].get("exceptionDetails") {
                bail!("Scene script error in {method}: {}", exc["text"]);
            }
            return Ok(val.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if bytes.len() % 4 != 0 {
        bail!("Invalid base64 length");
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let a = val(chunk[0]).ok_or_else(|| anyhow::anyhow!("Invalid base64 char"))?;
        let b = val(chunk[1]).ok_or_else(|| anyhow::anyhow!("Invalid base64 char"))?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or_else(|| anyhow::anyhow!("Invalid base64 char"))?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or_else(|| anyhow::anyhow!("Invalid base64 char"))?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

fn to_file_url(path: &Path) -> Result<String> {
    let abs = fs::canonicalize(path).with_context(|| format!("Canonicalize {}", path.display()))?;
    let clean = abs.to_string_lossy().replace("\\\\?\\", "").replace('\\', "/");
    let encoded = clean.replace('%', "%25").replace(' ', "%20")
        .replace('#', "%23").replace('?', "%3F");
    if encoded.starts_with('/') {
        Ok(format!("file://{encoded}"))
    } else {
        Ok(format!("file:///{encoded}"))
    }
}

/// Incomplete exports can have a valid container and still be missing most frames.
pub fn complete_video(path: &Path, seconds: f64, fps: u32) -> bool {
    if !path.is_file() || fps == 0 || !(0.0..=86400.0).contains(&seconds) {
        return false;
    }
    let Ok(probe) = Command::new("ffprobe")
        .args(["-v","error","-select_streams","v:0","-show_entries",
               "stream=duration:format=duration","-of","json"])
        .arg(path).output() else { return false; };
    if !probe.status.success() {return false;}
    let Ok(info) = serde_json::from_slice::<Value>(&probe.stdout) else {return false;};
    let Some(video) = info["streams"].get(0) else {return false;};
    video["duration"].as_str().or_else(|| info["format"]["duration"].as_str())
        .and_then(|v| v.parse::<f64>().ok())
        .is_some_and(|duration| duration > 0. && (duration - seconds).abs() <= 1.0 / fps as f64 + 0.001)
}

/// Open a Chrome CDP session ready to step `window.renderFrame(...)` and capture frames.
struct CdpSession {
    _guard: ChromeGuard,
    ws: TcpStream,
    msg_id: u64,
    width: u32,
    height: u32,
    fps: u32,
    dur_s: f64,
    total_frames: usize,
}

fn open_cdp_session(html_path: &Path, opts: &HtmlRenderOptions) -> Result<CdpSession> {
    if !html_path.is_file() {
        bail!("HTML scene file missing: {}", html_path.display());
    }
    let w = opts.width.clamp(320, 3840);
    let h = opts.height.clamp(240, 2160);
    let fps = opts.fps.clamp(1, 60);
    let dur_s = opts.duration_s.clamp(0.4, 30.0);
    let total_frames = ((dur_s * fps as f64).round() as usize).max(2);

    let chrome_bin = resolve_chrome_bin()?;
    let port = pick_free_port()?;
    let uniq = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let user_data_dir = env::temp_dir().join(format!("cinecore_cdp_{uniq}"));
    fs::create_dir_all(&user_data_dir)?;

    let mut chrome_cmd = Command::new(&chrome_bin);
    chrome_cmd
        .args([
            "--headless=new",
            &format!("--remote-debugging-port={port}"),
            "--remote-allow-origins=*",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu-sandbox",
            "--disable-background-networking",
            "--hide-scrollbars",
            "--mute-audio",
            &format!("--window-size={w},{h}"),
            "--force-device-scale-factor=1",
            &format!("--user-data-dir={}", user_data_dir.display()),
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let child = chrome_cmd.spawn().with_context(|| {
        format!("Failed to launch Headless Chrome: {}", chrome_bin.display())
    })?;
    let guard = ChromeGuard {
        child,
        user_data_dir,
    };

    let ws_path = wait_for_cdp_ws_path(port, Duration::from_secs(8))?;
    let mut ws = connect_cdp_websocket(port, &ws_path)?;
    let mut msg_id = 0u64;

    cdp_call(&mut ws, &mut msg_id, "Page.enable", json!({}))?;
    cdp_call(&mut ws, &mut msg_id, "Runtime.enable", json!({}))?;
    cdp_call(
        &mut ws,
        &mut msg_id,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": w,
            "height": h,
            "deviceScaleFactor": 1.0,
            "mobile": false
        }),
    )?;

    if opts.transparent {
        cdp_call(
            &mut ws,
            &mut msg_id,
            "Emulation.setDefaultBackgroundColorOverride",
            json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0.0 } }),
        )?;
    }

    let url = to_file_url(html_path)?;
    cdp_call(&mut ws, &mut msg_id, "Page.navigate", json!({ "url": url }))?;

    // Do not accept the previous about:blank document as a completed load.
    let mut loaded = false;
    for _ in 0..80 {
        let r = cdp_call(
            &mut ws,
            &mut msg_id,
            "Runtime.evaluate",
            json!({
                "expression": "location.protocol === 'file:' && document.readyState === 'complete'",
                "returnByValue": true
            }),
        )?;
        if r.pointer("/result/value").and_then(|v| v.as_bool()) == Some(true) {
            loaded = true;
            break;
        }
        thread::sleep(Duration::from_millis(60));
    }
    if !loaded {
        bail!("Scene did not finish loading: {}", html_path.display());
    }
    cdp_call(
        &mut ws,
        &mut msg_id,
        "Runtime.evaluate",
        json!({
            "expression": "(async () => { if (document.fonts && document.fonts.ready) { await document.fonts.ready; } return true; })()",
            "awaitPromise": true,
            "returnByValue": true
        }),
    )?;

    let words_json = serde_json::to_string(&opts.word_events)?;
    cdp_call(
        &mut ws,
        &mut msg_id,
        "Runtime.evaluate",
        json!({
            "expression": format!("window.__CINECORE_WORD_EVENTS__ = {words_json}; true"),
            "returnByValue": true
        }),
    )?;

    Ok(CdpSession {
        _guard: guard,
        ws,
        msg_id,
        width: w,
        height: h,
        fps,
        dur_s,
        total_frames,
    })
}

fn capture_cdp_frame(
    sess: &mut CdpSession,
    t_sec: f64,
    progress: f64,
    idx: usize,
    total_frames: usize,
    jpeg_fast: bool,
) -> Result<Vec<u8>> {
    let t_ms = t_sec * 1000.0;
    let step_js = format!(
        "(async () => {{\
           const tMs = {t_ms:.4}, tSec = {t_sec:.6}, p = {progress:.6};\
           for (const a of document.getAnimations()) {{ a.pause(); a.currentTime = tMs; }}\
           if (typeof window.renderFrame === 'function') {{ await window.renderFrame(tSec, p, {idx}, {total_frames}, window.__CINECORE_WORD_EVENTS__ || []); }}\
           await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));\
           return true;\
         }})()"
    );
    cdp_call(
        &mut sess.ws,
        &mut sess.msg_id,
        "Runtime.evaluate",
        json!({
            "expression": step_js,
            "awaitPromise": true,
            "returnByValue": true
        }),
    )?;
    let shot = cdp_call(
        &mut sess.ws,
        &mut sess.msg_id,
        "Page.captureScreenshot",
        if jpeg_fast {
            json!({ "format": "jpeg", "quality": 96, "fromSurface": true })
        } else {
            json!({ "format": "png", "fromSurface": true, "optimizeForSpeed": true })
        },
    )?;
    let b64 = shot["data"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing screenshot data from Chrome CDP"))?;
    decode_base64(b64)
}

/// Render a fast 3-frame `[Start 15% | Mid 55% | End 88%]` visual QC strip PNG via Chrome CDP (~1-2s).
pub fn render_html_preview_strip(
    html_path: &Path,
    out_png: &Path,
    opts: &HtmlRenderOptions,
) -> Result<HtmlRenderReport> {
    if let Some(p) = out_png.parent() {
        fs::create_dir_all(p)?;
    }
    let mut sess = open_cdp_session(html_path, opts)?;
    let sample_ps = [0.15f64, 0.55f64, 0.88f64];
    let uniq = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let scratch = env::temp_dir().join(format!("cinecore_strip_{uniq}"));
    fs::create_dir_all(&scratch)?;

    let total_f = sess.total_frames;
    let dur_s = sess.dur_s;
    let mut frame_paths = Vec::with_capacity(3);
    for (k, p) in sample_ps.iter().enumerate() {
        let t_sec = dur_s * *p;
        let idx = ((total_f.saturating_sub(1)) as f64 * *p).round() as usize;
        let png = capture_cdp_frame(&mut sess, t_sec, *p, idx, total_f, false)?;
        let fp = scratch.join(format!("f{k}.png"));
        fs::write(&fp, png)?;
        frame_paths.push(fp);
    }

    let strip_w = if sess.height > sess.width { 1200 } else { 1920 };
    let filter = if opts.transparent {
        format!(
            "[0:v][1:v][2:v]hstack=inputs=3,scale={strip_w}:-2:flags=lanczos[fg];\
             color=c=#0f172a:s=64x64:d=1[bg0];\
             [bg0][fg]scale2ref[bg][fgr];\
             [bg]drawgrid=width=28:height=28:color=#1e293b@0.9:t=1[grid];\
             [grid][fgr]overlay=0:0:shortest=1"
        )
    } else {
        format!("[0:v][1:v][2:v]hstack=inputs=3,scale={strip_w}:-2:flags=lanczos")
    };

    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&frame_paths[0])
        .arg("-i")
        .arg(&frame_paths[1])
        .arg("-i")
        .arg(&frame_paths[2])
        .args(["-filter_complex", &filter, "-frames:v", "1"])
        .arg(out_png)
        .output()
        .context("Failed to spawn ffmpeg for 3-frame preview strip")?;
    let _ = fs::remove_dir_all(&scratch);
    if !out.status.success() {
        bail!(
            "FFmpeg 3-frame strip failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    Ok(HtmlRenderReport {
        out_path: out_png.to_string_lossy().to_string(),
        width: sess.width,
        height: sess.height,
        fps: sess.fps,
        frames: 3,
        transparent: opts.transparent,
    })
}

/// Pure-Rust Headless Chrome CDP -> FFmpeg image2pipe renderer for deterministic HTML5/SVG 1080p60 motion graphics.
pub fn render_html_to_video(
    html_path: &Path,
    out_path: &Path,
    opts: &HtmlRenderOptions,
) -> Result<HtmlRenderReport> {
    if let Some(p) = out_path.parent() {
        fs::create_dir_all(p)?;
    }

    let mut sess = open_cdp_session(html_path, opts)?;
    let w = sess.width;
    let h = sess.height;
    let fps = sess.fps;
    let total_frames = sess.total_frames;

    let uniq = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let extension = out_path.extension().and_then(|e| e.to_str()).context("GFX needs a file extension")?;
    let staged = out_path.with_file_name(format!(".cinecore-{uniq}.partial.{extension}"));
    struct PendingRender(PathBuf);
    impl Drop for PendingRender {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _pending = PendingRender(staged.clone());
    let fast = !opts.transparent && env::var("CINECORE_FAST_GFX").is_ok_and(|v| v == "1");
    let mut ff_cmd = Command::new("ffmpeg");
    ff_cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "image2pipe",
        "-vcodec",
        if fast { "mjpeg" } else { "png" },
        "-framerate",
        &fps.to_string(),
        "-i",
        "pipe:0",
    ]);

    if opts.transparent {
        ff_cmd.args([
            "-c:v",
            "libvpx-vp9",
            "-pix_fmt",
            "yuva420p",
            "-auto-alt-ref",
            "0",
            "-crf",
            "24",
            "-b:v",
            "0",
        ]);
    } else {
        ff_cmd.args([
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-preset",
            "fast",
            "-movflags",
            "+faststart",
        ]);
    }
    ff_cmd
        .arg(&staged)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut ff_child = ff_cmd.spawn().context("Failed to spawn ffmpeg for HTML GFX pipe")?;
    let mut ff_stdin = ff_child.stdin.take().unwrap();
    let ff_stderr = ff_child.stderr.take().unwrap();
    let stderr_handle = thread::spawn(move || {
        let mut s = String::new();
        let mut r = ff_stderr;
        let _ = r.read_to_string(&mut s);
        s
    });

    let capture = (|| -> Result<()> {
    for idx in 0..total_frames {
        let t_sec = idx as f64 / fps as f64;
        let progress = if total_frames > 1 {
            idx as f64 / (total_frames - 1) as f64
        } else {
            1.0
        };

        let bytes = capture_cdp_frame(&mut sess, t_sec, progress, idx, total_frames, fast)?;
        ff_stdin.write_all(&bytes)?;
    }

        Ok(())
    })();
    if capture.is_err() {
        let _ = ff_child.kill();
    }
    drop(ff_stdin);
    let status = ff_child.wait()?;
    let stderr_txt = stderr_handle.join().unwrap_or_default();
    capture.context("Could not render the complete HTML scene")?;
    if !status.success() {
        bail!("FFmpeg HTML GFX encode failed: {stderr_txt}");
    }
    let sz = fs::metadata(&staged)?.len();
    if sz < 4096 {
        bail!("Rendered HTML GFX output too small ({sz} bytes)");
    }

    if !complete_video(&staged, total_frames as f64 / fps as f64, fps) {
        bail!("GFX output duration does not match the requested frame count");
    }
    fs::rename(&staged, out_path).context("Finalize GFX output")?;

    Ok(HtmlRenderReport {
        out_path: out_path.to_string_lossy().to_string(),
        width: w,
        height: h,
        fps,
        frames: total_frames,
        transparent: opts.transparent,
    })
}

use crate::net::{http_get_text, resolve_url, run_command_with_timeout};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const FRAME_RGB384_BYTES: usize = 384 * 384 * 3;

#[derive(Debug, Clone)]
pub struct RamProbeConfig {
    pub min_short_side: u32,
    pub min_duration_s: f64,
    pub max_frames: usize,
}

impl Default for RamProbeConfig {
    fn default() -> Self {
        Self {
            min_short_side: 240,
            min_duration_s: 1.5,
            max_frames: 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RamProbeResult {
    pub url: String,
    pub sample_url: String,
    pub width: u32,
    pub height: u32,
    pub duration_s: f64,
    pub physics_pass: bool,
    pub reject_reason: String,
    pub resolution_penalty: f64,
    #[serde(skip)]
    pub frames_rgb384: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RamFilterVerdict {
    pub url: String,
    pub pass: bool,
    #[serde(default)]
    pub reject_reason: String,
    #[serde(default)]
    pub topic_sim: f64,
    #[serde(default)]
    pub cue_sim: f64,
    #[serde(default)]
    pub trash_diff: f64,
    #[serde(default)]
    pub luma: f64,
    #[serde(default)]
    pub blur_var: f64,
    #[serde(default)]
    pub has_corner_bug: bool,
    #[serde(default)]
    pub resolution_penalty: f64,
    #[serde(default)]
    pub combined_score: f64,
    #[serde(default)]
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct M3u8ProbeSummary {
    pub is_master: bool,
    pub selected_variant_url: Option<String>,
    pub width: u32,
    pub height: u32,
    pub total_duration_s: f64,
    pub segment_urls: Vec<String>,
}

pub fn compute_resolution_penalty(width: u32, height: u32) -> f64 {
    if width == 0 || height == 0 {
        return 0.0;
    }
    let short_side = width.min(height);
    if short_side >= 1080 {
        0.0
    } else if short_side >= 720 {
        -0.35
    } else if short_side >= 480 {
        -0.90
    } else if short_side >= 360 {
        -1.80
    } else {
        -3.00
    }
}

pub fn passes_relaxed_physics_gate(
    width: u32,
    height: u32,
    duration_s: f64,
    min_short_side: u32,
    min_duration_s: f64,
) -> std::result::Result<(), String> {
    if width == 0 || height == 0 {
        return Err(format!("Zero resolution ({width}x{height})"));
    }
    let short_side = width.min(height);
    if short_side < min_short_side.max(240) {
        return Err(format!(
            "Resolution {width}x{height} below short_side {}",
            min_short_side.max(240)
        ));
    }
    let aspect = (width as f64) / (height as f64);
    if !(0.35..=3.80).contains(&aspect) {
        return Err(format!("Extreme aspect ratio {aspect:.2} ({width}x{height})"));
    }
    if duration_s > 0.0 && duration_s < min_duration_s {
        return Err(format!("Duration {duration_s:.2}s < {min_duration_s:.2}s"));
    }
    Ok(())
}

pub fn parse_m3u8_manifest(base_url: &str, text: &str) -> M3u8ProbeSummary {
    let mut out = M3u8ProbeSummary::default();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return out;
    }

    if lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF:")) {
        out.is_master = true;
        let mut best: Option<(u32, u32, String)> = None;
        for i in 0..lines.len() {
            if let Some(rest) = lines[i].strip_prefix("#EXT-X-STREAM-INF:") {
                let mut w = 0u32;
                let mut h = 0u32;
                for part in rest.split(',') {
                    if let Some(res) = part.trim().strip_prefix("RESOLUTION=") {
                        if let Some((ws, hs)) = res.split_once('x') {
                            w = ws.trim().parse().unwrap_or(0);
                            h = hs.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if let Some(next_line) = lines.get(i + 1) {
                    if !next_line.starts_with('#') {
                        if let Some(abs) = resolve_url(base_url, next_line) {
                            let short = w.min(h);
                            let take = match &best {
                                None => true,
                                Some((bw, bh, _)) => {
                                    let bshort = (*bw).min(*bh);
                                    if short <= 1080 && bshort > 1080 {
                                        true
                                    } else if short > 1080 && bshort <= 1080 {
                                        false
                                    } else {
                                        short > bshort
                                    }
                                }
                            };
                            if take {
                                best = Some((w, h, abs));
                            }
                        }
                    }
                }
            }
        }
        if let Some((w, h, u)) = best {
            out.width = w;
            out.height = h;
            out.selected_variant_url = Some(u);
        }
        return out;
    }

    for i in 0..lines.len() {
        if let Some(rest) = lines[i].strip_prefix("#EXTINF:") {
            if let Some(dur_tok) = rest.split(',').next() {
                if let Ok(d) = dur_tok.trim().parse::<f64>() {
                    out.total_duration_s += d.max(0.0);
                }
            }
        } else if !lines[i].starts_with('#') {
            if let Some(abs) = resolve_url(base_url, lines[i]) {
                out.segment_urls.push(abs);
            }
        }
    }
    out
}

fn ffprobe_remote_stream(url: &str) -> Result<(u32, u32, f64)> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-rw_timeout",
        "5000000",
        "-show_entries",
        "stream=codec_type,width,height:format=duration",
        "-of",
        "json",
        url,
    ]);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(9))
        .with_context(|| format!("ffprobe remote timeout/failure on {url}"))?;
    if !out.status.success() {
        bail!(
            "ffprobe remote failed for {url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let mut width = 0u32;
    let mut height = 0u32;
    if let Some(streams) = v.get("streams").and_then(|s| s.as_array()) {
        for st in streams {
            if st.get("codec_type").and_then(|c| c.as_str()) == Some("video") && width == 0 {
                width = st.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                height = st.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
    }
    let dur = v
        .pointer("/format/duration")
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    Ok((width, height, dur))
}

pub fn probe_stream_metadata_in_ram(url: &str, cfg: &RamProbeConfig) -> Result<RamProbeResult> {
    let low = url.trim().to_ascii_lowercase();
    let path_only = low.split(['?', '#']).next().unwrap_or(&low);
    let mut sample_url = url.trim().to_string();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut dur_s = 0.0f64;

    if path_only.ends_with(".m3u8") {
        let m3u8_txt = http_get_text(url, &[], 5, Some(262_144))?;
        let mut parsed = parse_m3u8_manifest(url, &m3u8_txt);
        if parsed.is_master {
            if let Some(var_url) = parsed.selected_variant_url.clone() {
                width = parsed.width;
                height = parsed.height;
                sample_url = var_url.clone();
                if let Ok(var_txt) = http_get_text(&var_url, &[], 5, Some(262_144)) {
                    parsed = parse_m3u8_manifest(&var_url, &var_txt);
                }
            }
        }
        if parsed.total_duration_s > 0.0 {
            dur_s = parsed.total_duration_s;
        }
        if !parsed.segment_urls.is_empty() {
            let mid = parsed.segment_urls[parsed.segment_urls.len() / 2].clone();
            if width == 0 || height == 0 {
                if let Ok((sw, sh, _)) = ffprobe_remote_stream(&mid) {
                    width = sw;
                    height = sh;
                }
            }
            sample_url = mid;
        } else if width == 0 || height == 0 {
            if let Ok((sw, sh, sd)) = ffprobe_remote_stream(&sample_url) {
                width = sw;
                height = sh;
                if dur_s <= 0.0 {
                    dur_s = sd;
                }
            }
        }
    } else {
        let (sw, sh, sd) = ffprobe_remote_stream(url)?;
        width = sw;
        height = sh;
        dur_s = sd;
    }

    let (physics_pass, reject_reason) = match passes_relaxed_physics_gate(
        width,
        height,
        dur_s,
        cfg.min_short_side,
        cfg.min_duration_s,
    ) {
        Ok(()) => (true, String::new()),
        Err(reason) => (false, reason),
    };
    let resolution_penalty = compute_resolution_penalty(width, height);

    Ok(RamProbeResult {
        url: url.trim().to_string(),
        sample_url,
        width,
        height,
        duration_s: dur_s,
        physics_pass,
        reject_reason,
        resolution_penalty,
        frames_rgb384: Vec::new(),
    })
}

pub fn sample_keyframes_rgb384_in_ram(
    url: &str,
    duration_s: f64,
    max_frames: usize,
) -> Result<Vec<Vec<u8>>> {
    let timestamps: Vec<f64> = if duration_s <= 2.0 || max_frames <= 1 {
        vec![(duration_s * 0.5).max(0.0)]
    } else if max_frames == 2 {
        vec![duration_s * 0.25, duration_s * 0.75]
    } else {
        vec![duration_s * 0.15, duration_s * 0.50, duration_s * 0.80]
    };

    let mut frames = Vec::with_capacity(timestamps.len());
    for ts in timestamps {
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-rw_timeout",
            "6000000",
            "-ss",
            &format!("{ts:.3}"),
            "-i",
            url,
            "-frames:v",
            "1",
            "-vf",
            "scale=384:384:force_original_aspect_ratio=decrease,pad=384:384:(ow-iw)/2:(oh-ih)/2",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ]);
        if let Ok(out) = run_command_with_timeout(&mut cmd, Duration::from_secs(10)) {
            if out.status.success() && out.stdout.len() >= FRAME_RGB384_BYTES {
                frames.push(out.stdout[..FRAME_RGB384_BYTES].to_vec());
            }
        }
    }
    if frames.is_empty() {
        bail!("Failed to decode any in-RAM RGB384 keyframes from {url}");
    }
    Ok(frames)
}

pub fn probe_url_in_ram(url: &str, cfg: &RamProbeConfig) -> Result<RamProbeResult> {
    let mut res = probe_stream_metadata_in_ram(url, cfg)?;
    if !res.physics_pass {
        return Ok(res);
    }
    let sample_dur = if res.sample_url != res.url {
        2.0
    } else {
        res.duration_s
    };
    match sample_keyframes_rgb384_in_ram(&res.sample_url, sample_dur, cfg.max_frames) {
        Ok(frames) => {
            res.frames_rgb384 = frames;
        }
        Err(e) => {
            res.physics_pass = false;
            res.reject_reason = e.to_string();
        }
    }
    Ok(res)
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3F) as usize] as char } else { '=' });
    }
    out
}

pub fn filter_ram_frames_with_gpu(
    items: &[RamProbeResult],
    topic: &str,
    cue: &str,
    python_exe: &Path,
    worker_script: &Path,
) -> Result<Vec<RamFilterVerdict>> {
    let ready_items: Vec<Value> = items
        .iter()
        .filter(|it| it.physics_pass && !it.frames_rgb384.is_empty())
        .map(|it| {
            let b64s: Vec<String> = it.frames_rgb384.iter().map(|f| encode_base64(f)).collect();
            json!({
                "url": it.url,
                "width": it.width,
                "height": it.height,
                "duration_s": it.duration_s,
                "resolution_penalty": it.resolution_penalty,
                "frames_rgb384_b64": b64s
            })
        })
        .collect();

    if ready_items.is_empty() {
        return Ok(items
            .iter()
            .map(|it| RamFilterVerdict {
                url: it.url.clone(),
                pass: false,
                reject_reason: if it.reject_reason.is_empty() {
                    "no_ram_frames".to_string()
                } else {
                    it.reject_reason.clone()
                },
                topic_sim: 0.0,
                cue_sim: 0.0,
                trash_diff: 0.0,
                luma: 0.0,
                blur_var: 0.0,
                has_corner_bug: false,
                resolution_penalty: it.resolution_penalty,
                combined_score: -99.0,
                embedding: Vec::new(),
            })
            .collect());
    }

    let payload = serde_json::to_vec(&json!({
        "topic": topic,
        "cue": cue,
        "items": ready_items,
    }))?;

    let mut cmd = Command::new(python_exe);
    if let Ok(hf) = std::env::var("HF_HOME") {
        cmd.env("HF_HOME", hf);
    } else if Path::new(r"F:\AME_models\hf").is_dir() {
        cmd.env("HF_HOME", r"F:\AME_models\hf");
    }
    cmd.arg(worker_script)
        .args(["--mode", "probe-ram", "--input", "-", "--output", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().context("Failed to spawn deep_analyze.py --mode probe-ram")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&payload)?;
    }

    let mut stdout_buf = Vec::new();
    let mut stderr_buf = Vec::new();
    if let Some(mut out_p) = child.stdout.take() {
        let _ = out_p.read_to_end(&mut stdout_buf);
    }
    if let Some(mut err_p) = child.stderr.take() {
        let _ = err_p.read_to_end(&mut stderr_buf);
    }
    let status = child.wait()?;
    if !status.success() {
        bail!(
            "probe-ram GPU worker failed ({}): {}",
            status,
            String::from_utf8_lossy(&stderr_buf).trim()
        );
    }

    let gpu_verdicts: Vec<RamFilterVerdict> = serde_json::from_slice(&stdout_buf)
        .context("Invalid JSON verdict output from deep_analyze.py --mode probe-ram")?;
    let mut by_url: std::collections::HashMap<String, RamFilterVerdict> = gpu_verdicts
        .into_iter()
        .map(|v| (v.url.clone(), v))
        .collect();

    let mut merged = Vec::with_capacity(items.len());
    for it in items {
        if let Some(v) = by_url.remove(&it.url) {
            merged.push(v);
        } else {
            merged.push(RamFilterVerdict {
                url: it.url.clone(),
                pass: false,
                reject_reason: it.reject_reason.clone(),
                topic_sim: 0.0,
                cue_sim: 0.0,
                trash_diff: 0.0,
                luma: 0.0,
                blur_var: 0.0,
                has_corner_bug: false,
                resolution_penalty: it.resolution_penalty,
                combined_score: -99.0,
                embedding: Vec::new(),
            });
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaxed_physics_gate_allows_480p_and_720p() {
        assert!(passes_relaxed_physics_gate(854, 480, 5.0, 240, 1.5).is_ok());
        assert!(passes_relaxed_physics_gate(1280, 720, 5.0, 240, 1.5).is_ok());
        assert!(passes_relaxed_physics_gate(320, 180, 5.0, 240, 1.5).is_err());
        assert!(passes_relaxed_physics_gate(1280, 720, 0.8, 240, 1.5).is_err());

        assert_eq!(compute_resolution_penalty(1920, 1080), 0.0);
        assert_eq!(compute_resolution_penalty(1280, 720), -0.35);
        assert_eq!(compute_resolution_penalty(854, 480), -0.90);
        assert_eq!(compute_resolution_penalty(640, 360), -1.80);
    }

    #[test]
    fn m3u8_master_and_media_parser_work() {
        let master = r#"
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=854x480
480p/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720
720p/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=3840x2160
4k/index.m3u8
"#;
        let parsed_master = parse_m3u8_manifest("https://cdn.example.org/hls/master.m3u8", master);
        assert!(parsed_master.is_master);
        assert_eq!(parsed_master.width, 1280);
        assert_eq!(parsed_master.height, 720);
        assert_eq!(
            parsed_master.selected_variant_url.as_deref(),
            Some("https://cdn.example.org/hls/720p/index.m3u8")
        );

        let media = r#"
#EXTM3U
#EXTINF:4.0,
seg0.ts
#EXTINF:4.5,
seg1.ts
#EXTINF:3.5,
seg2.ts
#EXT-X-ENDLIST
"#;
        let parsed_media = parse_m3u8_manifest("https://cdn.example.org/hls/720p/index.m3u8", media);
        assert!(!parsed_media.is_master);
        assert!((parsed_media.total_duration_s - 12.0).abs() < 1e-5);
        assert_eq!(parsed_media.segment_urls.len(), 3);
        assert_eq!(parsed_media.segment_urls[1], "https://cdn.example.org/hls/720p/seg1.ts");
    }

    #[test]
    fn base64_encodes_cleanly() {
        assert_eq!(encode_base64(b"hi!"), "aGkh");
        assert_eq!(encode_base64(b"a"), "YQ==");
    }
}

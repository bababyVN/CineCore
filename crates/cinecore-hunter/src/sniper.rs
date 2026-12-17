use crate::firewall::verify_downloaded_media;
use crate::net::{http_download_file, http_get_json, run_command_with_timeout};
use anyhow::{bail, Context, Result};
use cinecore_ir::{MediaAtom, ShotSize};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TranscriptLine {
    pub start_s: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoryboardScoutResult {
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub webpage_url: String,
    pub duration_s: f64,
    pub grid_image_path: String,
    pub sheets_used: usize,
    pub frame_count: usize,
    pub frame_interval_s: f64,
    pub transcript: Vec<TranscriptLine>,
}

/// Resolve yt-dlp executable path (env override -> PATH).
pub fn resolve_ytdlp_bin() -> String {
    if let Ok(p) = env::var("CINECORE_YTDLP") {
        let trimmed = p.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return trimmed.to_string();
        }
    }
    if let Ok(o) = Command::new("yt-dlp").arg("--version").output() {
        if o.status.success() {
            return "yt-dlp".to_string();
        }
    }
    "yt-dlp".to_string()
}

/// Append JS runtime + optional `--cookies` / `--cookies-from-browser` auth flags from
/// `CINECORE_YTDLP_COOKIES` or `CINECORE_YTDLP_COOKIES_BROWSER` env vars.
pub fn append_ytdlp_auth_args(cmd: &mut Command, include_js_runtime: bool) {
    if include_js_runtime {
        cmd.args(["--js-runtimes", "node"]);
    }
    if let Ok(cp) = env::var("CINECORE_YTDLP_COOKIES") {
        let trimmed = cp.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            cmd.args(["--cookies", trimmed]);
            return;
        }
    }
    if let Ok(br) = env::var("CINECORE_YTDLP_COOKIES_BROWSER") {
        let trimmed = br.trim();
        if !trimmed.is_empty() {
            cmd.args(["--cookies-from-browser", trimmed]);
        }
    }
}

pub fn format_mmss(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    let mins = s / 60;
    let secs = s % 60;
    format!("{mins:02}:{secs:02}")
}

/// Evenly sample up to `max_count` indices across `0..total` preserving start & end coverage.
pub fn sample_sheet_indices(total: usize, max_count: usize) -> Vec<usize> {
    if total == 0 || max_count == 0 {
        return Vec::new();
    }
    if total <= max_count {
        return (0..total).collect();
    }
    if max_count == 1 {
        return vec![total / 2];
    }
    let mut out = Vec::with_capacity(max_count);
    for i in 0..max_count {
        let idx = (i * (total - 1)) / (max_count - 1);
        if out.last().copied() != Some(idx) {
            out.push(idx);
        }
    }
    out
}

/// Parse YouTube json3 timedtext caption JSON into compact chronological lines.
pub fn parse_json3_transcript(val: &Value, max_lines: usize) -> Vec<TranscriptLine> {
    caption_lines(val,max_lines,true)
}

fn caption_lines(val:&Value,max_lines:usize,compact:bool)->Vec<TranscriptLine>{
    let Some(events) = val.get("events").and_then(|e| e.as_array()) else {
        return Vec::new();
    };
    let mut lines: Vec<TranscriptLine> = Vec::new();
    for ev in events {
        let start_ms = ev.get("tStartMs").and_then(|x| x.as_u64()).unwrap_or(0);
        let Some(segs) = ev.get("segs").and_then(|s| s.as_array()) else {
            continue;
        };
        let mut buf = String::new();
        for seg in segs {
            if let Some(txt) = seg.get("utf8").and_then(|u| u.as_str()) {
                buf.push_str(txt);
            }
        }
        let cleaned = buf.replace('\n', " ").trim().to_string();
        if cleaned.is_empty() {
            continue;
        }
        let start_s = start_ms as f64 / 1000.0;
        if let Some(last) = lines.last_mut() {
            if compact && start_s - last.start_s < 4.5 && last.text.len() + cleaned.len() < 110 {
                if !last.text.is_empty() {
                    last.text.push(' ');
                }
                last.text.push_str(&cleaned);
                continue;
            }
        }
        lines.push(TranscriptLine {
            start_s,
            text: cleaned,
        });
        if lines.len() >= max_lines {
            break;
        }
    }
    lines
}

fn extract_json3_url_from_track_arr(arr: &[Value]) -> Option<&str> {
    arr.iter()
        .find(|item| item.get("ext").and_then(|e| e.as_str()) == Some("json3"))
        .and_then(|j3| j3.get("url"))
        .and_then(|u| u.as_str())
}

pub(crate) fn fetch_transcript_from_entry(entry: &Value) -> Vec<TranscriptLine> {
    fetch_track(entry,false,false)
}

pub(crate) fn seek_transcript(entry:&Value,vi:bool)->Vec<TranscriptLine>{
    fetch_track(entry,true,vi)
}

fn fetch_track(entry:&Value,precise:bool,vi:bool)->Vec<TranscriptLine>{
    let mut prio_langs = ["en", "vi", "zh-Hans", "zh-Hant", "zh-CN", "zh", "ja", "ko", "fr", "es"];
    if vi{prio_langs.swap(0,1);}
    for root_key in ["subtitles", "automatic_captions"] {
        let Some(obj) = entry.get(root_key).and_then(|v| v.as_object()) else {
            continue;
        };
        for lang in prio_langs {
            if let Some(arr) = obj.get(lang).and_then(|v| v.as_array()) {
                if let Some(url) = extract_json3_url_from_track_arr(arr) {
                    if let Ok(json_val) = http_get_json(url, &[], 8) {
                        let parsed = caption_lines(&json_val,if precise{20000}else{80},!precise);
                        if !parsed.is_empty() {
                            return parsed;
                        }
                    }
                }
            }
        }
        // Fallback: scan any remaining available language json3 track
        for (lang, val) in obj {
            if prio_langs.contains(&lang.as_str()) {
                continue;
            }
            let Some(arr) = val.as_array() else { continue };
            if let Some(url) = extract_json3_url_from_track_arr(arr) {
                if let Ok(json_val) = http_get_json(url, &[], 8) {
                    let parsed = caption_lines(&json_val,if precise{20000}else{80},!precise);
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
        }
    }
    Vec::new()
}

fn sanitize_video_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "yt_video".to_string()
    } else {
        cleaned
    }
}

fn build_stamped_storyboard(
    sheet_paths: &[PathBuf],
    sheet_starts_s: &[f64],
    sheet_durs_s: &[f64],
    cell_w: u32,
    cell_h: u32,
    rows: usize,
    cols: usize,
    total_video_dur: f64,
    out_jpg: &Path,
) -> Result<(usize, f64)> {
    let scale = if cell_w <= 160 { 2usize } else { 1usize };
    let sw = (cell_w as usize) * scale;
    let sh = (cell_h as usize) * scale;
    let per_sheet_cells = (rows * cols).max(1);
    let est_interval = (sheet_durs_s.first().copied().unwrap_or(total_video_dur)
        / per_sheet_cells as f64)
        .max(0.5);

    let font_opt = if Path::new(r"C:\Windows\Fonts\arialbd.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/arialbd.ttf':"
    } else {
        ""
    };

    let mut filter_lines: Vec<String> = Vec::new();
    let mut stack_labels: Vec<String> = Vec::new();
    let mut total_cells = 0usize;

    for (idx, (_p, (&st_s, &sh_dur))) in sheet_paths
        .iter()
        .zip(sheet_starts_s.iter().zip(sheet_durs_s.iter()))
        .enumerate()
    {
        let mut chain = if scale > 1 {
            format!("[{idx}:v]scale=iw*{scale}:ih*{scale}")
        } else {
            format!("[{idx}:v]null")
        };

        let effective_dur = if sh_dur > 0.5 {
            sh_dur
        } else {
            (total_video_dur - st_s).max(per_sheet_cells as f64)
        };
        let step_s = effective_dur / per_sheet_cells as f64;

        for r in 0..rows {
            for c in 0..cols {
                let cell_idx = r * cols + c;
                let ts = st_s + (cell_idx as f64) * step_s;
                if total_video_dur > 0.0 && ts > total_video_dur + 1.0 {
                    continue;
                }
                total_cells += 1;
                let x = c * sw;
                let y = r * sh;
                let label_esc = format_mmss(ts).replace(':', "\\:");
                chain.push_str(&format!(
                    ",drawbox=x={x}:y={y}:w=64:h=22:color=black@0.78:t=fill,\
drawtext={font_opt}text='{label_esc}':x={}:y={}:fontsize=15:fontcolor=yellow",
                    x + 4,
                    y + 3
                ));
            }
        }
        let lbl = format!("[s{idx}]");
        chain.push_str(&lbl);
        filter_lines.push(chain);
        stack_labels.push(lbl);
    }

    if stack_labels.len() > 1 {
        filter_lines.push(format!(
            "{}vstack=inputs={}[out]",
            stack_labels.join(""),
            stack_labels.len()
        ));
    } else if let Some(only) = stack_labels.first() {
        filter_lines.push(format!("{only}null[out]"));
    }

    let script_path = out_jpg.with_extension("ffmpeg_filter.txt");
    fs::write(&script_path, filter_lines.join(";\n"))?;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    for sp in sheet_paths {
        cmd.arg("-i").arg(sp);
    }
    cmd.arg("-filter_complex_script")
        .arg(&script_path)
        .args(["-map", "[out]", "-q:v", "3"])
        .arg(out_jpg);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(30));
    let _ = fs::remove_file(&script_path);
    let out = out?;
    if !out.status.success() || !out_jpg.is_file() {
        bail!(
            "ffmpeg storyboard render failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok((total_cells, est_interval))
}

/// Zero-Download YouTube Storyboard & Transcript Scout (Mắt Thần 4.0 Eyes).
pub fn scout_youtube_storyboard(
    query_or_url: &str,
    top_n: usize,
    out_dir: &Path,
    max_sheets: usize,
) -> Result<Vec<StoryboardScoutResult>> {
    fs::create_dir_all(out_dir)?;
    let ytdlp = resolve_ytdlp_bin();
    let trimmed = query_or_url.trim();
    let target = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("ytsearch{}:{trimmed}", top_n.clamp(1, 5))
    };

    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--no-playlist",
        &target,
    ]);
    let output = run_command_with_timeout(&mut cmd, Duration::from_secs(45))?;
    if !output.status.success() {
        bail!(
            "yt-dlp scout failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let root: Value =
        serde_json::from_slice(&output.stdout).context("Invalid JSON from yt-dlp scout")?;

    let entries: Vec<Value> = if let Some(arr) = root.get("entries").and_then(|e| e.as_array()) {
        arr.clone()
    } else {
        vec![root]
    };

    let mut results = Vec::new();
    for entry in entries.into_iter().take(top_n.max(1)) {
        let raw_id = entry.get("id").and_then(|x| x.as_str()).unwrap_or("video");
        let vid_id = sanitize_video_id(raw_id);
        let title = entry
            .get("title")
            .and_then(|x| x.as_str())
            .unwrap_or(trimmed)
            .to_string();
        let channel = entry
            .get("channel")
            .or_else(|| entry.get("uploader"))
            .and_then(|x| x.as_str())
            .unwrap_or("YouTube")
            .to_string();
        let webpage_url = entry
            .get("webpage_url")
            .and_then(|x| x.as_str())
            .unwrap_or(trimmed)
            .to_string();
        let duration_s = entry
            .get("duration")
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0);

        let Some(formats) = entry.get("formats").and_then(|f| f.as_array()) else {
            continue;
        };
        let best_sb = formats
            .iter()
            .filter(|f| {
                let is_sb = f.get("format_note").and_then(|s| s.as_str()) == Some("storyboard")
                    || (f.get("vcodec").and_then(|s| s.as_str()) == Some("none")
                        && f.get("fragments")
                            .and_then(|x| x.as_array())
                            .map(|a| !a.is_empty())
                            .unwrap_or(false)
                        && f.get("rows").is_some());
                is_sb
            })
            .max_by_key(|f| {
                let w = f.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
                let h = f.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                w * h
            });

        let Some(sb) = best_sb else {
            continue;
        };
        let cell_w = sb.get("width").and_then(|x| x.as_u64()).unwrap_or(160) as u32;
        let cell_h = sb.get("height").and_then(|x| x.as_u64()).unwrap_or(90) as u32;
        let rows = sb.get("rows").and_then(|x| x.as_u64()).unwrap_or(5) as usize;
        let cols = sb.get("columns").and_then(|x| x.as_u64()).unwrap_or(5) as usize;
        let Some(frags) = sb.get("fragments").and_then(|x| x.as_array()) else {
            continue;
        };
        if frags.is_empty() {
            continue;
        }

        // Compute exact cumulative start_s for every sheet before sampling
        let mut cum_starts = Vec::with_capacity(frags.len());
        let mut acc = 0.0f64;
        let mut durs = Vec::with_capacity(frags.len());
        for f in frags {
            cum_starts.push(acc);
            let d = f.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);
            durs.push(d);
            acc += d;
        }

        let picked = sample_sheet_indices(frags.len(), max_sheets.clamp(1, 8));
        let mut sheet_paths = Vec::new();
        let mut sheet_starts = Vec::new();
        let mut sheet_durs = Vec::new();

        for (k, &idx) in picked.iter().enumerate() {
            let Some(u) = frags[idx].get("url").and_then(|x| x.as_str()) else {
                continue;
            };
            let tmp_sheet = out_dir.join(format!("_tmp_{vid_id}_sb_{k}.jpg"));
            if http_download_file(u, &tmp_sheet, 12, Some(8_000_000)).is_ok() {
                sheet_paths.push(tmp_sheet);
                sheet_starts.push(cum_starts[idx]);
                sheet_durs.push(durs[idx]);
            }
        }
        if sheet_paths.is_empty() {
            continue;
        }

        let grid_path = out_dir.join(format!("{vid_id}_storyboard.jpg"));
        let build_res = build_stamped_storyboard(
            &sheet_paths,
            &sheet_starts,
            &sheet_durs,
            cell_w,
            cell_h,
            rows,
            cols,
            duration_s,
            &grid_path,
        );
        for p in &sheet_paths {
            let _ = fs::remove_file(p);
        }
        let (frame_count, frame_interval_s) = build_res?;
        let transcript = fetch_transcript_from_entry(&entry);

        let res = StoryboardScoutResult {
            video_id: vid_id.clone(),
            title,
            channel,
            webpage_url,
            duration_s,
            grid_image_path: grid_path.to_string_lossy().to_string(),
            sheets_used: sheet_paths.len(),
            frame_count,
            frame_interval_s,
            transcript,
        };
        let meta_path = out_dir.join(format!("{vid_id}_scout.json"));
        let _ = fs::write(&meta_path, serde_json::to_string_pretty(&res)?);
        results.push(res);
    }

    if results.is_empty() {
        bail!("No YouTube storyboard found for '{query_or_url}'");
    }
    Ok(results)
}

/// Precision Sniper Download: fetches ONLY `[start_s..end_s]` at up to 1080p MP4.
pub fn sniper_download_clip(
    url: &str,
    start_s: f64,
    end_s: f64,
    out_mp4: &Path,
) -> Result<PathBuf> {
    if end_s <= start_s {
        bail!("Invalid clip range: end ({end_s}) must exceed start ({start_s})");
    }
    if end_s - start_s > 90.0 {
        bail!("Sniper clip duration must be <= 90s (got {:.1}s)", end_s - start_s);
    }
    if let Some(parent) = out_mp4.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(out_mp4);

    if let Some(ranged) = crate::smart_seek::try_http_range_sidx_slice(url, start_s, end_s, out_mp4) {
        if verify_downloaded_media(&ranged, "video", 240).is_ok() {
            return Ok(ranged);
        }
        let _ = fs::remove_file(out_mp4);
    }

    let ytdlp = resolve_ytdlp_bin();
    let section = format!("*{start_s:.2}-{end_s:.2}");
    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--no-warnings",
        "--no-playlist",
        "--socket-timeout",
        "15",
        "--retries",
        "1",
        "--download-sections",
        &section,
        "--force-keyframes-at-cuts",
        "-f",
        "bv*[height<=720][vcodec^=avc1][ext=mp4]+ba[ext=m4a]/bv*[height<=720][ext=mp4]+ba[ext=m4a]/b[height<=720][ext=mp4]/18/b[height<=1080]",
        "--merge-output-format",
        "mp4",
        "-o",
    ])
    .arg(out_mp4)
    .arg(url);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(45))?;
    if !out.status.success() || !out_mp4.is_file() {
        bail!(
            "yt-dlp sniper clip failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if let Err(reason) = verify_downloaded_media(out_mp4, "video", 240) {
        let _ = fs::remove_file(out_mp4);
        bail!("Sniper clip verification failed: {reason}");
    }
    Ok(out_mp4.to_path_buf())
}

/// Download a YouTube source video ONCE via native `yt-dlp --js-runtimes node -N 4`
/// (bypassing FFmpeg's TLS/HTTPS hang on googlevideo.com) for fast offline multi-clip trimming.
pub fn download_youtube_source_native(
    url: &str,
    out_mp4: &Path,
    timeout_secs: u64,
) -> Result<PathBuf> {
    if let Some(parent) = out_mp4.parent() {
        fs::create_dir_all(parent)?;
    }
    if out_mp4.is_file() && fs::metadata(out_mp4).map(|m| m.len()).unwrap_or(0) > 50_000 {
        if verify_downloaded_media(out_mp4, "video", 240).is_ok() {
            return Ok(out_mp4.to_path_buf());
        }
    }
    let _ = fs::remove_file(out_mp4);
    let ytdlp = resolve_ytdlp_bin();
    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--no-warnings",
        "--no-playlist",
        "--socket-timeout",
        "15",
        "--retries",
        "2",
        "-N",
        "4",
        "-f",
        "bv*[height<=1080][height>=720][ext=mp4]+ba[ext=m4a]/bv*[height<=1080][height>=720]+ba/b[height<=1080][height>=720]/18/b",
        "--merge-output-format",
        "mp4",
        "-o",
    ])
    .arg(out_mp4)
    .arg(url);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(timeout_secs.max(30)))?;
    if !out.status.success() || !out_mp4.is_file() {
        let _ = fs::remove_file(out_mp4);
        bail!(
            "yt-dlp native source download failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if let Err(reason) = verify_downloaded_media(out_mp4, "video", 240) {
        let _ = fs::remove_file(out_mp4);
        bail!("Downloaded source verification failed: {reason}");
    }
    Ok(out_mp4.to_path_buf())
}

/// Fast local FFmpeg slice from an already-cached source MP4 (~0.1-0.4s per clip).
pub fn trim_local_clip_fast(
    src_mp4: &Path,
    start_s: f64,
    end_s: f64,
    out_mp4: &Path,
) -> Result<PathBuf> {
    if !src_mp4.is_file() {
        bail!("Cached source missing: {}", src_mp4.display());
    }
    let dur_s = (end_s - start_s).clamp(1.5, 90.0);
    if let Some(parent) = out_mp4.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(out_mp4);

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &format!("{:.3}", start_s.max(0.0)),
        "-t",
        &format!("{dur_s:.3}"),
        "-i",
    ])
    .arg(src_mp4)
    .args([
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "21",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
    ])
    .arg(out_mp4);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(30))?;
    if !out.status.success() || !out_mp4.is_file() {
        let _ = fs::remove_file(out_mp4);
        bail!(
            "Local FFmpeg trim failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if let Err(reason) = verify_downloaded_media(out_mp4, "video", 240) {
        let _ = fs::remove_file(out_mp4);
        bail!("Trimmed clip verification failed: {reason}");
    }
    Ok(out_mp4.to_path_buf())
}

#[derive(Debug, Clone)]
struct StoryboardCell {
    sheet_path: PathBuf,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    ts_s: f64,
    step_s: f64,
}

pub fn encode_sprite_spec(sheet_path: &Path, rects: &[(u32, u32, u32, u32)]) -> String {
    let abs = fs::canonicalize(sheet_path).unwrap_or_else(|_| sheet_path.to_path_buf());
    let rect_str = rects
        .iter()
        .map(|(x, y, w, h)| format!("{x},{y},{w},{h}"))
        .collect::<Vec<_>>()
        .join(";");
    format!("sprite:{}|{rect_str}", abs.to_string_lossy())
}

fn chunk_cells_into_atoms(
    vid_id: &str,
    title: &str,
    webpage_url: &str,
    scope: &str,
    phase: &str,
    duration_s: f64,
    cells: &[StoryboardCell],
    transcript: &[TranscriptLine],
    frames_per_atom: usize,
) -> Vec<MediaAtom> {
    let chunk_sz = frames_per_atom.clamp(1, 5);
    let mut out = Vec::new();
    let mut tags = vec!["virtual_youtube".to_string(), "video".to_string()];
    if !scope.is_empty() && !tags.iter().any(|t| t == scope) {
        tags.push(scope.to_string());
    }

    for (m_idx, chunk) in cells.chunks(chunk_sz).enumerate() {
        let Some(first) = chunk.first() else {
            continue;
        };
        let Some(last) = chunk.last() else {
            continue;
        };
        let start_ms = (first.ts_s.max(0.0) * 1000.0).round() as u64;
        let raw_end_s = (last.ts_s + last.step_s).max(first.ts_s + 3.0);
        let clamped_end_s = if duration_s > 0.0 {
            raw_end_s.min(duration_s).max(first.ts_s + 2.0)
        } else {
            raw_end_s
        };
        let end_ms = ((clamped_end_s * 1000.0).round() as u64).max(start_ms + 3000);
        let in_tail = duration_s > 20.0 && first.ts_s > duration_s * 0.90;

        let primary_sheet = &first.sheet_path;
        let rects: Vec<(u32, u32, u32, u32)> = chunk
            .iter()
            .filter(|c| &c.sheet_path == primary_sheet)
            .map(|c| (c.x, c.y, c.w, c.h))
            .collect();

        let tr_text = transcript
            .iter()
            .filter(|tl| tl.start_s >= first.ts_s - 0.8 && tl.start_s <= clamped_end_s + 0.8)
            .map(|tl| tl.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        out.push(MediaAtom {
            atom_id: format!("vyt_{vid_id}_m{:03}", m_idx + 1),
            source_id: format!("vyt_{vid_id}"),
            source_title: title.to_string(),
            uri: String::new(),
            kind: "video".to_string(),
            phase: phase.to_string(),
            start_ms,
            end_ms,
            width: 1920,
            height: 1080,
            luma: 0.5,
            motion_energy: 0.0,
            shot_size: ShotSize::Unknown,
            has_lip_flap: false,
            transcript: tr_text,
            action_caption: String::new(),
            phash: String::new(),
            clean: !in_tail,
            tags: tags.clone(),
            embedding: Vec::new(),
            thumb_path: encode_sprite_spec(primary_sheet, &rects),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: String::new(),
            characters: Vec::new(),
            dense_labels: Vec::new(),
            virtual_url: Some(webpage_url.to_string()),
            scene_card: None,
            ..Default::default()
        });
    }
    out
}

/// Build Virtual Internet MediaAtoms from YouTube storyboards & transcripts (0 MB MP4 downloaded).
pub fn build_virtual_youtube_atoms(
    query_or_url: &str,
    top_n: usize,
    scope: &str,
    phase: &str,
    sprite_dir: &Path,
    max_sheets: usize,
    frames_per_atom: usize,
) -> Result<Vec<MediaAtom>> {
    fs::create_dir_all(sprite_dir)?;
    let ytdlp = resolve_ytdlp_bin();
    let trimmed = query_or_url.trim();
    let target = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("ytsearch{}:{trimmed}", top_n.clamp(1, 5))
    };

    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--no-playlist",
        &target,
    ]);
    let output = run_command_with_timeout(&mut cmd, Duration::from_secs(45))?;
    if !output.status.success() {
        bail!(
            "yt-dlp virtual scout failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let root: Value =
        serde_json::from_slice(&output.stdout).context("Invalid JSON from yt-dlp virtual scout")?;

    let entries: Vec<Value> = if let Some(arr) = root.get("entries").and_then(|e| e.as_array()) {
        arr.clone()
    } else {
        vec![root]
    };

    let mut all_atoms = Vec::new();
    for entry in entries.into_iter().take(top_n.max(1)) {
        let raw_id = entry.get("id").and_then(|x| x.as_str()).unwrap_or("video");
        let vid_id = sanitize_video_id(raw_id);
        let title = entry
            .get("title")
            .and_then(|x| x.as_str())
            .unwrap_or(trimmed)
            .to_string();
        let webpage_url = entry
            .get("webpage_url")
            .and_then(|x| x.as_str())
            .unwrap_or(trimmed)
            .to_string();
        let duration_s = entry.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);

        let Some(formats) = entry.get("formats").and_then(|f| f.as_array()) else {
            continue;
        };
        let best_sb = formats
            .iter()
            .filter(|f| {
                f.get("format_note").and_then(|s| s.as_str()) == Some("storyboard")
                    || (f.get("vcodec").and_then(|s| s.as_str()) == Some("none")
                        && f.get("fragments")
                            .and_then(|x| x.as_array())
                            .map(|a| !a.is_empty())
                            .unwrap_or(false)
                        && f.get("rows").is_some())
            })
            .max_by_key(|f| {
                let w = f.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
                let h = f.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                w * h
            });
        let Some(sb) = best_sb else {
            continue;
        };
        let cell_w = sb.get("width").and_then(|x| x.as_u64()).unwrap_or(160) as u32;
        let cell_h = sb.get("height").and_then(|x| x.as_u64()).unwrap_or(90) as u32;
        let rows = sb.get("rows").and_then(|x| x.as_u64()).unwrap_or(5) as usize;
        let cols = sb.get("columns").and_then(|x| x.as_u64()).unwrap_or(5) as usize;
        let Some(frags) = sb.get("fragments").and_then(|x| x.as_array()) else {
            continue;
        };
        if frags.is_empty() {
            continue;
        }

        let mut cum_starts = Vec::with_capacity(frags.len());
        let mut durs = Vec::with_capacity(frags.len());
        let mut acc = 0.0f64;
        for f in frags {
            cum_starts.push(acc);
            let d = f.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);
            durs.push(d);
            acc += d;
        }

        let picked = sample_sheet_indices(frags.len(), max_sheets.clamp(1, 12));
        let per_sheet_cells = (rows * cols).max(1);
        let mut cells: Vec<StoryboardCell> = Vec::new();

        for (k, &idx) in picked.iter().enumerate() {
            let Some(u) = frags[idx].get("url").and_then(|x| x.as_str()) else {
                continue;
            };
            let sheet_path = sprite_dir.join(format!("{vid_id}_sb_{k}.jpg"));
            if http_download_file(u, &sheet_path, 12, Some(8_000_000)).is_err() {
                continue;
            }
            let st_s = cum_starts[idx];
            let eff_dur = if durs[idx] > 0.5 {
                durs[idx]
            } else {
                (duration_s - st_s).max(per_sheet_cells as f64)
            };
            let step_s = eff_dur / per_sheet_cells as f64;

            for r in 0..rows {
                for c in 0..cols {
                    let cell_idx = r * cols + c;
                    let ts = st_s + (cell_idx as f64) * step_s;
                    if duration_s > 0.0 && ts >= duration_s {
                        continue;
                    }
                    cells.push(StoryboardCell {
                        sheet_path: sheet_path.clone(),
                        x: (c as u32) * cell_w,
                        y: (r as u32) * cell_h,
                        w: cell_w,
                        h: cell_h,
                        ts_s: ts,
                        step_s,
                    });
                }
            }
        }
        if cells.is_empty() {
            continue;
        }
        let transcript = fetch_transcript_from_entry(&entry);
        let atoms = chunk_cells_into_atoms(
            &vid_id,
            &title,
            &webpage_url,
            scope,
            phase,
            duration_s,
            &cells,
            &transcript,
            frames_per_atom,
        );
        all_atoms.extend(atoms);
    }
    Ok(all_atoms)
}

/// Returns true if the query/URL targets YouTube (or a search phrase rather than a direct non-YouTube URL).
pub fn is_youtube_query_or_url(s: &str) -> bool {
    let trimmed = s.trim();
    let low = trimmed.to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return true;
    }
    low.contains("youtube.com/")
        || low.contains("youtu.be/")
        || low.contains("youtube-nocookie.com/")
}

fn is_direct_stream_media_url(url: &str) -> bool {
    let clean = url.trim().to_ascii_lowercase();
    let no_q = clean.split('?').next().unwrap_or(&clean);
    no_q.ends_with(".mp4")
        || no_q.ends_with(".webm")
        || no_q.ends_with(".mov")
        || no_q.ends_with(".m3u8")
}

/// Partition `0..duration_s` into evenly spaced virtual sampling windows `(start_s, end_s)`.
pub fn plan_remote_sample_windows(duration_s: f64, max_samples: usize) -> Vec<(f64, f64)> {
    let n = max_samples.clamp(4, 24);
    let total = duration_s.max(8.0);
    let step = (total / n as f64).max(2.5);
    let mut windows = Vec::with_capacity(n);
    for i in 0..n {
        let start_s = (i as f64) * step;
        if start_s + 1.0 >= total && !windows.is_empty() {
            break;
        }
        let end_s = ((start_s + step).min(total)).max(start_s + 2.5);
        windows.push((start_s, end_s));
    }
    if windows.is_empty() {
        windows.push((0.0, total.max(3.0)));
    }
    windows
}

fn pick_lightweight_remote_stream_url(entry: &Value) -> Option<String> {
    if let Some(formats) = entry.get("formats").and_then(|f| f.as_array()) {
        let best = formats
            .iter()
            .filter(|f| {
                let vc = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
                let h = f.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                let u = f.get("url").and_then(|v| v.as_str()).unwrap_or("");
                vc != "none" && !u.is_empty() && h <= 720
            })
            .min_by_key(|f| {
                let h = f.get("height").and_then(|v| v.as_u64()).unwrap_or(480);
                let dist = h.abs_diff(360);
                let proto = f.get("protocol").and_then(|p| p.as_str()).unwrap_or("");
                let penalty = if proto.starts_with("http") && !proto.contains("dash") { 0 } else { 500 };
                dist + penalty
            });
        if let Some(url) = best.and_then(|f| f.get("url")).and_then(|v| v.as_str()) {
            return Some(url.to_string());
        }
    }
    entry
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())
        .map(ToString::to_string)
}

fn ffprobe_remote_duration_s(stream_url: &str) -> f64 {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
        stream_url,
    ]);
    if let Ok(out) = run_command_with_timeout(&mut cmd, Duration::from_secs(12)) {
        if out.status.success() {
            if let Ok(sec) = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>() {
                if sec.is_finite() && sec > 1.0 {
                    return sec;
                }
            }
        }
    }
    60.0
}

/// 0-MB Generic Internet Video Virtual Ingest (Vimeo, Dailymotion, Archive.org, Wikimedia Video,
/// Reddit, direct MP4/HLS news embeds): emits lazy `stream:<url>` windows so `deep_analyze.py`
/// decodes 3 frames/window directly in RAM via `ffmpeg pipe:1` with 0 MB written to disk.
pub fn build_virtual_remote_video_atoms(
    url: &str,
    scope: &str,
    phase: &str,
    _frames_dir: &Path,
    max_samples: usize,
) -> Result<Vec<MediaAtom>> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        bail!("Expected http(s) URL for remote video virtual ingest: {trimmed}");
    }

    let (vid_id, title, webpage_url, stream_url, duration_s, transcript) =
        if is_direct_stream_media_url(trimmed) {
            let sid = crate::net::stable_id("web", trimmed);
            let title_guess = trimmed
                .rsplit('/')
                .next()
                .and_then(|s| s.split('?').next())
                .unwrap_or("web_video")
                .to_string();
            let dur = ffprobe_remote_duration_s(trimmed);
            (sid, title_guess, trimmed.to_string(), trimmed.to_string(), dur, Vec::new())
        } else {
            let ytdlp = resolve_ytdlp_bin();
            let mut cmd = Command::new(&ytdlp);
            append_ytdlp_auth_args(&mut cmd, true);
            cmd.args([
                "--dump-single-json",
                "--skip-download",
                "--no-warnings",
                "--no-playlist",
                trimmed,
            ]);
            let output = run_command_with_timeout(&mut cmd, Duration::from_secs(40))?;
            if !output.status.success() {
                bail!(
                    "yt-dlp remote video scout failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            let root: Value = serde_json::from_slice(&output.stdout)
                .context("Invalid JSON from remote yt-dlp scout")?;
            let entry = root
                .get("entries")
                .and_then(|e| e.as_array())
                .and_then(|arr| arr.first())
                .cloned()
                .unwrap_or(root);
            let raw_id = entry
                .get("id")
                .and_then(|x| x.as_str())
                .unwrap_or("remote_video");
            let vid_id = sanitize_video_id(raw_id);
            let title = entry
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or(trimmed)
                .to_string();
            let webpage_url = entry
                .get("webpage_url")
                .and_then(|x| x.as_str())
                .unwrap_or(trimmed)
                .to_string();
            let stream_url = pick_lightweight_remote_stream_url(&entry)
                .unwrap_or_else(|| webpage_url.clone());
            let duration_s = entry
                .get("duration")
                .and_then(|x| x.as_f64())
                .filter(|d| *d > 1.0)
                .unwrap_or_else(|| ffprobe_remote_duration_s(&stream_url));
            let tr = fetch_transcript_from_entry(&entry);
            (vid_id, title, webpage_url, stream_url, duration_s, tr)
        };

    let windows = plan_remote_sample_windows(duration_s, max_samples);
    let mut tags = vec!["virtual_web".to_string(), "video".to_string()];
    if !scope.is_empty() && !tags.iter().any(|t| t == scope) {
        tags.push(scope.to_string());
    }

    let stream_spec = encode_stream_spec(&stream_url);
    let mut atoms = Vec::new();
    for (idx, (s_s, e_s)) in windows.into_iter().enumerate() {
        let tr_text = transcript
            .iter()
            .filter(|tl| tl.start_s >= s_s - 0.8 && tl.start_s <= e_s + 0.8)
            .map(|tl| tl.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let in_tail = duration_s > 20.0 && s_s > duration_s * 0.90;

        atoms.push(MediaAtom {
            atom_id: format!("vweb_{vid_id}_m{:03}", idx + 1),
            source_id: format!("vweb_{vid_id}"),
            source_title: title.clone(),
            uri: String::new(),
            kind: "video".to_string(),
            phase: phase.to_string(),
            start_ms: (s_s.max(0.0) * 1000.0).round() as u64,
            end_ms: (e_s.max(s_s + 2.0) * 1000.0).round() as u64,
            width: 1280,
            height: 720,
            luma: 0.5,
            motion_energy: 0.0,
            shot_size: ShotSize::Unknown,
            has_lip_flap: false,
            transcript: tr_text,
            action_caption: String::new(),
            phash: String::new(),
            clean: !in_tail,
            tags: tags.clone(),
            embedding: Vec::new(),
            thumb_path: stream_spec.clone(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: String::new(),
            characters: Vec::new(),
            dense_labels: Vec::new(),
            virtual_url: Some(webpage_url.clone()),
            scene_card: None,
            ..Default::default()
        });
    }

    if atoms.is_empty() {
        bail!("Could not create any remote stream windows from {url}");
    }
    Ok(atoms)
}

/// Format an in-memory RAM pipe stream descriptor (3 frames/atom) understood by `workers/deep_analyze.py`.
pub fn encode_stream_spec(stream_url: &str) -> String {
    format!("stream:{}", stream_url.trim())
}

/// Format a first-class 5-frame (~1.0 fps Salience Pooling) in-memory RAM stream descriptor.
pub fn encode_stream5_spec(stream_url: &str) -> String {
    format!("stream5:{}", stream_url.trim())
}

/// Resolve direct stream URL + duration_s for any public video URL (for remote `scdet` + `stream5:` promotion).
pub fn resolve_remote_stream_for_scdet(url: &str) -> Result<(String, f64)> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        bail!("Expected http(s) URL to resolve remote stream: {trimmed}");
    }
    if is_direct_stream_media_url(trimmed) {
        let dur = ffprobe_remote_duration_s(trimmed);
        return Ok((trimmed.to_string(), dur));
    }
    let ytdlp = resolve_ytdlp_bin();
    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--no-playlist",
        trimmed,
    ]);
    let output = run_command_with_timeout(&mut cmd, Duration::from_secs(40))?;
    if !output.status.success() {
        bail!(
            "yt-dlp resolve_remote_stream_for_scdet failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let root: Value = serde_json::from_slice(&output.stdout)
        .context("Invalid JSON from remote stream resolver")?;
    let entry = root
        .get("entries")
        .and_then(|e| e.as_array())
        .and_then(|arr| arr.first())
        .cloned()
        .unwrap_or(root);
    let stream_url = pick_lightweight_remote_stream_url(&entry)
        .unwrap_or_else(|| trimmed.to_string());
    let dur_s = entry
        .get("duration")
        .and_then(|x| x.as_f64())
        .filter(|d| *d > 1.0)
        .unwrap_or_else(|| ffprobe_remote_duration_s(&stream_url));
    Ok((stream_url, dur_s))
}

/// Fetch lightweight yt-dlp single-entry JSON metadata (chapters, subtitles, duration, direct stream) with 0 MB video downloaded.
pub fn fetch_youtube_entry_metadata(url: &str) -> Result<Value> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        bail!("Expected http(s) URL for fetch_youtube_entry_metadata");
    }
    let ytdlp = resolve_ytdlp_bin();
    let mut cmd = Command::new(&ytdlp);
    append_ytdlp_auth_args(&mut cmd, true);
    cmd.args([
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--no-playlist",
        trimmed,
    ]);
    let output = run_command_with_timeout(&mut cmd, Duration::from_secs(30))?;
    if !output.status.success() {
        bail!(
            "yt-dlp metadata fetch failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let root: Value = serde_json::from_slice(&output.stdout)?;
    Ok(root
        .get("entries")
        .and_then(|e| e.as_array())
        .and_then(|arr| arr.first())
        .cloned()
        .unwrap_or(root))
}

/// Resolve direct best-effort stream URL from a yt-dlp entry JSON object.
pub(crate) fn pick_stream_url_from_entry(entry: &Value) -> Option<String> {
    pick_lightweight_remote_stream_url(entry)
}

/// Universal 0-MB Internet Video Virtual Ingest: routes YouTube/search queries to storyboard sprites
/// and non-YouTube public video URLs (Vimeo, Archive.org, Wikimedia, MP4/HLS) to sparse HTTP keyframe sampling.
pub fn build_virtual_internet_atoms(
    query_or_url: &str,
    top_n: usize,
    scope: &str,
    phase: &str,
    sprite_dir: &Path,
    max_sheets: usize,
    frames_per_atom: usize,
) -> Result<Vec<MediaAtom>> {
    if is_youtube_query_or_url(query_or_url) {
        build_virtual_youtube_atoms(
            query_or_url,
            top_n,
            scope,
            phase,
            sprite_dir,
            max_sheets,
            frames_per_atom,
        )
    } else {
        build_virtual_remote_video_atoms(
            query_or_url,
            scope,
            phase,
            sprite_dir,
            (max_sheets * 4).clamp(6, 24),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectClipReport {
    pub input_path: String,
    pub start_s: f64,
    pub end_s: f64,
    pub fps: f64,
    pub frame_count: usize,
    pub has_audio: bool,
    pub out_image: String,
}

fn probe_video_dur_audio(video_path: &Path) -> Result<(f64, bool)> {
    let mut cmd = Command::new("ffprobe");
    cmd.args(["-v", "error", "-show_entries", "format=duration:stream=codec_type", "-of", "json"])
        .arg(video_path);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(12))?;
    if !out.status.success() {
        bail!("ffprobe failed on {}", video_path.display());
    }
    let val: Value = serde_json::from_slice(&out.stdout)?;
    let dur_s = val
        .pointer("/format/duration")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(5.0)
        .max(0.5);
    let has_audio = val
        .get("streams")
        .and_then(|s| s.as_array())
        .map(|arr| arr.iter().any(|st| st.get("codec_type").and_then(|c| c.as_str()) == Some("audio")))
        .unwrap_or(false);
    Ok((dur_s, has_audio))
}

/// Real Video Watcher (2-5 fps + exact HH:MM:SS.mmm timestamps + Audio Waveform strip).
pub fn inspect_clip_filmstrip(
    video_path: &Path,
    start_s: f64,
    end_s: f64,
    fps: f64,
    out_jpg: &Path,
) -> Result<InspectClipReport> {
    if !video_path.is_file() {
        bail!("Video file missing: {}", video_path.display());
    }
    if let Some(parent) = out_jpg.parent() {
        fs::create_dir_all(parent)?;
    }

    let (dur_s, has_audio) = probe_video_dur_audio(video_path)?;
    let fps_c = fps.clamp(1.0, 5.0);
    let actual_start = start_s.max(0.0).min((dur_s - 0.5).max(0.0));
    let target_end = if end_s <= actual_start {
        actual_start + 8.0
    } else {
        end_s
    };
    let actual_end = target_end.min(dur_s).min(actual_start + 12.0);
    let span = (actual_end - actual_start).max(0.5);

    let frame_count = ((span * fps_c).ceil() as usize).clamp(2, 36);
    let cols = if frame_count > 20 { 5 } else { 4 };
    let rows = frame_count.div_ceil(cols);
    let grid_w = cols * 320 + (cols + 1) * 4;

    let font_opt = if Path::new(r"C:\Windows\Fonts\arialbd.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/arialbd.ttf':"
    } else {
        ""
    };

    let tmp_grid = out_jpg.with_extension("tmp_grid.png");
    let vf_path = out_jpg.with_extension("inspect_vf.txt");
    let vf_text = format!(
        "setpts=PTS-STARTPTS+{actual_start:.3}/TB,fps={fps_c:.2},\
scale=320:180:force_original_aspect_ratio=decrease,\
pad=320:180:(ow-iw)/2:(oh-ih)/2:black,\
drawbox=x=0:y=0:w=112:h=22:color=black@0.82:t=fill,\
drawtext={font_opt}text='%{{pts\\:hms}}':x=4:y=3:fontsize=15:fontcolor=yellow,\
tile={cols}x{rows}:padding=4:margin=4:color=0x101218"
    );
    fs::write(&vf_path, vf_text)?;

    let mut cmd_grid = Command::new("ffmpeg");
    cmd_grid
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
        .arg(format!("{actual_start:.3}"))
        .arg("-t")
        .arg(format!("{span:.3}"))
        .arg("-i")
        .arg(video_path)
        .arg("-filter_script:v")
        .arg(&vf_path)
        .args(["-frames:v", "1"])
        .arg(&tmp_grid);
    let g_res = run_command_with_timeout(&mut cmd_grid, Duration::from_secs(30));
    let _ = fs::remove_file(&vf_path);
    let g_out = g_res?;
    if !g_out.status.success() || !tmp_grid.is_file() {
        let _ = fs::remove_file(&tmp_grid);
        bail!(
            "ffmpeg inspect-clip grid failed: {}",
            String::from_utf8_lossy(&g_out.stderr).trim()
        );
    }

    let tmp_wave = out_jpg.with_extension("tmp_wave.png");
    let mut rendered_wave = false;
    if has_audio {
        let mut cmd_w = Command::new("ffmpeg");
        cmd_w
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
            .arg(format!("{actual_start:.3}"))
            .arg("-t")
            .arg(format!("{span:.3}"))
            .arg("-i")
            .arg(video_path)
            .args([
                "-filter_complex",
                &format!("aformat=channel_layouts=mono,showwavespic=s={grid_w}x110:colors=0x38bdf8"),
                "-frames:v",
                "1",
            ])
            .arg(&tmp_wave);
        if let Ok(wo) = run_command_with_timeout(&mut cmd_w, Duration::from_secs(20)) {
            if wo.status.success() && tmp_wave.is_file() {
                rendered_wave = true;
            }
        }
    }

    if rendered_wave {
        let mut cmd_stack = Command::new("ffmpeg");
        cmd_stack
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&tmp_grid)
            .arg("-i")
            .arg(&tmp_wave)
            .args(["-filter_complex", "[0:v][1:v]vstack=inputs=2[out]", "-map", "[out]", "-q:v", "3"])
            .arg(out_jpg);
        let st_res = run_command_with_timeout(&mut cmd_stack, Duration::from_secs(20));
        let _ = fs::remove_file(&tmp_grid);
        let _ = fs::remove_file(&tmp_wave);
        let st = st_res?;
        if !st.status.success() || !out_jpg.is_file() {
            bail!(
                "ffmpeg waveform vstack failed: {}",
                String::from_utf8_lossy(&st.stderr).trim()
            );
        }
    } else {
        let _ = fs::remove_file(&tmp_wave);
        let mut cmd_jpg = Command::new("ffmpeg");
        cmd_jpg
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&tmp_grid)
            .args(["-q:v", "3"])
            .arg(out_jpg);
        let jr = run_command_with_timeout(&mut cmd_jpg, Duration::from_secs(15));
        let _ = fs::remove_file(&tmp_grid);
        let jo = jr?;
        if !jo.status.success() || !out_jpg.is_file() {
            bail!(
                "ffmpeg inspect jpg conversion failed: {}",
                String::from_utf8_lossy(&jo.stderr).trim()
            );
        }
    }

    Ok(InspectClipReport {
        input_path: video_path.to_string_lossy().to_string(),
        start_s: actual_start,
        end_s: actual_end,
        fps: fps_c,
        frame_count,
        has_audio: rendered_wave,
        out_image: out_jpg.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_mmss_and_sampling_work() {
        assert_eq!(format_mmss(0.0), "00:00");
        assert_eq!(format_mmss(65.4), "01:05");
        assert_eq!(format_mmss(125.9), "02:06");
        assert_eq!(sample_sheet_indices(10, 4), vec![0, 3, 6, 9]);
        assert_eq!(sample_sheet_indices(3, 4), vec![0, 1, 2]);
        assert_eq!(sample_sheet_indices(7, 1), vec![3]);
    }

    #[test]
    fn editorial_seek_keeps_time_of_late_caption(){
        let events:Vec<_>=(0..150).map(|i|serde_json::json!({"tStartMs":1000*i,"segs":[{"utf8":format!("line {i}")}]})).collect();
        let lines=caption_lines(&serde_json::json!({"events":events}),20000,false);
        assert_eq!(lines[149].start_s,149.);
        assert_eq!(lines[149].text,"line 149");
    }

    #[test]
    fn json3_transcript_parser_collapses_segments() {
        let raw: Value = serde_json::json!({
            "events": [
                { "tStartMs": 1000, "segs": [{"utf8": "Cows"}, {"utf8": " fly over "}] },
                { "tStartMs": 2200, "segs": [{"utf8": "the Swiss Alps\n"}] },
                { "tStartMs": 10500, "segs": [{"utf8": "by helicopter."}] }
            ]
        });
        let lines = parse_json3_transcript(&raw, 10);
        assert_eq!(lines.len(), 2);
        assert!((lines[0].start_s - 1.0).abs() < 0.01);
        assert!(lines[0].text.contains("Cows fly over"));
        assert!(lines[0].text.contains("Swiss Alps"));
        assert_eq!(lines[1].text, "by helicopter.");
    }

    #[test]
    fn resolve_ytdlp_bin_returns_non_empty() {
        assert!(!resolve_ytdlp_bin().is_empty());
    }

    #[test]
    fn virtual_storyboard_chunking_produces_sprite_specs_and_clean_windows() {
        let sheet = PathBuf::from("sheet_0.jpg");
        let cells = vec![
            StoryboardCell { sheet_path: sheet.clone(), x: 0, y: 0, w: 160, h: 90, ts_s: 0.0, step_s: 1.5 },
            StoryboardCell { sheet_path: sheet.clone(), x: 160, y: 0, w: 160, h: 90, ts_s: 1.5, step_s: 1.5 },
            StoryboardCell { sheet_path: sheet.clone(), x: 320, y: 0, w: 160, h: 90, ts_s: 3.0, step_s: 1.5 },
            StoryboardCell { sheet_path: sheet.clone(), x: 480, y: 0, w: 160, h: 90, ts_s: 4.5, step_s: 1.5 },
        ];
        let tr = vec![TranscriptLine { start_s: 1.0, text: "cow helicopter".into() }];
        let atoms = chunk_cells_into_atoms("abc123", "Test", "https://youtu.be/abc123", "cow_test", "now", 30.0, &cells, &tr, 3);
        assert_eq!(atoms.len(), 2);
        assert!(atoms[0].uri.is_empty());
        assert_eq!(atoms[0].virtual_url.as_deref(), Some("https://youtu.be/abc123"));
        assert!(atoms[0].thumb_path.starts_with("sprite:"));
        assert!(atoms[0].thumb_path.contains("0,0,160,90;160,0,160,90;320,0,160,90"));
        assert_eq!(atoms[0].start_ms, 0);
        assert_eq!(atoms[0].end_ms, 4500);
        assert_eq!(atoms[0].transcript, "cow helicopter");
        assert!(atoms[1].start_ms >= atoms[0].end_ms);
    }

    #[test]
    fn inspect_clip_filmstrip_renders_frames_and_waveform() {
        let base = std::env::temp_dir().join("cinecore_inspect_clip_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let vid = base.join("sample.mp4");
        let out_jpg = base.join("inspect.jpg");

        let ok = Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24:duration=2",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=2",
                "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac",
            ])
            .arg(&vid)
            .status()
            .unwrap()
            .success();
        assert!(ok);

        let rep = inspect_clip_filmstrip(&vid, 0.0, 2.0, 4.0, &out_jpg).unwrap();
        assert!(out_jpg.is_file());
        assert!(rep.frame_count >= 4);
        assert!(rep.has_audio);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn append_ytdlp_auth_args_injects_cookies_file_from_env() {
        let tmp = std::env::temp_dir().join("cinecore_dummy_cookies.txt");
        fs::write(&tmp, "# Netscape HTTP Cookie File\n").unwrap();
        env::set_var("CINECORE_YTDLP_COOKIES", &tmp);
        let mut cmd = Command::new("yt-dlp");
        append_ytdlp_auth_args(&mut cmd, true);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        env::remove_var("CINECORE_YTDLP_COOKIES");
        let _ = fs::remove_file(&tmp);
        assert!(args.windows(2).any(|w| w[0] == "--js-runtimes" && w[1] == "node"));
        assert!(args.windows(2).any(|w| w[0] == "--cookies"));
    }

    #[test]
    fn youtube_routing_and_remote_sample_windows_work() {
        assert!(is_youtube_query_or_url("no more bets trailer"));
        assert!(is_youtube_query_or_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(is_youtube_query_or_url("https://youtu.be/dQw4w9WgXcQ"));
        assert!(!is_youtube_query_or_url("https://vimeo.com/123456"));
        assert!(!is_youtube_query_or_url("https://archive.org/download/demo/clip.mp4"));

        let wins = plan_remote_sample_windows(120.0, 8);
        assert_eq!(wins.len(), 8);
        assert!((wins[0].0 - 0.0).abs() < 0.01);
        assert!(wins.last().unwrap().1 <= 120.0 + 0.01);
        for w in wins {
            assert!(w.1 > w.0);
        }
        assert_eq!(
            encode_stream_spec("  https://archive.org/demo.mp4 "),
            "stream:https://archive.org/demo.mp4"
        );
        assert_eq!(
            encode_stream5_spec("  https://archive.org/demo.mp4 "),
            "stream5:https://archive.org/demo.mp4"
        );
    }
}

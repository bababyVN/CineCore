use crate::firewall::is_clean_media_url;
use crate::net::{extract_domain, run_command_with_timeout, stable_id};
use crate::ram_probe::{filter_ram_frames_with_gpu, probe_stream_metadata_in_ram, probe_url_in_ram, sample_keyframes_rgb384_in_ram, RamProbeConfig};
use crate::sniper::{
    fetch_transcript_from_entry, fetch_youtube_entry_metadata, pick_stream_url_from_entry,
    TranscriptLine,
};
use crate::MediaCandidate;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Preserve full Unicode (Vietnamese diacritics, CJK, ASCII) tokens >= 2 chars while stripping filler words.
pub fn unicode_tokens(s: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "from", "that", "this", "into", "của", "và", "các", "một",
        "những", "trong", "cho", "với", "tại", "khi",
    ];
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

pub fn entity_slug(entity: &str) -> String {
    let mut slug = String::new();
    let mut prev_us = true;
    for ch in entity.trim().to_lowercase().chars() {
        if ch.is_alphanumeric() {
            slug.push(ch);
            prev_us = false;
        } else if !prev_us {
            slug.push('_');
            prev_us = true;
        }
    }
    slug.trim_matches('_').to_string()
}

/// Pure subtitle + chapter matcher returning `(start_s, end_s, reason)` avoiding intro 0..10s on long clips.
pub fn pick_best_window_from_metadata(
    duration_s: f64,
    transcripts: &[TranscriptLine],
    chapters: &[(f64, String)],
    query: &str,
    slice_dur_s: f64,
) -> Option<(f64, f64, String)> {
    let q_tokens = unicode_tokens(query);
    if q_tokens.is_empty() || duration_s <= 1.0 {
        return None;
    }
    let eff_slice = slice_dur_s.clamp(4.0, 30.0).min(duration_s);
    let intro_guard = if duration_s > 45.0 { 10.0 } else { 0.0 };

    let mut events: Vec<(f64, HashSet<String>, bool)> = Vec::new();
    for line in transcripts {
        let hits: HashSet<String> = unicode_tokens(&line.text)
            .intersection(&q_tokens)
            .cloned()
            .collect();
        if !hits.is_empty() {
            events.push((line.start_s.max(0.0), hits, false));
        }
    }
    for (ch_s, ch_title) in chapters {
        let hits: HashSet<String> = unicode_tokens(ch_title)
            .intersection(&q_tokens)
            .cloned()
            .collect();
        if !hits.is_empty() {
            events.push((ch_s.max(0.0), hits, true));
        }
    }
    if events.is_empty() {
        return None;
    }
    events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut best_score = 0.0f64;
    let mut best_center = 0.0f64;
    let mut best_tag = "transcript";
    for (i, (t, hits, is_chap)) in events.iter().enumerate() {
        let mut nearby = hits.clone();
        for (u, ohits, _) in events.iter().skip(i + 1).take(12) {
            if *u - *t > 12.0 {
                break;
            }
            nearby.extend(ohits.iter().cloned());
        }
        let mut score = nearby.len() as f64 + hits.len() as f64 * 0.25;
        if *is_chap {
            score += 0.35;
        }
        if *t >= intro_guard {
            score += 0.20;
        }
        if score > best_score {
            best_score = score;
            best_center = *t;
            best_tag = if *is_chap { "chapter" } else { "transcript" };
        }
    }
    if best_score <= 0.0 {
        return None;
    }

    let max_start = (duration_s - eff_slice).max(0.0);
    let raw_start = (best_center - eff_slice * 0.35).clamp(0.0, max_start);
    let start_s = if intro_guard > 0.0 && raw_start < intro_guard && max_start >= intro_guard && best_center >= intro_guard {
        intro_guard.min(max_start)
    } else {
        raw_start
    };
    let end_s = (start_s + eff_slice).min(duration_s);
    Some((
        start_s,
        end_s,
        format!("{best_tag}_match@{start_s:.1}s(hits={best_score:.1})"),
    ))
}

fn gpu_worker_paths() -> Option<(PathBuf, PathBuf)> {
    let py = env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python());
    let script = env::var("CINECORE_ANALYZER")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("workers").join("deep_analyze.py"));
    if py.is_file() && script.is_file() {
        Some((py, script))
    } else {
        None
    }
}

/// Probe up to 3 non-intro timestamps (`22%`, `50%`, `75%`) in RAM with SigLIP2 and pick cleanest match.
pub fn pick_best_stream_offset_in_ram(stream_url: &str, duration_s: f64, query: &str, slice_dur_s: f64) -> f64 {
    if duration_s <= slice_dur_s + 2.0 {
        return 0.3;
    }
    let ratios = if duration_s > 45.0 { [0.22, 0.50, 0.75] } else { [0.15, 0.45, 0.75] };
    let max_start = (duration_s - slice_dur_s).max(0.0);
    let cfg = RamProbeConfig::default();
    let Some((py, script)) = gpu_worker_paths() else {
        return (duration_s * 0.25).clamp(2.0, max_start.max(2.0));
    };

    let mut best_start = (duration_s * 0.22).clamp(2.0, max_start.max(2.0));
    let mut best_score = f64::NEG_INFINITY;
    for r in ratios {
        let cand_s = (duration_s * r).clamp(1.0, max_start.max(1.0));
        if let Ok(frames) = sample_keyframes_rgb384_in_ram(stream_url, (cand_s + slice_dur_s * 0.5).min(duration_s), 1) {
            if let Ok(mut meta) = probe_stream_metadata_in_ram(stream_url, &cfg) {
                meta.frames_rgb384 = frames;
                meta.url = format!("{stream_url}#t={cand_s:.1}");
                if let Ok(verdicts) = filter_ram_frames_with_gpu(&[meta], query, query, &py, &script) {
                    if let Some(v) = verdicts.first() {
                        if v.pass && v.combined_score > best_score {
                            best_score = v.combined_score;
                            best_start = cand_s;
                        }
                    }
                }
            }
        }
    }
    best_start
}

/// Smart Seek for YouTube: transcript/chapters first (0 MB video), then distributed RAM probe, never blind 15..27s!
pub fn find_best_youtube_window_s(url: &str, query: &str, slice_dur_s: f64) -> Option<(f64, f64, String)> {
    let entry = fetch_youtube_entry_metadata(url).ok()?;
    let duration_s = entry.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if duration_s < 4.0 {
        return None;
    }
    let transcripts = fetch_transcript_from_entry(&entry);
    let chapters: Vec<(f64, String)> = entry
        .get("chapters")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let s = item.get("start_time").and_then(|x| x.as_f64())?;
                    let t = item.get("title").and_then(|x| x.as_str()).unwrap_or("");
                    Some((s, t.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    if let Some(hit) = pick_best_window_from_metadata(duration_s, &transcripts, &chapters, query, slice_dur_s) {
        return Some(hit);
    }

    let eff_slice = slice_dur_s.clamp(4.0, 20.0).min(duration_s);
    if let Some(stream) = pick_stream_url_from_entry(&entry) {
        let start_s = pick_best_stream_offset_in_ram(&stream, duration_s, query, eff_slice);
        return Some((start_s, (start_s + eff_slice).min(duration_s), "ram_probe_seek".into()));
    }

    let max_start = (duration_s - eff_slice).max(0.0);
    let start_s = if duration_s > 45.0 { (duration_s * 0.25).min(max_start) } else { 2.0f64.min(max_start) };
    Some((start_s, (start_s + eff_slice).min(duration_s), "non_intro_midpoint".into()))
}

pub fn select_direct_stream_offset_s(stream_url: &str, query: &str, provider: &str, slice_dur_s: f64) -> (f64, f64) {
    if provider == "mixkit_video" || stream_url.contains("assets.mixkit.co") {
        return (0.3, 10.0);
    }
    if let Ok(meta) = probe_stream_metadata_in_ram(stream_url, &RamProbeConfig::default()) {
        if meta.duration_s > 36.0 {
            let st = pick_best_stream_offset_in_ram(stream_url, meta.duration_s, query, slice_dur_s);
            return (st, slice_dur_s);
        }
    }
    (2.0, slice_dur_s)
}

/// Optional In-RAM verification for direct video streams prior to downloading slices.
pub fn verify_candidate_in_ram(cand: &MediaCandidate, query: &str) -> bool {
    if cand.kind != "video" || cand.media_url.contains("youtube.com") || cand.media_url.contains("youtu.be") {
        return true;
    }
    let cfg = RamProbeConfig::default();
    let Ok(res) = probe_url_in_ram(&cand.media_url, &cfg) else {
        return true; // Network/probe hiccup should not block valid URLs silently
    };
    if !res.physics_pass {
        return false;
    }
    if let Some((py, script)) = gpu_worker_paths() {
        if let Ok(verdicts) = filter_ram_frames_with_gpu(&[res], query, query, &py, &script) {
            if let Some(v) = verdicts.first() {
                return v.pass;
            }
        }
    }
    true
}

/// Run InsightFace verification when `reference_faces/<entity>` exists (for both photos AND extracted video mid-frames).
/// Returns `None` if no reference gallery exists or face_verify is unavailable; `Some(true/false)` otherwise.
pub fn verify_face_if_gallery_exists(media_path: &Path, is_video: bool, entity: &str, phase: &str) -> Option<bool> {
    let slug = entity_slug(entity);
    if slug.is_empty() {
        return None;
    }
    let ref_root = env::var("CINECORE_REFERENCE_FACES")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("reference_faces"));
    let era = match phase.trim().to_ascii_lowercase().as_str() {
        "then" => "then",
        "now" => "now",
        _ => "",
    };
    let folder = ref_root.join(&slug);
    let wanted = if !era.is_empty() && folder.join(era).is_dir() { folder.join(era) } else { folder };
    if !wanted.is_dir() {
        return None;
    }

    let script = PathBuf::from("workers").join("face_verify.py");
    if !script.is_file() {
        return None;
    }
    let py = env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python());

    let mut temp_frame: Option<PathBuf> = None;
    let image_target = if is_video {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let fp = env::temp_dir().join(format!("cc_face_{uniq}.jpg"));
        let mut ff = Command::new("ffmpeg");
        ff.args(["-hide_banner", "-loglevel", "error", "-y", "-ss", "2.0", "-i"])
            .arg(media_path)
            .args(["-frames:v", "1", "-q:v", "2"])
            .arg(&fp);
        if run_command_with_timeout(&mut ff, Duration::from_secs(10)).ok().is_some_and(|o| o.status.success()) && fp.is_file() {
            temp_frame = Some(fp.clone());
            fp
        } else {
            return None;
        }
    } else {
        media_path.to_path_buf()
    };

    let mut cmd = Command::new(&py);
    cmd.arg(&script)
        .args(["--image"])
        .arg(&image_target)
        .args(["--entity", entity]);
    if !era.is_empty() {
        cmd.args(["--era", era]);
    }
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(20));
    if let Some(tf) = temp_frame {
        let _ = fs::remove_file(tf);
    }
    match out.ok()?.status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Convert `workers/web_extract.py` output JSON (`images[]`) into clean `MediaCandidate` entries with paragraph context.
pub fn load_article_index_candidates(article_json: &Path, query: &str, scope: &str, phase: &str) -> Result<Vec<MediaCandidate>> {
    let raw = fs::read_to_string(article_json)?;
    let val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    let q_tokens = unicode_tokens(query);
    let mut out = Vec::new();
    let Some(arr) = val.get("images").and_then(|x| x.as_array()) else {
        return Ok(out);
    };
    for item in arr {
        let url = item.get("hd_url").and_then(|x| x.as_str()).unwrap_or("").trim();
        if url.is_empty() || !is_clean_media_url(url) {
            continue;
        }
        let page_url = item.get("page_url").and_then(|x| x.as_str()).unwrap_or("");
        let title = item.get("title").and_then(|x| x.as_str()).unwrap_or("");
        let ctx = item.get("context_text").and_then(|x| x.as_str()).unwrap_or("");
        let overlap = unicode_tokens(&format!("{title} {ctx}")).intersection(&q_tokens).count() as f64;
        out.push(MediaCandidate {
            candidate_id: stable_id("art", url),
            query: query.to_string(),
            scope: scope.to_string(),
            phase: if phase.is_empty() { "now".into() } else { phase.to_string() },
            provider: "web_extract_article".into(),
            domain: extract_domain(page_url),
            kind: "photo".into(),
            title: title.to_string(),
            media_url: url.to_string(),
            page_url: page_url.to_string(),
            thumb_url: url.to_string(),
            snippet: ctx.chars().take(300).collect(),
            width: 0,
            height: 0,
            duration_s: 0.0,
            relevance_score: 0.65 + (overlap * 0.25).min(1.5),
            tags: vec!["article_captioned".into()],
            origin_packs: Vec::new(),
            ephemeral: false,
        });
    }
    Ok(out)
}

pub fn is_direct_range_eligible_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return false;
    }
    if low.contains("youtube.com/watch") || low.contains("youtu.be/") || low.contains(".m3u8") {
        return false;
    }
    let path_part = low.split('?').next().unwrap_or(&low);
    path_part.ends_with(".mp4") || path_part.ends_with(".m4v") || path_part.ends_with(".mov")
}

/// Fast HTTP 206 Range `moov`/`sidx` byte-range slice via `workers/media_range.py` (never falls back to full download).
pub fn try_http_range_sidx_slice(url: &str, start_s: f64, end_s: f64, out_mp4: &Path) -> Option<PathBuf> {
    if !is_direct_range_eligible_url(url) || end_s <= start_s || end_s - start_s > 30.0 {
        return None;
    }
    let script = env::var("CINECORE_WORKERS_DIR")
        .ok()
        .map(|d| PathBuf::from(d).join("media_range.py"))
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = PathBuf::from("workers/media_range.py");
            p.is_file().then_some(p)
        })?;
    let py = env::var("CINECORE_PYTHON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let v = Path::new("F:\\ai_movie_editor\\.venv\\Scripts\\python.exe");
            v.is_file().then(|| v.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "python".to_string());
    let mut cmd = Command::new(py);
    cmd.env("PYTHONUTF8", "1")
        .arg(script)
        .args([
            "--url",
            url,
            "--start",
            &format!("{start_s:.2}"),
            "--end",
            &format!("{end_s:.2}"),
            "--out",
        ])
        .arg(out_mp4);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(20)).ok()?;
    (out.status.success() && out_mp4.is_file()).then(|| out_mp4.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_smart_seek_matches_vietnamese_and_skips_intro() {
        let lines = vec![
            TranscriptLine { start_s: 3.0, text: "Chào mừng các bạn quay lại kênh".into() },
            TranscriptLine { start_s: 78.5, text: "Tín hiệu radar cuối cùng của chuyến bay MH370 biến mất lúc nửa đêm".into() },
            TranscriptLine { start_s: 140.0, text: "Kết thúc video hôm nay".into() },
        ];
        let win = pick_best_window_from_metadata(200.0, &lines, &[], "Tín hiệu radar chuyến bay MH370", 14.0).unwrap();
        assert!(win.0 >= 68.0 && win.0 <= 80.0, "got window {:?}", win);
        assert!(win.2.contains("transcript_match"));
    }

    #[test]
    fn gallery_absent_returns_none_without_error() {
        assert_eq!(verify_face_if_gallery_exists(Path::new("nonexistent.jpg"), false, "Người Lạ Không Có Gallery", "now"), None);
    }

    #[test]
    fn direct_range_url_eligibility_filters_youtube_and_hls() {
        assert!(is_direct_range_eligible_url("https://archive.org/download/clip/demo.mp4"));
        assert!(!is_direct_range_eligible_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(!is_direct_range_eligible_url("https://cdn.example.com/live/master.m3u8"));
    }
}

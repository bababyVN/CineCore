use crate::firewall::is_clean_media_url;
use crate::net::{extract_domain, run_command_with_timeout, stable_id};
use crate::ram_probe::{
    filter_ram_frames_with_gpu, probe_stream_metadata_in_ram, probe_url_in_ram, RamProbeConfig,
};
use crate::sniper::{fetch_youtube_entry_metadata, pick_stream_url_from_entry, TranscriptLine};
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
    let start_s = if intro_guard > 0.0
        && raw_start < intro_guard
        && max_start >= intro_guard
        && best_center >= intro_guard
    {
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
    if (py.is_file() || py == PathBuf::from("python") || py == PathBuf::from("python3"))
        && script.is_file()
    {
        Some((py, script))
    } else {
        None
    }
}

/// Search a bounded set of actual intervals. Transcript hits are proposals,
/// never proof that the requested object is visible.
fn starts(duration: f64, length: f64, hint: Option<f64>) -> Vec<f64> {
    let last = (duration - length).max(0.0);
    let mut out = Vec::new();
    for t in hint
        .into_iter()
        .chain([0., 0.25 * last, 0.5 * last, 0.75 * last, last])
    {
        let t = t.clamp(0., last);
        if out.iter().all(|x: &f64| (*x - t).abs() >= 0.5) {
            out.push(t);
        }
    }
    out
}

fn window_score(samples: [Option<f64>; 3], transcript_hit: bool) -> Option<f64> {
    let pair = samples
        .windows(2)
        .filter_map(|p| Some(p[0]?.min(p[1]?)))
        .max_by(f64::total_cmp)?;
    if pair < 0.085 {
        return None;
    }
    let mean = samples.into_iter().flatten().sum::<f64>() / 3.;
    Some(0.7 * pair + 0.3 * mean + if transcript_hit { 0.008 } else { 0. })
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Selection {
    pub line: Option<String>,
    pub dialogue: bool,
    pub duration_ms: u64,
}
impl Selection {
    pub fn from_node(n: &cinecore_ir::StoryNode) -> Self {
        Self {
            line: n.requested_line().map(str::to_owned),
            dialogue: n.tier == cinecore_ir::BeatTier::Quote,
            duration_ms: n.duration_ms(),
        }
    }
    pub fn key(&self) -> String {
        stable_id("seek", &serde_json::to_string(self).unwrap_or_default())
    }
}
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Pick {
    pub start: f64,
    pub end: f64,
    pub score: f64,
    pub caption: bool,
    pub focus_start: f64,
    pub focus_end: f64,
}

impl Pick {
    // A caption may break a near tie, never override a large visual mismatch.
    pub(crate) fn rank(self)->f64{self.score+if self.caption{0.012}else{0.}}
}

#[test]
fn editorial_caption_only_breaks_close_ties(){
    let raw=Pick{start:0.,end:10.,score:0.16,caption:false,focus_start:0.,focus_end:2.};
    assert!(raw.rank()>Pick{score:0.09,caption:true,..raw}.rank());
    assert!(raw.rank()<Pick{score:0.155,caption:true,..raw}.rank());
}

// Locate complete utterances, never substrings inside a negation. The local
// transcript must still validate the final cut, including neighboring speech.
fn line_anchors(lines: &[TranscriptLine], target: &str, len: f64, duration: f64) -> Vec<f64> {
    let mut hits = Vec::new();
    for (i, first) in lines.iter().enumerate() {
        if !first.start_s.is_finite() || first.start_s < 0. || first.start_s >= duration {
            continue;
        }
        let mut text = String::new();
        for line in lines.iter().skip(i).take(8) {
            if line.start_s < first.start_s || line.start_s - first.start_s >= len - 0.5 {
                break;
            }
            text.push(' ');
            text.push_str(&line.text);
            if cinecore_ir::same_label(&text, target) {
                let s = (first.start_s - 0.5).max(0.);
                if !hits.contains(&s) {
                    hits.push(s);
                }
                break;
            }
        }
        if hits.len() == 5 {
            break;
        }
    }
    hits
}

fn verified_window(
    stream: &str,
    duration: f64,
    query: &str,
    length: f64,
    hint: Option<f64>,
    lines: &[TranscriptLine],
    intent: &Selection,
) -> Option<Pick> {
    let (py, script) = gpu_worker_paths()?;
    let meta = probe_stream_metadata_in_ram(stream, &RamProbeConfig::default()).ok()?;
    if !meta.physics_pass || query.trim().is_empty() {
        return None;
    }
    let dur = if duration > 0.0 {
        duration.min(meta.duration_s)
    } else {
        meta.duration_s
    };
    let need = intent.duration_ms as f64 / 1000.;
    let len = length.max(need + 2.).min(dur).min(90.);
    if len < 1.0 || len < need {
        return None;
    }
    let exact = intent
        .line
        .as_deref()
        .map(|t| line_anchors(lines, t, len, dur))
        .unwrap_or_default();
    let windows = if exact.is_empty() {
        starts(dur, len, hint)
    } else {
        exact.clone()
    };
    let focus_range = |start: f64| {
        if need <= 0. {
            return (start, start + len);
        }
        if !exact.is_empty() {
            return (start, (start + need + 0.5).min(dur));
        }
        let center = if hint.is_some_and(|t| (t - start).abs() < 0.5) {
            0.35
        } else {
            0.5
        };
        let offset = (center * len - need / 2.).clamp(0., len - need);
        (start + offset, start + offset + need)
    };
    let mut batch = Vec::new();
    let mut positions = Vec::new();
    for (i, &start) in windows.iter().enumerate() {
        let (lo, hi) = focus_range(start);
        if hi - lo < need {
            continue;
        }
        for (j, r) in [0.2, 0.5, 0.8].into_iter().enumerate() {
            if let Ok(frames) = crate::ram_probe::sample_at_seconds(stream, &[lo + (hi - lo) * r]) {
                let mut row = meta.clone();
                row.url = format!("window-{i}-{j}");
                row.frames_rgb384 = frames;
                batch.push(row);
                positions.push((i, j));
            }
        }
    }
    let results = filter_ram_frames_with_gpu(&batch, query, query, &py, &script).ok()?;
    let mut scores = vec![[None; 3]; windows.len()];
    for ((i, j), v) in positions.into_iter().zip(results) {
        if v.pass && v.cue_sim.is_finite() {
            scores[i][j] = Some(v.cue_sim);
        }
    }
    windows
        .into_iter()
        .enumerate()
        .filter_map(|(i, start)| {
            let anchored = hint.is_some_and(|t| (t - start).abs() < 0.5);
            let score = window_score(scores[i], anchored)?;
            let (focus_start, focus_end) = focus_range(start);
            let start = start.min(dur - len);
            Some(Pick {
                start,
                end: start + len,
                score,
                caption: !exact.is_empty(),
                focus_start,
                focus_end,
            })
        })
        .max_by(|a, b| a.score.total_cmp(&b.score))
}

pub fn find_best_youtube_window_s(
    url: &str,
    query: &str,
    slice_dur_s: f64,
) -> Option<(f64, f64, String)> {
    youtube_pick(url, query, slice_dur_s, &Selection::default())
        .map(|p| (p.start, p.end, format!("visual_support={:.4}", p.score)))
}

fn youtube_pick(url: &str, query: &str, slice_dur_s: f64, intent: &Selection) -> Option<Pick> {
    let entry = fetch_youtube_entry_metadata(url).ok()?;
    let duration_s = entry
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if duration_s < 4.0 {
        return None;
    }
    let prefer_vi = intent
        .line
        .as_deref()
        .unwrap_or(query)
        .chars()
        .any(|c| matches!(c, 'đ' | 'Đ' | 'ạ'..='ỹ' | 'ơ' | 'ư' | 'ă'));
    let transcripts = crate::sniper::seek_transcript(&entry, prefer_vi);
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

    let hint =
        pick_best_window_from_metadata(duration_s, &transcripts, &chapters, query, slice_dur_s)
            .map(|v| v.0);
    let stream = pick_stream_url_from_entry(&entry)?;
    let mut p = verified_window(
        &stream,
        duration_s,
        query,
        slice_dur_s,
        hint,
        &transcripts,
        intent,
    )?;
    if intent.dialogue {
        let audio = entry
            .get("formats")?
            .as_array()?
            .iter()
            .filter(|f| {
                f["acodec"].as_str().is_some_and(|v| v != "none")
                    && f["url"].as_str().is_some_and(|s| s.starts_with("https://"))
            })
            .min_by_key(|f| {
                (
                    f["vcodec"].as_str() != Some("none"),
                    f["abr"].as_f64().unwrap_or(128.) as u32,
                )
            })?;
        p.score += audibility(audio["url"].as_str()?, p)?;
    }
    Some(p)
}

// A bounded local level check only. Energy never certifies dialogue or speaker identity.
fn audibility(url: &str, p: Pick) -> Option<f64> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-rw_timeout",
        "6000000",
        "-ss",
        &format!("{:.3}", p.focus_start),
        "-i",
        url,
        "-t",
        &format!("{:.3}", p.focus_end - p.focus_start),
        "-vn",
        "-ac",
        "1",
        "-ar",
        "8000",
        "-f",
        "s16le",
        "pipe:1",
    ]);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(15)).ok()?;
    if !out.status.success()
        || out.stdout.len() < 3200
        || (out.stdout.len() as f64) < (p.focus_end - p.focus_start) * 14400.
    {
        return None;
    }
    let mut peak_count = 0;
    let mut sum = 0.;
    for pair in out.stdout.chunks_exact(2) {
        let v = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.;
        sum += v * v;
        if v.abs() > 0.999 {
            peak_count += 1;
        }
    }
    let count = (out.stdout.len() / 2) as f64;
    if (sum / count).sqrt() < 0.0018 {
        return None;
    }
    Some(if peak_count as f64 / count > 0.01 {
        -0.012
    } else {
        0.
    })
}

pub(crate) fn inspect(c: &MediaCandidate, s: &Selection) -> Option<Pick> {
    if c.media_url.contains("youtube.com") || c.media_url.contains("youtu.be") {
        youtube_pick(&c.media_url, &c.query, 14., s)
    } else if crate::is_direct_video_url(&c.media_url) {
        let mut p = verified_window(&c.media_url, 0., &c.query, 12., None, &[], s)?;
        if s.dialogue {
            p.score += audibility(&c.media_url, p)?;
        }
        Some(p)
    } else {
        None
    }
}

pub fn select_direct_stream_offset_s(
    stream_url: &str,
    query: &str,
    _provider: &str,
    slice_dur_s: f64,
) -> Option<(f64, f64)> {
    verified_window(
        stream_url,
        0.,
        query,
        slice_dur_s,
        None,
        &[],
        &Selection::default(),
    )
    .map(|p| (p.start, p.end - p.start))
}

/// Optional In-RAM verification for direct video streams prior to downloading slices.
pub fn verify_candidate_in_ram(cand: &MediaCandidate, query: &str) -> bool {
    if cand.kind != "video"
        || cand.media_url.contains("youtube.com")
        || cand.media_url.contains("youtu.be")
    {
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
pub fn verify_face_if_gallery_exists(
    media_path: &Path,
    is_video: bool,
    entity: &str,
    phase: &str,
) -> Option<bool> {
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
    let wanted = if !era.is_empty() && folder.join(era).is_dir() {
        folder.join(era)
    } else {
        folder
    };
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
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let fp = env::temp_dir().join(format!("cc_face_{uniq}.jpg"));
        let mut ff = Command::new("ffmpeg");
        ff.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            "2.0",
            "-i",
        ])
        .arg(media_path)
        .args(["-frames:v", "1", "-q:v", "2"])
        .arg(&fp);
        if run_command_with_timeout(&mut ff, Duration::from_secs(10))
            .ok()
            .is_some_and(|o| o.status.success())
            && fp.is_file()
        {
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
pub fn load_article_index_candidates(
    article_json: &Path,
    query: &str,
    scope: &str,
    phase: &str,
) -> Result<Vec<MediaCandidate>> {
    let raw = fs::read_to_string(article_json)?;
    let val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    let q_tokens = unicode_tokens(query);
    let mut out = Vec::new();
    let Some(arr) = val.get("images").and_then(|x| x.as_array()) else {
        return Ok(out);
    };
    for item in arr {
        let url = item
            .get("hd_url")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim();
        if url.is_empty() || !is_clean_media_url(url) {
            continue;
        }
        let page_url = item.get("page_url").and_then(|x| x.as_str()).unwrap_or("");
        let title = item.get("title").and_then(|x| x.as_str()).unwrap_or("");
        let ctx = item
            .get("context_text")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let overlap = unicode_tokens(&format!("{title} {ctx}"))
            .intersection(&q_tokens)
            .count() as f64;
        out.push(MediaCandidate {
            candidate_id: stable_id("art", url),
            query: query.to_string(),
            scope: scope.to_string(),
            phase: if phase.is_empty() {
                "now".into()
            } else {
                phase.to_string()
            },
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
pub fn try_http_range_sidx_slice(
    url: &str,
    start_s: f64,
    end_s: f64,
    out_mp4: &Path,
) -> Option<PathBuf> {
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
    fn editorial_anchors_reject_negation_and_keep_late_captions() {
        let lines = vec![
            TranscriptLine {
                start_s: 1.,
                text: "Tôi không đi".into(),
            },
            TranscriptLine {
                start_s: 901.,
                text: "Tôi".into(),
            },
            TranscriptLine {
                start_s: 902.,
                text: "đi!".into(),
            },
        ];
        assert_eq!(line_anchors(&lines, "Tôi đi", 12., 904.), vec![900.5]);
    }

    #[test]
    fn editorial_metadata_cannot_override_unrelated_images() {
        assert_eq!(starts(6., 12., None), [0.]);
        assert_eq!(starts(100., 12., Some(46.)), [46., 0., 22., 44., 66., 88.]);
        assert_eq!(
            window_score([Some(0.01), Some(0.7), Some(0.01)], true),
            None
        );
        assert_eq!(window_score([Some(0.2), None, Some(0.2)], true), None);
        assert!(window_score([Some(0.16), Some(0.17), None], false).is_some());
    }

    #[test]
    fn unicode_smart_seek_matches_vietnamese_and_skips_intro() {
        let lines = vec![
            TranscriptLine {
                start_s: 3.0,
                text: "Chào mừng các bạn quay lại kênh".into(),
            },
            TranscriptLine {
                start_s: 78.5,
                text: "Tín hiệu radar cuối cùng của chuyến bay MH370 biến mất lúc nửa đêm".into(),
            },
            TranscriptLine {
                start_s: 140.0,
                text: "Kết thúc video hôm nay".into(),
            },
        ];
        let win = pick_best_window_from_metadata(
            200.0,
            &lines,
            &[],
            "Tín hiệu radar chuyến bay MH370",
            14.0,
        )
        .unwrap();
        assert!(win.0 >= 68.0 && win.0 <= 80.0, "got window {:?}", win);
        assert!(win.2.contains("transcript_match"));
    }

    #[test]
    fn gallery_absent_returns_none_without_error() {
        assert_eq!(
            verify_face_if_gallery_exists(
                Path::new("nonexistent.jpg"),
                false,
                "Người Lạ Không Có Gallery",
                "now"
            ),
            None
        );
    }

    #[test]
    fn direct_range_url_eligibility_filters_youtube_and_hls() {
        assert!(is_direct_range_eligible_url(
            "https://archive.org/download/clip/demo.mp4"
        ));
        assert!(!is_direct_range_eligible_url(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
        assert!(!is_direct_range_eligible_url(
            "https://cdn.example.com/live/master.m3u8"
        ));
    }
}

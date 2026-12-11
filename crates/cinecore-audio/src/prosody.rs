use anyhow::{bail, Context, Result};
use cinecore_ir::DirectorBlueprint;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PauseWindow {
    pub start_ms: u64,
    pub end_ms: u64,
    pub mid_ms: u64,
    pub duration_ms: u64,
    pub avg_db: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmphasisPeak {
    pub time_ms: u64,
    pub peak_db: f32,
    pub delta_db: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceProsodyProfile {
    pub voice_path: String,
    pub duration_ms: u64,
    pub frame_ms: u64,
    pub median_speech_db: f32,
    #[serde(default)]
    pub pauses: Vec<PauseWindow>,
    #[serde(default)]
    pub emphasis_peaks: Vec<EmphasisPeak>,
}

impl VoiceProsodyProfile {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read VoiceProsodyProfile: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid VoiceProsodyProfile JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// Pure-Rust RMS envelope analyzer over mono s16le PCM samples.
pub fn analyze_pcm_s16le(
    samples: &[i16],
    sample_rate: u32,
    frame_ms: u64,
    voice_path: &str,
) -> VoiceProsodyProfile {
    let fms = frame_ms.clamp(10, 100);
    let step = ((sample_rate as u64 * fms) / 1000).max(1) as usize;
    let total_dur_ms = ((samples.len() as u64) * 1000) / (sample_rate.max(1) as u64);

    if samples.is_empty() {
        return VoiceProsodyProfile {
            voice_path: voice_path.to_string(),
            duration_ms: 0,
            frame_ms: fms,
            median_speech_db: -20.0,
            pauses: Vec::new(),
            emphasis_peaks: Vec::new(),
        };
    }

    let mut frame_dbs: Vec<f32> = Vec::with_capacity(samples.len() / step + 1);
    for chunk in samples.chunks(step) {
        let sum_sq: f64 = chunk
            .iter()
            .map(|&s| {
                let norm = s as f64 / 32768.0;
                norm * norm
            })
            .sum();
        let rms = (sum_sq / chunk.len() as f64).sqrt();
        let db = if rms <= 1e-4 {
            -80.0
        } else {
            (20.0 * rms.log10()).max(-80.0) as f32
        };
        frame_dbs.push(db);
    }

    let mut active: Vec<f32> = frame_dbs.iter().copied().filter(|&db| db > -48.0).collect();
    let median_speech_db = if active.is_empty() {
        -24.0
    } else {
        active.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        active[active.len() / 2]
    };

    let silence_thresh = (median_speech_db - 18.0).min(-34.0);
    let min_pause_frames = (180 / fms).max(2) as usize;

    let mut pauses = Vec::new();
    let mut run_start: Option<usize> = None;
    let mut run_sum_db = 0.0f32;
    for (idx, &db) in frame_dbs.iter().enumerate() {
        if db < silence_thresh {
            if run_start.is_none() {
                run_start = Some(idx);
                run_sum_db = 0.0;
            }
            run_sum_db += db;
        } else if let Some(st) = run_start.take() {
            let len = idx - st;
            if len >= min_pause_frames {
                let start_ms = st as u64 * fms;
                let end_ms = idx as u64 * fms;
                pauses.push(PauseWindow {
                    start_ms,
                    end_ms,
                    mid_ms: (start_ms + end_ms) / 2,
                    duration_ms: end_ms.saturating_sub(start_ms),
                    avg_db: run_sum_db / len as f32,
                });
            }
        }
    }
    if let Some(st) = run_start {
        let len = frame_dbs.len() - st;
        if len >= min_pause_frames {
            let start_ms = st as u64 * fms;
            let end_ms = (frame_dbs.len() as u64 * fms).min(total_dur_ms);
            pauses.push(PauseWindow {
                start_ms,
                end_ms,
                mid_ms: (start_ms + end_ms) / 2,
                duration_ms: end_ms.saturating_sub(start_ms),
                avg_db: run_sum_db / len as f32,
            });
        }
    }

    let emph_thresh = median_speech_db + 5.5;
    let mut emphasis_peaks: Vec<EmphasisPeak> = Vec::new();
    let mut last_peak_ms: Option<u64> = None;
    for idx in 1..frame_dbs.len().saturating_sub(1) {
        let cur = frame_dbs[idx];
        if cur >= emph_thresh && cur >= frame_dbs[idx - 1] && cur > frame_dbs[idx + 1] {
            let t_ms = idx as u64 * fms;
            if last_peak_ms.map(|p| t_ms.saturating_sub(p) >= 1200).unwrap_or(true) {
                emphasis_peaks.push(EmphasisPeak {
                    time_ms: t_ms,
                    peak_db: cur,
                    delta_db: cur - median_speech_db,
                });
                last_peak_ms = Some(t_ms);
            }
        }
    }

    VoiceProsodyProfile {
        voice_path: voice_path.to_string(),
        duration_ms: total_dur_ms,
        frame_ms: fms,
        median_speech_db,
        pauses,
        emphasis_peaks,
    }
}

/// Decode any voice audio file via FFmpeg into 16kHz mono s16le PCM and analyze breath pauses & emphasis peaks.
pub fn analyze_voice_prosody(voice_path: &Path) -> Result<VoiceProsodyProfile> {
    if !voice_path.is_file() {
        bail!("Voice audio file not found: {}", voice_path.display());
    }
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(voice_path)
        .args(["-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"])
        .output()
        .with_context(|| format!("Failed to decode voice with ffmpeg: {}", voice_path.display()))?;
    if !out.status.success() {
        bail!(
            "ffmpeg PCM decode failed for {}: {}",
            voice_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let mut samples = Vec::with_capacity(out.stdout.len() / 2);
    for pair in out.stdout.chunks_exact(2) {
        samples.push(i16::from_le_bytes([pair[0], pair[1]]));
    }
    Ok(analyze_pcm_s16le(
        &samples,
        16_000,
        20,
        &voice_path.to_string_lossy(),
    ))
}

/// Snap interior beat cut points (`nodes[i].end_ms == nodes[i+1].start_ms`) to nearby natural voice pauses
/// while strictly preserving both `min_clip_ms` and the 0ms gap invariant.
pub fn snap_blueprint_to_prosody(
    bp: &mut DirectorBlueprint,
    profile: &VoiceProsodyProfile,
    max_snap_ms: u64,
    min_clip_ms: u64,
) -> usize {
    if bp.nodes.len() < 2 || profile.pauses.is_empty() {
        return 0;
    }
    let mut snapped = 0usize;
    for i in 0..(bp.nodes.len() - 1) {
        let cur_cut = bp.nodes[i].end_ms;
        if cur_cut != bp.nodes[i + 1].start_ms {
            continue;
        }
        let left_start = bp.nodes[i].start_ms;
        let right_end = bp.nodes[i + 1].end_ms;

        let mut best_target: Option<(u64, u64)> = None;
        for pw in &profile.pauses {
            let dist = pw.mid_ms.abs_diff(cur_cut);
            if dist > 20 && dist <= max_snap_ms {
                let left_dur = pw.mid_ms.saturating_sub(left_start);
                let right_dur = right_end.saturating_sub(pw.mid_ms);
                if pw.mid_ms > left_start
                    && pw.mid_ms < right_end
                    && left_dur >= min_clip_ms
                    && right_dur >= min_clip_ms
                {
                    if best_target.map(|(_, bd)| dist < bd).unwrap_or(true) {
                        best_target = Some((pw.mid_ms, dist));
                    }
                }
            }
        }

        if let Some((target_ms, _)) = best_target {
            bp.nodes[i].end_ms = target_ms;
            bp.nodes[i + 1].start_ms = target_ms;
            snapped += 1;
        }
    }
    snapped
}

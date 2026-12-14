pub use cinecore_ir::{Energy, EnergyPhase, MusicStructureMap};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BgmBeatGrid {
    pub bpm: f32,
    #[serde(default)]
    pub beats_ms: Vec<u64>,
    #[serde(default)]
    pub downbeats_ms: Vec<u64>,
}

/// Pure-Rust onset autocorrelation beat tracker over 16kHz (or any sample rate) mono s16le PCM.
pub fn detect_pcm_beats(samples: &[i16], sample_rate: u32) -> BgmBeatGrid {
    let sr = sample_rate.max(1) as u64;
    let total_dur_ms = ((samples.len() as u64) * 1000) / sr;
    let hop_ms = 20u64;
    let hop_samples = ((sr * hop_ms) / 1000).max(1) as usize;

    if samples.len() < hop_samples * 25 {
        return BgmBeatGrid::default();
    }

    let rms_env: Vec<f32> = samples
        .chunks(hop_samples)
        .map(|ch| {
            let sum_sq: f64 = ch
                .iter()
                .map(|&s| {
                    let v = s as f64 / 32768.0;
                    v * v
                })
                .sum();
            (sum_sq / ch.len() as f64).sqrt() as f32
        })
        .collect();

    let mut onset = Vec::with_capacity(rms_env.len());
    onset.push(0.0f32);
    for i in 1..rms_env.len() {
        onset.push((rms_env[i] - rms_env[i - 1]).max(0.0));
    }

    // Subtract local 300ms mean to sharpen transient peaks
    let mut sharp = vec![0.0f32; onset.len()];
    let half_w = 7usize;
    for i in 0..onset.len() {
        let lo = i.saturating_sub(half_w);
        let hi = (i + half_w + 1).min(onset.len());
        let mean: f32 = onset[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        sharp[i] = (onset[i] - mean * 1.05).max(0.0);
    }

    let min_lag = ((60_000.0 / 165.0) / hop_ms as f64).round() as usize;
    let max_lag = ((60_000.0 / 65.0) / hop_ms as f64).round() as usize;
    let n = sharp.len();
    if n <= max_lag + 2 {
        return BgmBeatGrid::default();
    }

    let mut best_lag = min_lag;
    let mut best_corr = -1.0f64;
    for lag in min_lag..=max_lag {
        let count = n - lag;
        let mut c = 0.0f64;
        for i in 0..count {
            c += (sharp[i] as f64) * (sharp[i + lag] as f64);
        }
        c /= count.max(1) as f64;
        if lag * 2 < n {
            let count2 = n - lag * 2;
            let mut c2 = 0.0f64;
            for i in 0..count2 {
                c2 += (sharp[i] as f64) * (sharp[i + lag * 2] as f64);
            }
            c += 0.45 * (c2 / count2.max(1) as f64);
        }
        // Subtle gaussian tempo prior centered near 112 BPM to avoid octave aliasing
        let cand_bpm = 60_000.0 / (lag as f64 * hop_ms as f64);
        let prior = (-((cand_bpm - 112.0) / 55.0).powi(2) * 0.12).exp();
        let weighted = c * prior;
        if weighted > best_corr {
            best_corr = weighted;
            best_lag = lag;
        }
    }

    if best_corr <= 1e-8 {
        return BgmBeatGrid::default();
    }

    let mut best_phase = 0usize;
    let mut best_phase_e = -1.0f64;
    for ph in 0..best_lag {
        let mut e = 0.0f64;
        let mut idx = ph;
        while idx < n {
            e += sharp[idx] as f64;
            idx += best_lag;
        }
        if e > best_phase_e {
            best_phase_e = e;
            best_phase = ph;
        }
    }

    let period_ms = (best_lag as f64) * (hop_ms as f64);
    let bpm = (60_000.0 / period_ms) as f32;
    let mut beats_ms = Vec::new();
    let mut downbeats_ms = Vec::new();
    let mut k = 0usize;
    loop {
        let t_ms = ((best_phase as f64 * hop_ms as f64) + (k as f64 * period_ms)).round() as u64;
        if t_ms > total_dur_ms {
            break;
        }
        beats_ms.push(t_ms);
        if k % 4 == 0 {
            downbeats_ms.push(t_ms);
        }
        k += 1;
    }

    BgmBeatGrid {
        bpm,
        beats_ms,
        downbeats_ms,
    }
}

/// Decode `bgm_path` into 16kHz mono PCM via FFmpeg and detect BPM + downbeat timestamps.
pub fn detect_bgm_downbeats(bgm_path: &Path) -> Result<BgmBeatGrid> {
    if !bgm_path.is_file() {
        bail!("BGM audio file not found: {}", bgm_path.display());
    }
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(bgm_path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"])
        .output()
        .with_context(|| format!("Failed to decode BGM with ffmpeg: {}", bgm_path.display()))?;
    if !out.status.success() {
        bail!(
            "ffmpeg PCM decode failed for {}: {}",
            bgm_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let mut samples = Vec::with_capacity(out.stdout.len() / 2);
    for pair in out.stdout.chunks_exact(2) {
        samples.push(i16::from_le_bytes([pair[0], pair[1]]));
    }
    Ok(detect_pcm_beats(&samples, 16_000))
}

/// Snap an audio impact/drop timestamp to the nearest musical downbeat within `max_shift_ms`.
pub fn snap_time_to_downbeat(t_ms: u64, grid: &BgmBeatGrid, max_shift_ms: u64) -> Option<u64> {
    if grid.downbeats_ms.is_empty() {
        return None;
    }
    let mut best: Option<(u64, u64)> = None;
    for &db in &grid.downbeats_ms {
        let d = db.abs_diff(t_ms);
        if d <= max_shift_ms && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((db, d));
        }
    }
    best.map(|(db, _)| db)
}

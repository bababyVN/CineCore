use crate::prosody::{analyze_voice_prosody, VoiceProsodyProfile};
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

fn probe_audio_duration_ms(path: &Path) -> Result<u64> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .with_context(|| format!("Failed to invoke ffprobe on {}", path.display()))?;
    if !out.status.success() {
        bail!(
            "ffprobe failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let sec: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    Ok((sec.max(0.0) * 1000.0).round() as u64)
}

/// Extract a clean ambient room-tone loop WAV from the longest quiet pause in the voiceover.
/// Returns `Ok(true)` if a natural pause (`>= 350 ms`) was found and written to `out_wav`,
/// or `Ok(false)` if no suitable pause exists.
pub fn extract_room_tone_wav(
    voice_path: &Path,
    profile: Option<&VoiceProsodyProfile>,
    out_wav: &Path,
) -> Result<bool> {
    if !voice_path.is_file() {
        bail!("Voice file not found: {}", voice_path.display());
    }
    let owned_profile;
    let prof = match profile {
        Some(p) => p,
        None => {
            owned_profile = analyze_voice_prosody(voice_path)?;
            &owned_profile
        }
    };

    // Prefer pauses >= 350 ms that represent real room floor (>-75 dB) over digital zero if available.
    let best_pause = prof
        .pauses
        .iter()
        .filter(|p| p.duration_ms >= 350)
        .max_by(|a, b| {
            let a_real = a.avg_db > -75.0 && a.avg_db < -28.0;
            let b_real = b.avg_db > -75.0 && b.avg_db < -28.0;
            a_real
                .cmp(&b_real)
                .then_with(|| a.duration_ms.cmp(&b.duration_ms))
        });

    let Some(pw) = best_pause else {
        return Ok(false);
    };

    let trim_margin = 80u64.min(pw.duration_ms / 4);
    let clip_start_ms = pw.start_ms.saturating_add(trim_margin);
    let clip_dur_ms = pw
        .duration_ms
        .saturating_sub(trim_margin * 2)
        .clamp(250, 4_000);
    let start_s = clip_start_ms as f64 / 1000.0;
    let dur_s = clip_dur_ms as f64 / 1000.0;
    let fade_out_start = (dur_s - 0.04).max(0.02);

    if let Some(parent) = out_wav.parent() {
        fs::create_dir_all(parent)?;
    }

    let filter = format!(
        "highpass=f=60,lowpass=f=8000,afade=t=in:st=0:d=0.04,afade=t=out:st={fade_out_start:.3}:d=0.04"
    );
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
        .arg(format!("{start_s:.3}"))
        .args(["-t"])
        .arg(format!("{dur_s:.3}"))
        .arg("-i")
        .arg(voice_path)
        .args([
            "-vn",
            "-af",
            &filter,
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(out_wav)
        .output()
        .context("Failed to spawn ffmpeg for room-tone extraction")?;
    if !out.status.success() {
        bail!(
            "ffmpeg room-tone extract failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out_wav.is_file())
}

/// Apply 3-band dynamic EQ sidechain carving on `bgm_path` triggered by `voice_path`
/// (`300 Hz - 3 kHz` vocal clarity band carved cleanly without pumping lows/highs),
/// then normalize output to `target_lufs` (typically `-16.0` for BGM bed or `-14.0` program).
pub fn carve_bgm_dynamic_eq(
    bgm_path: &Path,
    voice_path: &Path,
    out_wav: &Path,
    target_lufs: f32,
) -> Result<()> {
    if !bgm_path.is_file() {
        bail!("BGM file not found: {}", bgm_path.display());
    }
    if !voice_path.is_file() {
        bail!("Voice file not found: {}", voice_path.display());
    }
    if let Some(parent) = out_wav.parent() {
        fs::create_dir_all(parent)?;
    }

    let bgm_dur_ms = probe_audio_duration_ms(bgm_path)?.max(500);
    let bgm_dur_s = bgm_dur_ms as f64 / 1000.0;
    let lufs = target_lufs.clamp(-28.0, -9.0);

    let filter = format!(
        "[0:a]aformat=sample_rates=48000:channel_layouts=stereo,asplit=3[b_low][b_mid][b_high];\
         [b_low]lowpass=f=300[low];\
         [b_mid]highpass=f=300,lowpass=f=3000[mid];\
         [b_high]highpass=f=3000[high];\
         [1:a]aformat=sample_rates=48000:channel_layouts=stereo,highpass=f=200,apad[sc];\
         [mid][sc]sidechaincompress=threshold=0.025:ratio=5:attack=15:release=180:makeup=1[mid_carved];\
         [low][mid_carved][high]amix=inputs=3:weights=1 1 1:normalize=0,\
         loudnorm=I={lufs:.1}:TP=-1.8:LRA=11[out]"
    );

    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(bgm_path)
        .arg("-i")
        .arg(voice_path)
        .args(["-filter_complex", &filter, "-map", "[out]", "-t"])
        .arg(format!("{bgm_dur_s:.3}"))
        .args(["-ac", "2", "-ar", "48000", "-c:a", "pcm_s16le"])
        .arg(out_wav)
        .output()
        .context("Failed to spawn ffmpeg for dynamic EQ BGM carving")?;
    if !out.status.success() {
        bail!(
            "ffmpeg carve_bgm_dynamic_eq failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Master a rendered program (e.g. a review proxy), not the individual editable tracks.
pub fn master_program(input: &Path, output: &Path) -> Result<()> {
    if !input.is_file()
        || input == output
        || !output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
    {
        bail!("Expected separate source and WAV destination");
    }
    if let Some(dir) = output.parent() {
        fs::create_dir_all(dir)?;
    }
    let out = Command::new("ffmpeg").args(["-v","error","-y","-i"]).arg(input)
        .args(["-vn","-af","loudnorm=I=-16:TP=-2.0:LRA=11,aresample=48000,alimiter=limit=0.80:level=false:latency=true",
               "-c:a","pcm_s24le"]).arg(output).output()?;
    if !out.status.success() {
        bail!("Program master: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

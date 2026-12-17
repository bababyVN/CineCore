use anyhow::{bail, Context, Result};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn python_gpu_exe() -> PathBuf {
    env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python())
}

fn worker_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_DEEP_ANALYZE").or_else(|_| env::var("CINECORE_ANALYZER")) {
        return PathBuf::from(p);
    }
    cinecore_ir::workers_dir().join("deep_analyze.py")
}

/// Channel count alone is insufficient: e.g. hexagonal/6.0 variants and
/// unknown layouts cannot safely be assumed to carry a front center.
fn has_center(media: &Path) -> bool {
    let Ok(out) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=channels,channel_layout",
            "-of",
            "json",
        ])
        .arg(media)
        .output()
    else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return false;
    };
    let stream = &value["streams"][0];
    let layout = stream["channel_layout"].as_str().unwrap_or("");
    stream["channels"].as_u64().unwrap_or(0) >= 6
        && (matches!(
            layout.split('(').next().unwrap_or(""),
            "5.1" | "6.1" | "7.1" | "7.1.2" | "7.1.4" | "9.1.6"
        ) || layout
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part == "FC"))
}

fn center_stem(media: &Path, start: u64, duration: u64, dest: &Path) -> bool {
    if !has_center(media) {
        return false;
    }
    let mut ff = Command::new("ffmpeg");
    ff.args([
        "-v",
        "error",
        "-y",
        "-ss",
        &format!("{:.3}", start as f64 / 1000.),
        "-i",
    ])
    .arg(media);
    if duration > 0 {
        ff.args(["-t", &format!("{:.3}", duration as f64 / 1000.)]);
    }
    ff.args([
        "-map",
        "0:a:0",
        "-vn",
        "-af",
        "pan=mono|c0=FC,loudnorm=I=-16:TP=-1.8:LRA=11",
        "-ar",
        "48000",
        "-ac",
        "1",
        "-c:a",
        "pcm_s16le",
    ])
    .arg(dest);
    ff.output().is_ok_and(|o| o.status.success())
        && fs::metadata(dest).is_ok_and(|m| m.len() > 1024)
}

/// Optional tail is rendered into a separate file; the dry voice stays available.
pub fn reverb_tail(input: &Path, output: &Path) -> Result<()> {
    let result = Command::new("ffmpeg").args(["-v","error","-y","-i"]).arg(input)
        .args(["-af","aecho=0.9:0.95:65|133|260|490|800|1200:0.16|0.11|0.08|0.05|0.03|0.015,loudnorm=I=-16:TP=-1.8:LRA=11",
               "-ar","48000","-c:a","pcm_s16le"]).arg(output).output()?;
    if !result.status.success() {
        bail!("Quote tail: {}", String::from_utf8_lossy(&result.stderr));
    }
    Ok(())
}

/// Isolate spoken dialogue stem from a Quote clip (`BeatTier::Quote`) using `deep_analyze.py --mode separate-stem`
/// (Demucs if installed, otherwise deterministic FFmpeg vocal-isolation DSP chain) so original clip BGM
/// does not clash with `A2_BackgroundMusic`.
pub fn separate_quote_vocal_stem(
    media_path: &Path,
    start_ms: u64,
    duration_ms: u64,
    out_wav: &Path,
) -> Result<PathBuf> {
    if !media_path.is_file() {
        bail!("Quote media file not found: {}", media_path.display());
    }
    if let Some(parent) = out_wav.parent() {
        fs::create_dir_all(parent)?;
    }

    if center_stem(media_path, start_ms, duration_ms, out_wav) {
        eprintln!("Quote stem: front center (FC), no ML");
        return Ok(out_wav.to_path_buf());
    }
    let py = python_gpu_exe();
    let script = worker_script_path();
    let demucs = script.is_file()
        && Command::new(&py)
            .args([
                "-c",
                "import importlib.util,sys; sys.exit(importlib.util.find_spec('demucs') is None)",
            ])
            .output()
            .is_ok_and(|o| o.status.success());
    if demucs {
        let mut cmd = Command::new(&py);
        cmd.arg(&script)
            .args(["--mode", "separate-stem", "--input"])
            .arg(media_path)
            .args(["--output"])
            .arg(out_wav)
            .args([
                "--start-ms",
                &start_ms.to_string(),
                "--duration-ms",
                &duration_ms.to_string(),
            ]);
        if let Ok(status) = cmd.status() {
            if status.success()
                && out_wav.is_file()
                && fs::metadata(out_wav).map(|m| m.len()).unwrap_or(0) > 1024
            {
                return Ok(out_wav.to_path_buf());
            }
        }
    }

    // Fallback directly to deterministic FFmpeg vocal-isolation DSP chain
    let mut ff = Command::new("ffmpeg");
    ff.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if start_ms > 0 {
        ff.args(["-ss", &format!("{:.3}", start_ms as f64 / 1000.0)]);
    }
    if duration_ms > 0 {
        ff.args(["-t", &format!("{:.3}", duration_ms as f64 / 1000.0)]);
    }
    ff.arg("-i")
        .arg(media_path)
        .args([
            "-vn",
            "-af",
            "highpass=f=110,lowpass=f=6800,afftdn=nf=-25,acompressor=threshold=-20dB:ratio=3:attack=5:release=80,loudnorm=I=-16:TP=-1.5:LRA=11",
            "-ac",
            "2",
            "-ar",
            "48000",
        ])
        .arg(out_wav);

    let out = ff.output().with_context(|| {
        format!(
            "Failed to spawn ffmpeg stem fallback for {}",
            media_path.display()
        )
    })?;
    if !out.status.success() {
        bail!(
            "ffmpeg vocal stem isolation failed for {}: {}",
            media_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let sz = fs::metadata(out_wav).map(|m| m.len()).unwrap_or(0);
    if sz < 1024 {
        bail!(
            "Separated vocal stem too small ({sz} bytes): {}",
            out_wav.display()
        );
    }
    Ok(out_wav.to_path_buf())
}

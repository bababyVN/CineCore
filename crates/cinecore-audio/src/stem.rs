use anyhow::{bail, Context, Result};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn python_gpu_exe() -> PathBuf {
    env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"))
}

fn worker_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_DEEP_ANALYZE") {
        return PathBuf::from(p);
    }
    let direct = PathBuf::from(r"C:\Users\Admin\.gemini\antigravity\scratch\cinecore\workers\deep_analyze.py");
    if direct.is_file() {
        return direct;
    }
    PathBuf::from("workers").join("deep_analyze.py")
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

    let py = python_gpu_exe();
    let script = worker_script_path();
    if py.is_file() && script.is_file() {
        let mut cmd = Command::new(&py);
        if let Ok(hf) = env::var("HF_HOME") {
            cmd.env("HF_HOME", hf);
        } else if Path::new(r"F:\AME_models\hf").is_dir() {
            cmd.env("HF_HOME", r"F:\AME_models\hf");
        }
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

    let out = ff
        .output()
        .with_context(|| format!("Failed to spawn ffmpeg stem fallback for {}", media_path.display()))?;
    if !out.status.success() {
        bail!(
            "ffmpeg vocal stem isolation failed for {}: {}",
            media_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let sz = fs::metadata(out_wav).map(|m| m.len()).unwrap_or(0);
    if sz < 1024 {
        bail!("Separated vocal stem too small ({sz} bytes): {}", out_wav.display());
    }
    Ok(out_wav.to_path_buf())
}

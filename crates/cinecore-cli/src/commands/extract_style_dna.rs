use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    /// Reference video path (.mp4/.mkv/.mov) to extract pacing, shot sizes & color look from
    #[arg(long)]
    video: PathBuf,
    /// Output style_dna.json path
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("style_dna.py");
    if !script.is_file() {
        bail!("Missing style_dna worker: {}", script.display());
    }
    let out = std::process::Command::new(&py)
        .env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--video"])
        .arg(&args.video)
        .args(["--out"])
        .arg(&args.out)
        .output()
        .with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!(
            "style_dna.py failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    println!(
        "Extracted Style DNA -> {} ({})",
        args.out.display(),
        String::from_utf8_lossy(&out.stdout).trim()
    );
    Ok(())
}

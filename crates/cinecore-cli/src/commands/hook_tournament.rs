use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_dir: Option<PathBuf>,
    /// Backend: local | ollama | gemini | openai
    #[arg(long, default_value = "local")]
    backend: String,
    #[arg(long, default_value = "")]
    model: String,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("hook_tournament.py");
    if !script.is_file() {
        bail!("Missing hook_tournament worker: {}", script.display());
    }
    let out_dir = args
        .out_dir
        .unwrap_or_else(|| args.blueprint.parent().unwrap_or(Path::new(".")).join("hook_tournament"));
    let mut cmd = std::process::Command::new(&py);
    cmd.env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--mode", "hook-tournament", "--blueprint"])
        .arg(&args.blueprint)
        .args(["--vault"])
        .arg(&args.vault)
        .args(["--out-dir"])
        .arg(&out_dir)
        .args(["--backend", args.backend.trim()]);
    if !args.model.trim().is_empty() {
        cmd.args(["--model", args.model.trim()]);
    }
    let out = cmd
        .output()
        .with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!("hook-tournament failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

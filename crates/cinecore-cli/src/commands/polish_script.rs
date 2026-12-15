use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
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
    let out_p = args.out.unwrap_or_else(|| args.blueprint.clone());
    let mut cmd = std::process::Command::new(&py);
    cmd.env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--mode", "polish-script", "--blueprint"])
        .arg(&args.blueprint)
        .args(["--out"])
        .arg(&out_p)
        .args(["--backend", args.backend.trim()]);
    if !args.model.trim().is_empty() {
        cmd.args(["--model", args.model.trim()]);
    }
    let out = cmd
        .output()
        .with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!("polish-script failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

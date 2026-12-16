use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    /// Input photo (.jpg/.jpeg/.png/.webp)
    #[arg(long)]
    input: PathBuf,
    /// Output transparent RGBA PNG path
    #[arg(long)]
    out: PathBuf,
    /// Optional subject prompt for GroundingDINO + SAM2.1
    #[arg(long, default_value = "person. face. airplane. ship. car. building. object.")]
    target: String,
    /// Optional sticker border width in pixels (0 = no border)
    #[arg(long, default_value_t = 6)]
    border_px: u32,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("sam2_cutout.py");
    if !script.is_file() {
        bail!("Missing sam2_cutout worker: {}", script.display());
    }
    let mut cmd = std::process::Command::new(&py);
    cmd.env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--input"])
        .arg(&args.input)
        .args(["--out"])
        .arg(&args.out)
        .args(["--target", args.target.trim(), "--border-px", &args.border_px.to_string()]);
    if let Ok(hf) = std::env::var("HF_HOME") {
        cmd.env("HF_HOME", hf);
    }
    let out = cmd
        .output()
        .with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!("sam2_cutout.py failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

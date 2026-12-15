use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    url: String,
    #[arg(long)]
    html: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("web_extract.py");
    if !script.is_file() {
        bail!("Missing web_extract worker: {}", script.display());
    }
    let mut cmd = std::process::Command::new(&py);
    cmd.env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--url", &args.url, "--out"])
        .arg(&args.out);
    if let Some(hp) = args.html {
        cmd.args(["--html"]).arg(hp);
    }
    let out = cmd.output().with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!("web_extract.py failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    println!(
        "Extracted article markdown + captioned images -> {} (.md alongside)",
        args.out.display()
    );
    Ok(())
}

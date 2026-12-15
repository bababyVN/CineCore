use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    /// CineCore draft directory containing draft_content.json.
    #[arg(long)]
    draft: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 720)]
    height: u32,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    /// Quick V1 and program mix only. Default previews composite draft layers.
    #[arg(long)]
    proxy: bool,
}

pub(super) fn run(a: Options) -> Result<()> {
    let mut proc = Command::new(python_gpu_exe());
    if a.proxy {
        proc.env("CINECORE_PROXY_ONLY", "1");
    }
    let status = proc
        .env("PYTHONUTF8", "1")
        .arg(worker_script_path().with_file_name("draft_preview.py"))
        .arg("--draft")
        .arg(a.draft)
        .arg("--out")
        .arg(a.out)
        .arg("--height")
        .arg(a.height.to_string())
        .arg("--fps")
        .arg(a.fps.to_string())
        .arg("--cli")
        .arg(std::env::current_exe()?)
        .status()?;
    if !status.success() {
        bail!("Draft preview failed");
    }
    Ok(())
}

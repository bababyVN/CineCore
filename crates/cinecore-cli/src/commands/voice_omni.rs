use super::*;
use anyhow::ensure;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    pub check: bool,
    #[arg(long)]
    pub model_dir: PathBuf,
    #[arg(long)]
    pub ref_audio: PathBuf,
    #[arg(long)]
    pub ref_text: String,
    #[arg(long)]
    pub text: Option<String>,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(long, default_value="cuda", value_parser=["cpu","cuda"])]
    pub device: String,
}

pub(super) fn run(a: Options) -> Result<()> {
    let mut cmd = Command::new(
        std::env::var_os("CINECORE_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(python_gpu_exe),
    );
    cmd.env("PYTHONUTF8", "1")
        .arg(cinecore_ir::workers_dir().join("voice_omni.py"))
        .arg("--model-dir")
        .arg(a.model_dir)
        .arg("--ref-audio")
        .arg(a.ref_audio)
        .arg("--ref-text")
        .arg(a.ref_text)
        .arg("--device")
        .arg(a.device);
    if a.check {
        cmd.arg("--check");
    }
    if let Some(text) = a.text {
        cmd.arg("--text").arg(text);
    }
    if let Some(out) = a.out {
        cmd.arg("--out").arg(out);
    }
    ensure!(cmd.status()?.success(), "OmniVoice worker failed");
    Ok(())
}

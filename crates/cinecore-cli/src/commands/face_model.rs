use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    /// Opt in to the official non-commercial research weights.
    #[arg(long)]
    research: bool,
    #[arg(long)]
    home: Option<PathBuf>,
    /// Verify and install a pre-downloaded official buffalo_l.zip.
    #[arg(long, requires = "research")]
    archive: Option<PathBuf>,
}

pub(super) fn run(a: Options) -> Result<()> {
    let mut cmd = Command::new(python_gpu_exe());
    cmd.env("PYTHONUTF8", "1")
        .arg(worker_script_path().with_file_name("model_setup.py"));
    if a.research {
        cmd.arg("--research");
    }
    if let Some(p) = a.home {
        cmd.arg("--home").arg(p);
    }
    if let Some(p) = a.archive {
        cmd.arg("--archive").arg(p);
    }
    if !cmd.status()?.success() {
        bail!("Face model not ready. Check the directory and packages, or run face-model --research for evaluation.");
    }
    Ok(())
}

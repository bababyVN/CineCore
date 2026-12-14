use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    video: PathBuf,
    #[arg(long, default_value = "review")]
    out_dir: PathBuf,
    #[arg(long, default_value = "overview", value_parser = ["overview", "zoom"])]
    mode: String,
    #[arg(long, default_value_t = 0)]
    start_ms: u64,
    #[arg(long)]
    end_ms: Option<u64>,
    #[arg(long, default_value_t = 10)]
    fps: u8,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long)]
    refine_ms: Option<u64>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let script = worker_script_path().with_file_name("video_read.py");
    let mut proc = Command::new(python_gpu_exe());
    proc.env("PYTHONUTF8", "1")
        .arg(script)
        .arg("--video")
        .arg(args.video)
        .arg("--out-dir")
        .arg(args.out_dir)
        .args([
            "--mode",
            &args.mode,
            "--start-ms",
            &args.start_ms.to_string(),
            "--fps",
            &args.fps.to_string(),
        ]);
    if let Some(end) = args.end_ms {
        proc.arg("--end-ms").arg(end.to_string());
    }
    if let Some(srt) = args.srt {
        proc.arg("--srt").arg(srt);
    }
    if let Some(center) = args.refine_ms {
        proc.arg("--refine-ms").arg(center.to_string());
    }
    if !proc.status()?.success() {
        bail!("Local media review failed");
    }
    Ok(())
}

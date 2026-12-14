use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    video: PathBuf,
    #[arg(long, default_value_t = 0)]
    start_ms: u64,
    #[arg(long, default_value_t = 3500)]
    duration_ms: u64,
    #[arg(long, default_value = "person")]
    target: String,
    #[arg(long, default_value = "callout")]
    mode: String,
    #[arg(long, default_value = "")]
    label: String,
    #[arg(long, default_value = "")]
    text_behind: String,
    #[arg(long)]
    out_json: PathBuf,
    #[arg(long)]
    out_video: Option<PathBuf>,
    #[arg(long, default_value_t = 15)]
    fps: u32,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        video,
        start_ms,
        duration_ms,
        target,
        mode,
        label,
        text_behind,
        out_json,
        out_video,
        fps,
    } = args;
    let py = python_gpu_exe();
    let worker = worker_script_path()
        .parent()
        .map(|p| p.join("sam2_track.py"))
        .unwrap_or_else(|| PathBuf::from("workers/sam2_track.py"));
    let mut cmd = Command::new(&py);
    cmd.arg(&worker)
        .arg("--mode")
        .arg("track")
        .arg("--video")
        .arg(&video)
        .arg("--start-ms")
        .arg(start_ms.to_string())
        .arg("--duration-ms")
        .arg(duration_ms.to_string())
        .arg("--target")
        .arg(&target)
        .arg("--mode-fx")
        .arg(&mode)
        .arg("--label")
        .arg(&label)
        .arg("--text-behind")
        .arg(&text_behind)
        .arg("--out-json")
        .arg(&out_json)
        .arg("--fps")
        .arg(fps.to_string());
    if let Some(ov) = &out_video {
        cmd.arg("--out-video").arg(ov);
    }
    let st = cmd.status()?;
    if !st.success() {
        bail!("sam2_track.py --mode track failed with status {st}");
    }
    println!("TrackObject Complete -> {}", out_json.display());
    Ok(())
}

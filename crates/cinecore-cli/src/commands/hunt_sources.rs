use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    topic: String,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long)]
    local_dir: Option<PathBuf>,
    /// Maximum fallback stills per topic. Keep this low so a failed video hunt
    /// is visible instead of silently becoming a slideshow.
    #[arg(long, default_value_t = 1)]
    photos: usize,
    /// Moving-source budget per topic. Video is the primary source class.
    #[arg(long, default_value_t = 8)]
    videos: usize,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
    #[arg(long)]
    no_video: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        topic,
        manifest,
        media_dir,
        local_dir,
        photos,
        videos,
        cookies,
        cookies_browser,
        no_video,
    } = args;
    let mut args = vec![
        "--mode".into(),
        "hunt-topic".into(),
        "--topic".into(),
        topic,
        "--manifest".into(),
        manifest.to_string_lossy().to_string(),
        "--media-dir".into(),
        media_dir.to_string_lossy().to_string(),
        "--photos".into(),
        photos.to_string(),
        "--videos".into(),
        videos.to_string(),
    ];
    if let Some(ld) = local_dir {
        args.push("--local-dir".into());
        args.push(ld.to_string_lossy().to_string());
    }
    if let Some(ck) = cookies {
        args.push("--cookies".into());
        args.push(ck.to_string_lossy().to_string());
    }
    if let Some(br) = cookies_browser {
        args.push("--cookies-from-browser".into());
        args.push(br);
    }
    if no_video {
        args.push("--no-video".into());
    }
    let out = run_source_hunter(&args)?;
    println!("{}", out.trim());
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    /// Search keywords OR direct YouTube URL
    #[arg(long)]
    query: String,
    #[arg(long, default_value_t = 2)]
    top: usize,
    #[arg(long, default_value_t = 4)]
    max_sheets: usize,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        query,
        top,
        max_sheets,
        out_dir,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let results = scout_youtube_storyboard(&query, top, &out_dir, max_sheets)?;
    println!(
        "CineCore 4.0 Storyboard Scout ({} video(s)):",
        results.len()
    );
    for (i, r) in results.iter().enumerate() {
        println!(
            "[{}] {} | {} ({:.0}s) | grid={} ({} frames, ~{:.1}s/cell) | url={}",
            i + 1,
            r.video_id,
            r.title,
            r.duration_s,
            r.grid_image_path,
            r.frame_count,
            r.frame_interval_s,
            r.webpage_url
        );
        for tl in r.transcript.iter().take(6) {
            println!("    [{:.1}s] {}", tl.start_s, tl.text);
        }
    }
    Ok(())
}

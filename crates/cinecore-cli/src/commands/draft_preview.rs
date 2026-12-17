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
    #[arg(long)]
    max_seconds: Option<f64>,
}

pub(super) fn run(a: Options) -> Result<()> {
    render_draft(&a.draft, &a.out, a.height, a.fps, a.proxy, a.max_seconds, None, false)

}

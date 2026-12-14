use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long, default_value_t = 15)]
    fps: u32,
    #[arg(long, default_value_t = 480)]
    height: u32,
    #[arg(long)]
    no_hud: bool,
    #[arg(long)]
    max_seconds: Option<f64>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        out,
        gfx_plan,
        fps,
        height,
        no_hud,
        max_seconds,
    } = args;
    run_preview_render(
        &solved,
        &vault,
        &out,
        gfx_plan.as_deref(),
        fps,
        height,
        no_hud,
        max_seconds,
    )?;
    Ok(())
}

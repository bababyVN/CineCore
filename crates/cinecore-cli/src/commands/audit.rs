use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value = "top15_docu")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long)]
    sound_plan: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long, default_value_t = 8.5)]
    threshold: f64,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        plugin,
        plugins_dir,
        out_dir,
        sound_plan,
        gfx_plan,
        threshold,
    } = args;
    let (rep, reel_jpg) = run_audit_verb(
        &solved,
        &vault,
        &plugin,
        &plugins_dir,
        &out_dir,
        sound_plan.as_deref(),
        gfx_plan.as_deref(),
        threshold,
    )?;
    println!(
        "Audit Complete: Score={:.2}/10 (Grade {}) | weak_beats={}/{} | reel={}",
        rep.overall_score,
        rep.grade,
        rep.beats_below_threshold,
        rep.total_beats,
        reel_jpg.display()
    );
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    cartridge: Option<PathBuf>,
    #[arg(long)]
    plugin: Option<String>,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    sound_plan: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long, default_value_t = 8.5)]
    threshold: f64,
    #[arg(long)]
    auto_refine: bool,
    #[arg(long)]
    out_json: PathBuf,
    #[arg(long)]
    out_md: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        sound_plan,
        gfx_plan,
        threshold,
        auto_refine,
        out_json,
        out_md,
    } = args;
    let mut tl = SolvedTimeline::load(&solved)?;
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
    let sp = match sound_plan {
        Some(p) => Some(SoundDesignPlan::load(&p)?),
        None => None,
    };
    let mut gp = match gfx_plan.as_ref() {
        Some(p) => Some(MotionGfxPlan::load(p)?),
        None => None,
    };
    let rep: TimelineCritiqueReport = critique_and_refine(
        &mut tl,
        &vs,
        &spec,
        sp.as_ref(),
        gp.as_mut(),
        threshold,
        auto_refine,
    );
    if auto_refine {
        tl.save(&solved)?;
        if let (Some(p), Some(g)) = (gfx_plan.as_ref(), gp.as_ref()) {
            g.save(p)?;
        }
    }
    rep.save(&out_json)?;
    if let Some(mdp) = out_md {
        if let Some(par) = mdp.parent() {
            if !par.as_os_str().is_empty() {
                std::fs::create_dir_all(par)?;
            }
        }
        std::fs::write(&mdp, rep.to_markdown())?;
    }
    println!(
                "Critique [{}]: Score={:.2}/10 (Grade {}, before={:.2}) | E={:.2} C={:.2} P={:.2} Pol={:.2} | WeakBeats={}/{} | AutoRefined={} -> {}",
                rep.project_name,
                rep.overall_score,
                rep.grade,
                rep.score_before_refine,
                rep.avg_entity_score,
                rep.avg_cleanliness_score,
                rep.avg_pacing_score,
                rep.avg_polish_score,
                rep.beats_below_threshold,
                rep.total_beats,
                rep.auto_refinements_applied,
                out_json.display()
            );
    Ok(())
}

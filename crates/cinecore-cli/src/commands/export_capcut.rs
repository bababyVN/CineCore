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
    draft_name: Option<String>,
    #[arg(long)]
    register_in_capcut: bool,
    #[arg(long)]
    strict: bool,
    #[arg(long)]
    sound_plan: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long)]
    separate_quote_stems: bool,
    #[arg(long)]
    master_audio: bool,
    #[arg(long)]
    studio_visuals: bool,
    #[arg(long, default_value = "")]
    aspect: String,
    #[arg(long, default_value = "auto")]
    theme: String,
    #[arg(long)]
    pro_overlays: bool,
    #[arg(long)]
    kinetic_captions: bool,
    #[arg(long, default_value = "")]
    master_look: String,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        draft_name,
        register_in_capcut,
        strict,
        sound_plan,
        gfx_plan,
        separate_quote_stems,
        master_audio,
        studio_visuals,
        aspect,
        theme,
        pro_overlays,
        kinetic_captions,
        master_look,
    } = args;
    cinecore_studio::guard_legacy(&solved)?;

    let tl = SolvedTimeline::load(&solved)?;
    anyhow::ensure!(tl.studio.is_none(),"Use studio-export for this timeline");
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
    let sp = match sound_plan {
        Some(p) => Some(SoundDesignPlan::load(&p)?),
        None => None,
    };
    let gp = match gfx_plan.as_ref() {
        Some(p) => Some(MotionGfxPlan::load(&p)?),
        None => None,
    };
    let ov_dir = solved.parent().unwrap_or(Path::new(".")).join("overlays");
    let opts = CapCutExportOptions {
        separate_quote_stems,
        master_audio,
        studio_visuals,
        max_studio_renders: 12,
        aspect_ratio: aspect,
        theme,
        pro_overlays,
        kinetic_captions,
        master_look,
        ..Default::default()
    };
    let res = export_capcut_v9_studio(
        &tl,
        &vs,
        &spec,
        &ov_dir,
        None,
        draft_name.as_deref(),
        register_in_capcut,
        strict,
        sp.as_ref(),
        gp.as_ref(),
        &opts,
    )?;
    let refs: Vec<_> = gfx_plan.as_deref().into_iter().collect();
    remember_export(&solved, &vault, &res.draft_dir, &refs)?;
    println!(
                "Exported CapCut [{}]: {}\nTimeline ID: {} | Duration: {:.2}s | V1 segments: {} | Transitions: {} | SfxCues: {} | MusicDrops: {} | GfxOverlays: {} | KineticCallouts: {} | PunchIns: {}",
                spec.name, res.draft_dir.display(), res.timeline_id,
                res.total_duration_ms as f64 / 1000.0, res.v1_segments, res.transitions,
                res.sfx_cues, res.music_drops, res.gfx_overlays, res.kinetic_callouts, res.punch_ins
            );
    Ok(())
}

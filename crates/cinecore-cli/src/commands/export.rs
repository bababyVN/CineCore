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
    voice: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long)]
    draft_name: Option<String>,
    #[arg(long)]
    drafts_root: Option<PathBuf>,
    #[arg(long)]
    register_in_capcut: bool,
    #[arg(long, default_value_t = 8)]
    max_render: usize,
    #[arg(long)]
    separate_quote_stems: bool,
    #[arg(long)]
    master_audio: bool,
    #[arg(long)]
    studio_visuals: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        plugin,
        plugins_dir,
        out_dir,
        voice,
        gfx_plan,
        draft_name,
        drafts_root,
        register_in_capcut,
        max_render,
        separate_quote_stems,
        master_audio,
        studio_visuals,
    } = args;
    std::fs::create_dir_all(&out_dir)?;
    let tl = SolvedTimeline::load(&solved)?;
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(None, Some(plugin), &plugins_dir)?;
    let vpath = voice.filter(|p| p.is_file()).or_else(|| {
        if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
            Some(PathBuf::from(&tl.voice_path))
        } else {
            None
        }
    });
    let pros = vpath.as_ref().and_then(|vp| analyze_voice_prosody(vp).ok());
    let bgm_grid = if !tl.bgm_path.is_empty() && Path::new(&tl.bgm_path).is_file() {
        detect_bgm_downbeats(Path::new(&tl.bgm_path)).ok()
    } else {
        None
    };
    let overlays_dir = out_dir.join("overlays");
    let _ = ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;
    let sp = build_sound_design_plan_with_grid(&tl, &vs, &spec, pros.as_ref(), bgm_grid.as_ref());
    let mut gp = build_motion_gfx_plan(&tl, &vs, &spec, pros.as_ref(), None);
    if let Some(gp_in) = gfx_plan.filter(|p| p.is_file()) {
        if let Ok(custom_gp) = MotionGfxPlan::load(&gp_in) {
            gp.html_overlays.extend(custom_gp.html_overlays);
            gp.recompute_stats(tl.nodes.last().map(|n| n.node.end_ms).unwrap_or(1000));
        }
    }
    let _ = render_gfx_plan_assets(&mut gp, &out_dir.join("gfx_assets"), max_render)?;
    let dname = draft_name.or_else(|| Some(format!("{}_v5", tl.project_name)));
    let exp_opts = CapCutExportOptions {
        separate_quote_stems,
        master_audio,
        studio_visuals,
        max_studio_renders: if max_render == 0 { 12 } else { max_render },
    };
    let exp = export_capcut_v9_studio(
        &tl,
        &vs,
        &spec,
        &overlays_dir,
        drafts_root.as_deref(),
        dname.as_deref(),
        register_in_capcut,
        true,
        Some(&sp),
        Some(&gp),
        &exp_opts,
    )?;
    println!(
        "Export Complete -> {} | Duration={:.2}s | V1={} | GFX={} | SfxCues={} | FoleyCues={}",
        exp.draft_dir.display(),
        exp.total_duration_ms as f64 / 1000.0,
        exp.v1_segments,
        exp.gfx_overlays,
        exp.sfx_cues,
        sp.foley_cues.len(),
    );
    Ok(())
}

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
    /// JSON array of named HTML scenes. Renders onto V5 at the specified times.
    #[arg(long, conflicts_with = "auto_gfx")]
    gfx_batch: Option<PathBuf>,
    /// Render titles at the opening and named section breaks.
    #[arg(long)]
    auto_gfx: bool,
    /// Add editable narration and J-cut dialogue captions to T3.
    #[arg(long)]
    captions: bool,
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
    /// Enable 4-stem dynamic BGM arranging (bass/drums/melody/other volume envelope per beat)
    #[arg(long)]
    arrange_bgm_stems: bool,
    /// Also export DaVinci Resolve / Premiere FCP7 XML (timeline.xml) + OpenTimelineIO (timeline.otio)
    #[arg(long)]
    export_xml: bool,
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
        gfx_batch,
        auto_gfx,
        captions,
        draft_name,
        drafts_root,
        register_in_capcut,
        max_render,
        separate_quote_stems,
        master_audio,
        studio_visuals,
        aspect,
        theme,
        pro_overlays,
        kinetic_captions,
        master_look,
        arrange_bgm_stems,
        export_xml,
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
    if let Some(path) = gfx_plan {
        let custom = MotionGfxPlan::load(&path)?;
        for cue in &custom.html_overlays {
            if !Path::new(&cue.rendered_path).is_file() {
                bail!(
                    "Missing pre-rendered V5 media at beat {}. Use --gfx-batch for template input.",
                    cue.beat_id
                );
            }
        }
        gp = custom;
    }
    use cinecore_gfx::batch::{attach_captions, automatic_scenes, load_scenes, render_scenes};
    let mut scenes = if let Some(path) = gfx_batch {
        load_scenes(&path)?
    } else if auto_gfx {
        automatic_scenes(&tl, &gp, max_render)
    } else {
        Vec::new()
    };
    let assets = out_dir.join("gfx_assets");
    render_scenes(&mut scenes, &tl, &mut gp, &assets, max_render)?;
    if captions {
        attach_captions(&tl, &mut gp, &scenes);
    }
    gp.recompute_stats(tl.nodes.last().map_or(0, |s| s.node.end_ms));
    render_gfx_plan_assets(&mut gp, &assets, max_render.saturating_sub(scenes.len()))?;
    gp.save(&out_dir.join("rendered_gfx_plan.json"))?;
    let dname = draft_name.or_else(|| Some(format!("{}_v5", tl.project_name)));
    let exp_opts = CapCutExportOptions {
        separate_quote_stems,
        master_audio,
        studio_visuals,
        max_studio_renders: max_render,
        aspect_ratio: aspect,
        theme,
        pro_overlays,
        kinetic_captions,
        master_look,
        arrange_bgm_stems,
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
    if export_xml {
        let xml_p = out_dir.join("timeline.xml");
        let otio_p = out_dir.join("timeline.otio");
        cinecore_export::export_fcp7_xml(&tl, &vs, Some(&gp), &xml_p)?;
        cinecore_export::export_otio_json(&tl, &vs, Some(&gp), &otio_p)?;
        println!("Exported Resolve/Premiere XML -> {} | OTIO -> {}", xml_p.display(), otio_p.display());
    }
    Ok(())
}

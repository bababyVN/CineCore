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
    /// The recording is already mixed. Disable music, ambience and effects.
    #[arg(long)]
    premixed: bool,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    /// JSON array of named HTML scenes. Renders onto V5 at the specified times.
    #[arg(long, conflicts_with = "auto_gfx")]
    gfx_batch: Option<PathBuf>,
    /// Render titles at the opening and named section breaks.
    #[arg(long)]
    auto_gfx: bool,
    /// Add editable narration and J-cut dialogue captions to T3.
    #[arg(long, conflicts_with="kinetic_captions")]
    captions: bool,
    #[arg(long)]
    draft_name: Option<String>,
    #[arg(long)]
    drafts_root: Option<PathBuf>,
    #[arg(long)]
    register_in_capcut: bool,
    /// Cap V5 renders and studio still animations separately. Zero disables both.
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
        premixed,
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
    cinecore_studio::guard_legacy(&solved)?;

    let mut tl = SolvedTimeline::load(&solved)?;
    anyhow::ensure!(tl.studio.is_none(),"Use studio-export for this timeline");
    std::fs::create_dir_all(&out_dir)?;
    tl.premixed |= premixed;
    if tl.premixed {
        tl.bgm_path.clear();
        tl.bgm_by_mood.clear();
        tl.music_structure = None;
    }
    if let Some(path) = voice {
        if !path.is_file() {
            bail!("Missing --voice recording: {}", path.display());
        }
        tl.voice_path = path.to_string_lossy().into_owned();
    }
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(None, Some(plugin), &plugins_dir)?;
    let vpath = (!tl.voice_path.trim().is_empty()).then(|| PathBuf::from(&tl.voice_path));
    let pros = vpath.as_ref().and_then(|vp| analyze_voice_prosody(vp).ok());
    let bgm_grid = if !tl.bgm_path.is_empty() && Path::new(&tl.bgm_path).is_file() {
        detect_bgm_downbeats(Path::new(&tl.bgm_path)).ok()
    } else {
        None
    };
    let overlays_dir = out_dir.join("overlays");
    if !tl.premixed {ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;}
    let sp = build_sound_design_plan_with_grid(&tl, &vs, &spec, pros.as_ref(), bgm_grid.as_ref());
    let mut gp = build_motion_gfx_plan(&tl, &vs, &spec, pros.as_ref(), None);
    if let Some(ref path) = gfx_plan {
        let custom = MotionGfxPlan::load(&path)?;
        for cue in &custom.html_overlays {
            if !Path::new(&cue.rendered_path).is_file() {
                bail!(
                    "Missing pre-rendered V5 media at beat {}. Use --gfx-batch for template input.",
                    cue.beat_id
                );
            }
        }
        if custom.punch_ins.is_empty()
            && custom.kinetic_callouts.is_empty()
            && custom.split_screens.is_empty()
            && custom.newspaper_cards.is_empty()
        {
            // HTML-only plans from the original CLI extend the native plan.
            gp.html_overlays.extend(custom.html_overlays);
        } else {
            gp = custom;
        }
    }
    use cinecore_gfx::batch::{attach_captions, automatic_scenes, load_scenes, render_scenes};
    let mut scenes = if let Some(path) = gfx_batch {
        load_scenes(&path)?
    } else if auto_gfx {
        let decisions=cinecore_ir::edit_decisions(&tl,&vs,&spec);
        let safe:std::collections::HashSet<_>=decisions.iter()
            .filter(|d| !d.protect_picture && d.dissolve_ms==0).map(|d|d.beat_id).collect();
        automatic_scenes(&tl, &gp, max_render).into_iter()
            .filter(|scene|safe.contains(&scene.beat_id)).collect()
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
    let rendered = out_dir.join("rendered_gfx_plan.json");
    let mut refs = vec![rendered.as_path()];
    if let Some(p) = gfx_plan.as_deref() { refs.push(p); }
    remember_export(&solved, &vault, &exp.draft_dir, &refs)?;
    sp.save(&out_dir.join("sound_plan.json"))?;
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
        cinecore_export::xml_export::export_interchange_from_draft(&tl, &exp.draft_dir, &xml_p, &otio_p)?;
        println!("Exported Resolve/Premiere XML -> {} | OTIO -> {}", xml_p.display(), otio_p.display());
    }
    Ok(())
}

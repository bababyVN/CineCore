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
    voice: Option<PathBuf>,
    #[arg(long)]
    hunt_index: Option<PathBuf>,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long)]
    draft_name: Option<String>,
    #[arg(long)]
    drafts_root: Option<PathBuf>,
    #[arg(long)]
    register_in_capcut: bool,
    #[arg(long, default_value_t = 6)]
    max_render: usize,
    #[arg(long, default_value_t = 8.5)]
    threshold: f64,
    #[arg(long)]
    no_refine: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        voice,
        hunt_index,
        out_dir,
        draft_name,
        drafts_root,
        register_in_capcut,
        max_render,
        threshold,
        no_refine,
    } = args;
    cinecore_studio::guard_legacy(&solved)?;

    std::fs::create_dir_all(&out_dir)?;
    let mut tl = SolvedTimeline::load(&solved)?;
    anyhow::ensure!(tl.studio.is_none(),"Use studio-export for this timeline");
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;

    // 1. Optional Voice Prosody Analysis
    let voice_path = voice.filter(|p| p.is_file()).or_else(|| {
        if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
            Some(PathBuf::from(&tl.voice_path))
        } else {
            None
        }
    });
    let prosody_prof = if let Some(vp) = voice_path.as_ref() {
        let pr = analyze_voice_prosody(vp)?;
        pr.save(&out_dir.join("prosody_profile.json"))?;
        println!(
            "[1/5 Prosody] pauses={} | emphasis_peaks={} -> {}",
            pr.pauses.len(),
            pr.emphasis_peaks.len(),
            out_dir.join("prosody_profile.json").display()
        );
        Some(pr)
    } else {
        println!("[1/5 Prosody] skipped (no local voice WAV found)");
        None
    };

    // 2. SFX Pack + Sound Design Plan
    let overlays_dir = out_dir.join("overlays");
    let _ = ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;
    let sound_plan = build_sound_design_plan(&tl, &vs, &spec, prosody_prof.as_ref());
    sound_plan.save(&out_dir.join("sound_design_plan.json"))?;
    println!(
        "[2/5 SoundDesign] music_drops={} | A3_sfx={} | A4_impacts={} | sfx/min={:.2}",
        sound_plan.stats.music_drops,
        sound_plan.stats.a3_micro_sfx,
        sound_plan.stats.a4_impact_risers,
        sound_plan.stats.sfx_per_minute
    );

    // 3. Motion Graphics Plan + Render MP4 Assets
    let hunt = match hunt_index {
        Some(p) if p.is_file() => Some(UniversalHuntIndex::load(&p)?),
        _ => None,
    };
    let mut gfx_plan = build_motion_gfx_plan(&tl, &vs, &spec, prosody_prof.as_ref(), hunt.as_ref());
    let (rs, rc) = render_gfx_plan_assets(&mut gfx_plan, &out_dir.join("gfx_assets"), max_render)?;
    gfx_plan.save(&out_dir.join("motion_gfx_plan.json"))?;
    println!(
                "[3/5 MotionGFX] rendered splits={}/{} | rendered news_cards={}/{} | callouts={} | punch_ins={}",
                rs,
                gfx_plan.split_screens.len(),
                rc,
                gfx_plan.newspaper_cards.len(),
                gfx_plan.kinetic_callouts.len(),
                gfx_plan.punch_ins.len()
            );

    // 4. Critic-Refiner Self-Audit Loop
    let auto_refine = !no_refine;
    let rep = critique_and_refine(
        &mut tl,
        &vs,
        &spec,
        Some(&sound_plan),
        Some(&mut gfx_plan),
        threshold,
        auto_refine,
    );
    let refined_solved_path = out_dir.join("solved_polished_v3.json");
    tl.save(&refined_solved_path)?;
    gfx_plan.save(&out_dir.join("motion_gfx_plan.json"))?;
    rep.save(&out_dir.join("critique_report.json"))?;
    std::fs::write(out_dir.join("critique_report.md"), rep.to_markdown())?;
    println!(
                "[4/5 Critic-Refiner] Score={:.2}/10 (Grade {}, before={:.2}) | refined={} | weak_beats={}/{}",
                rep.overall_score,
                rep.grade,
                rep.score_before_refine,
                rep.auto_refinements_applied,
                rep.beats_below_threshold,
                rep.total_beats
            );

    // 5. Full 13-Track CapCut Desktop Export
    let dname = draft_name.or_else(|| Some(format!("{}_v3", tl.project_name)));
    let exp = export_capcut_v9_full(
        &tl,
        &vs,
        &spec,
        &overlays_dir,
        drafts_root.as_deref(),
        dname.as_deref(),
        register_in_capcut,
        true,
        Some(&sound_plan),
        Some(&gfx_plan),
    )?;
    println!(
                "[5/5 CapCut v3 Export] {} | TimelineID={} | Duration={:.2}s | V1={} | SfxCues={} | MusicDrops={} | GfxOverlays={} | KineticCallouts={} | PunchIns={}",
                exp.draft_dir.display(),
                exp.timeline_id,
                exp.total_duration_ms as f64 / 1000.0,
                exp.v1_segments,
                exp.sfx_cues,
                exp.music_drops,
                exp.gfx_overlays,
                exp.kinetic_callouts,
                exp.punch_ins
            );
    Ok(())
}

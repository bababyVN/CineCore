use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long)]
    topic: String,
    #[arg(long)]
    video_title: String,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long, default_value = "")]
    voice: String,
    #[arg(long, default_value = "")]
    bgm: String,
    #[arg(long)]
    local_dir: Option<PathBuf>,
    #[arg(long)]
    cartridge: PathBuf,
    #[arg(long)]
    draft_name: Option<String>,
    #[arg(long)]
    no_video_hunt: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    cinecore_studio::guard_legacy(&args.project_dir.join("blueprint.json"))?;
    let Options {
        project_dir,
        topic,
        video_title,
        srt,
        voice,
        bgm,
        local_dir,
        cartridge,
        draft_name,
        no_video_hunt,
    } = args;
    std::fs::create_dir_all(&project_dir)?;
    let spec = CartridgeSpec::load(&cartridge)?;
    let project_name = project_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("CineCore_Project")
        .to_string();
    let bp_path = project_dir.join("blueprint.json");
    let mf_path = project_dir.join("sources.json");
    let vault_dir = project_dir.join("vault");
    let media_dir = project_dir.join("hunted_media");
    let solved_path = project_dir.join("solved.json");

    let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, &project_dir)?;
    let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
    bp.save(&bp_path)?;

    if !mf_path.is_file() {
        let mut args = vec![
            "--mode".into(),
            "hunt-topic".into(),
            "--topic".into(),
            topic,
            "--manifest".into(),
            mf_path.to_string_lossy().to_string(),
            "--media-dir".into(),
            media_dir.to_string_lossy().to_string(),
            "--photos".into(),
            // Video-first by default. Photos remain a deliberate fallback when
            // the hunter cannot produce a grounded moving source.
            "1".into(),
            "--videos".into(),
            "8".into(),
        ];
        if let Some(ld) = local_dir {
            args.push("--local-dir".into());
            args.push(ld.to_string_lossy().to_string());
        }
        if no_video_hunt {
            args.push("--no-video".into());
        }
        let _ = run_source_hunter(&args)?;
    }

    let mf = SourceManifest::load(&mf_path)?;
    let vs = build_deep_vault(
        &mf,
        &vault_dir,
        "google/siglip2-so400m-patch14-384",
        0,
        false,
        false,
    )?;
    let work = project_dir.join("solver_tmp");
    let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
    let mut solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
    solved.save(&solved_path)?;

    // Closed-loop 1-pass gap refill for weak beats
    let mut gap_args = vec![
        "--mode".into(),
        "hunt-gaps".into(),
        "--solved".into(),
        solved_path.to_string_lossy().to_string(),
        "--manifest".into(),
        mf_path.to_string_lossy().to_string(),
        "--media-dir".into(),
        media_dir.to_string_lossy().to_string(),
        "--siglip-threshold".into(),
        "0.085".into(),
        "--max-beats".into(),
        "5".into(),
    ];
    if no_video_hunt {
        gap_args.push("--no-video".into());
    }
    let _ = run_source_hunter(&gap_args);
    let mf2 = SourceManifest::load(&mf_path)?;
    let vs2 = build_deep_vault(&mf2, &vault_dir, &vs.model_id, 0, false, false)?;
    solved = solve_sequence(&bp, &vs2, &spec, Some(&embs), 8)?;
    solved.save(&solved_path)?;

    let exp = export_capcut_v9(
        &solved,
        &vs2,
        &spec,
        &project_dir.join("overlays"),
        None,
        draft_name.as_deref(),
        true,
        true,
    )?;
    run_proof_renderer(
        &solved_path,
        &vault_dir.join("vault.json"),
        &project_dir.join("proof.jpg"),
    )?;
    println!(
        "RunProject Complete -> {} (ID: {})",
        exp.draft_dir.display(),
        exp.timeline_id
    );
    Ok(())
}

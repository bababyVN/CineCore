use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    vault_dir: PathBuf,
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    cartridge: PathBuf,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long, default_value_t = 0.085)]
    siglip_threshold: f64,
    #[arg(long, default_value_t = 6)]
    max_beats: usize,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
    #[arg(long)]
    no_video: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        manifest,
        vault_dir,
        blueprint,
        cartridge,
        media_dir,
        siglip_threshold,
        max_beats,
        cookies,
        cookies_browser,
        no_video,
    } = args;
    let mut args = vec![
        "--mode".into(),
        "hunt-gaps".into(),
        "--solved".into(),
        solved.to_string_lossy().to_string(),
        "--manifest".into(),
        manifest.to_string_lossy().to_string(),
        "--media-dir".into(),
        media_dir.to_string_lossy().to_string(),
        "--siglip-threshold".into(),
        format!("{siglip_threshold:.3}"),
        "--max-beats".into(),
        max_beats.to_string(),
    ];
    if let Some(ck) = cookies {
        args.push("--cookies".into());
        args.push(ck.to_string_lossy().to_string());
    }
    if let Some(br) = cookies_browser {
        args.push("--cookies-from-browser".into());
        args.push(br);
    }
    if no_video {
        args.push("--no-video".into());
    }
    let hunt_out = run_source_hunter(&args)?;
    println!("HuntGaps -> {}", hunt_out.trim());

    let mf = SourceManifest::load(&manifest)?;
    let old_vs = VaultStore::load(&vault_dir.join("vault.json"))?;
    let vs = build_deep_vault(&mf, &vault_dir, &old_vs.model_id, 0, false, false)?;
    let source=DirectorBlueprint::load(&blueprint)?;
    let active=SolvedTimeline::load(&solved)?;
    anyhow::ensure!(source.project_name==active.project_name,"The blueprint belongs to another edit");
    let mut bp=active.as_edit_blueprint();
    bp.language=source.language;
    let spec = CartridgeSpec::load(&cartridge)?;
    let work = solved.parent().unwrap_or(Path::new(".")).join("solver_tmp");
    let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
    let new_solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
    new_solved.save(&solved)?;
    cut::write_review_queue(&solved,&new_solved,&vs,&spec,None)?;
    println!(
        "Re-solved after gap refill [{}]: {} vault atoms -> {}",
        spec.name,
        vs.atoms.len(),
        solved.display()
    );
    Ok(())
}

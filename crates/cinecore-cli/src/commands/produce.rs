use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long, default_value = "")]
    topic: String,
    #[arg(long, default_value = "CineCore Production")]
    title: String,
    #[arg(long, default_value = "top15_docu")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long)]
    voice: Option<PathBuf>,
    /// Measure word boundaries locally before cutting.
    #[arg(long)]
    align_voice: bool,
    #[arg(long)]
    word_timings: Option<PathBuf>,
    /// Allow automatic music selection for a dry narrator.
    #[arg(long)]
    auto_bgm: bool,
    /// Preserve a full program recording with music already mixed in.
    #[arg(long, conflicts_with_all = ["bgm", "auto_bgm", "arrange_bgm_stems"])]
    premixed: bool,
    #[arg(long)]
    bgm: Option<PathBuf>,
    #[arg(long)]
    media_dir: Option<PathBuf>,
    #[arg(long)]
    style_dna: Option<PathBuf>,
    /// Send blueprint queries online and download candidate footage. Off for local projects.
    #[arg(long)]
    auto_hunt: bool,
    /// Auto-seed clean reference portraits into reference_faces/ before hunting/ingesting
    #[arg(long)]
    seed_faces: bool,
    /// Stage-2 visual reranker backend: auto | none | ollama | gemini | openai
    #[arg(long, default_value = "auto")]
    rerank: String,
    /// Watch-Critic / Script Polisher backend: auto | local | ollama | gemini | openai
    #[arg(long, default_value = "auto")]
    backend: String,
    #[arg(long, default_value = "16:9")]
    aspect: String,
    #[arg(long, default_value = "auto")]
    theme: String,
    #[arg(long, default_value = "cinematic_warm")]
    master_look: String,
    #[arg(long)]
    arrange_bgm_stems: bool,
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true")]
    export_xml: bool,
    #[arg(long)]
    register_in_capcut: bool,
    /// Stop before export if any selected shot still needs editorial review.
    #[arg(long, default_value_t=true,num_args=0..=1,default_missing_value="true")]
    editorial_strict: bool,
    /// Encode export/review.mp4 from the actual draft and verify it in export/sync.json.
    #[arg(long)]
    render_review: bool,
    #[arg(long, default_value_t=720)]
    review_height: u32,
}

fn resolve_auto_rerank(raw: &str) -> String {
    if !raw.trim().eq_ignore_ascii_case("auto") {
        return raw.trim().to_string();
    }
    // Auto is local. A cloud reranker must be explicitly selected.
    "none".into()
}

fn run_step(exe: &Path, label: &str, args: &[String]) -> Result<()> {
    println!("=== [produce] {label} ===");
    let status = std::process::Command::new(exe)
        .args(args)
        .status()
        .with_context(|| format!("Failed launching step `{label}`"))?;
    if !status.success() {
        bail!("Step `{label}` exited with status {status}");
    }
    Ok(())
}

pub(super) fn run(args: Options) -> Result<()> {
    cinecore_studio::guard_legacy(&args.project_dir.join("blueprint.json"))?;
    std::fs::create_dir_all(&args.project_dir)?;
    let exe = std::env::current_exe().context("Cannot locate cinecore binary")?;
    let pdir = args.project_dir.to_string_lossy().to_string();
    let original = args.project_dir.join("blueprint.json");
    let bp = args.project_dir.join("production.json");
    let mf = args.project_dir.join("sources.json");
    let vault_dir = args.project_dir.join("vault");
    let vault_json = vault_dir.join("vault.json");
    let solved = args.project_dir.join("solved.json");
    let out_dir = args.project_dir.join("export");
    let critic_dir = args.project_dir.join("watch_critic");
    let topic = if args.topic.trim().is_empty() {
        args.title.clone()
    } else {
        args.topic.clone()
    };

    for path in [&args.srt, &args.voice, &args.bgm, &args.word_timings].into_iter().flatten() {
        anyhow::ensure!(path.is_file(), "Missing input {}", path.display());
    }
    let created = !original.is_file();
    if created {
        let mut init_args = vec![
            "init".into(),
            "--project-dir".into(),
            pdir.clone(),
            "--topic".into(),
            topic,
            "--title".into(),
            args.title.clone(),
            "--plugin".into(),
            args.plugin.clone(),
            "--plugins-dir".into(),
            args.plugins_dir.to_string_lossy().to_string(),
        ];
        if let Some(s) = args.srt.as_ref().filter(|p| p.is_file()) {
            init_args.extend(["--srt".into(), s.to_string_lossy().to_string()]);
        }
        if let Some(v) = args.voice.as_ref().filter(|p| p.is_file()) {
            init_args.extend(["--voice".into(), v.to_string_lossy().to_string()]);
        }
        if let Some(b) = args.bgm.as_ref().filter(|p| p.is_file()) {
            init_args.extend(["--bgm".into(), b.to_string_lossy().to_string()]);
        }
        run_step(&exe, "1/7 init", &init_args)?;
    }

    // Never run polish or critic patches on an author's input file.
    let mut input = DirectorBlueprint::load(&original)?;
    let premixed=args.premixed || input.premixed;
    let different = |p:&Path, saved:&str| {
        let old=Path::new(saved);
        p!=old && (!old.is_file() || p.canonicalize().ok()!=old.canonicalize().ok())
    };
    let newer = |p:&Path| {
        let modified=|q:&Path|std::fs::metadata(q).and_then(|m|m.modified()).ok();
        modified(p)>modified(&original)
    };
    let changed_voice = !created && args.voice.as_deref().is_some_and(|p|different(p,&input.voice_path) || newer(p));
    let changed_script = !created && args.srt.as_deref().is_some_and(|p|different(p,&input.srt_path) || newer(p));
    if let Some(p) = &args.voice { input.voice_path=p.to_string_lossy().into_owned(); }
    if let Some(p) = &args.bgm {
        input.bgm_path=p.to_string_lossy().into_owned();
        input.music_structure=None;
        input.bgm_by_mood.clear();
    }
    if changed_script {
        let style = resolve_cartridge_or_plugin(None,Some(args.plugin.clone()), &args.plugins_dir)?;
        input=compile_blueprint_from_srt(&input.project_name,&input.video_title,args.srt.as_ref().unwrap(),
            &input.voice_path,&input.bgm_path,&style)?;
        println!("Recompiled supplied subtitles in the production copy");
    }
    if (changed_voice || changed_script) && !input.voice_path.trim().is_empty() {
        let info=cinecore_vault::probe_media(Path::new(&input.voice_path))?;
        anyhow::ensure!(info.has_audio && info.duration_ms>0, "Replacement recording has no usable audio");
        if changed_voice { for n in &mut input.nodes { n.words.clear(); } }
        if !input.nodes.iter().any(|n|n.tier==BeatTier::Quote || n.is_breather || n.pre_pause_ms+n.post_pause_ms>0) {
            let last=input.nodes.last_mut().context("Empty script")?;
            anyhow::ensure!(info.duration_ms>last.start_ms,"Recording ends before the final subtitle");
            last.end_ms=info.duration_ms;
        }
    }
    input.premixed=premixed;
    if premixed {
        anyhow::ensure!(!input.voice_path.trim().is_empty() && args.bgm.is_none(), "Premixed audio requires one finished recording and no extra music");
        input.bgm_path.clear();
        input.bgm_by_mood.clear();
        input.music_structure=None;
    }
    input.save(&bp)?;

    if let Some(dir) = args.media_dir.as_deref() {
        if !mf.is_file() {
            SourceManifest { topic: args.topic.clone(), sources: vec![] }.save(&mf)?;
        }
        let count = add_local_media(&mf, dir)?;
        println!("Registered {count} new local media sources");
    }
    if created || changed_script {
        let polish_backend = if args.backend.eq_ignore_ascii_case("auto") {
            "local"
        } else {
            args.backend.trim()
        };
        run_step(
            &exe,
            "2/7 polish-script",
            &[
                "polish-script".into(),
                "--blueprint".into(),
                bp.to_string_lossy().to_string(),
                "--out".into(),
                bp.to_string_lossy().to_string(),
                "--backend".into(),
                polish_backend.into(),
            ],
        )?;
    }

    if args.seed_faces && bp.is_file() {
        run_step(
            &exe,
            "3/7 seed-faces",
            &["seed-faces".into(), "--blueprint".into(), bp.to_string_lossy().to_string()],
        )?;
    }

    if args.auto_hunt && bp.is_file() {
        let hunt_idx = args.project_dir.join("hunt_v3_index.json");
        let h_media = args.project_dir.join("hunted_media");
        run_step(
            &exe,
            "4/7 hunt-v3",
            &[
                "hunt-v3".into(),
                "--blueprint".into(),
                bp.to_string_lossy().to_string(),
                "--out-index".into(),
                hunt_idx.to_string_lossy().to_string(),
                "--materialize".into(),
                "--manifest".into(),
                mf.to_string_lossy().to_string(),
                "--media-dir".into(),
                h_media.to_string_lossy().to_string(),
                "--max-videos".into(),
                // Retain a real comparison pool. One or two downloads let a
                // lucky first result decide the cut and reproduce random
                // stock. Six is the bounded default for each authored beat.
                "6".into(),
                "--max-photos".into(),
                "0".into(),
                "--no-cluster-beats".into(),
                "--gap-fill".into(),
            ],
        )?;
    }

    if mf.is_file() && !SourceManifest::load(&mf)?.sources.is_empty() {
        let vi = vec![
            "vault-ingest".into(),
            "--manifest".into(),
            mf.to_string_lossy().to_string(),
            "--vault-dir".into(),
            vault_dir.to_string_lossy().to_string(),
        ];
        run_step(&exe, "5/7 vault-ingest", &vi)?;
    }

    anyhow::ensure!(vault_json.is_file(), "No footage. Supply --media-dir, sources.json or a vault. With permission to search online use --auto-hunt. For reviewed queries use studio-init and studio-plan in a Studio project.");
    let eff_rerank = resolve_auto_rerank(&args.rerank);
    let mut cut_args = vec![
        "cut".into(),
        "--blueprint".into(),
        bp.to_string_lossy().to_string(),
        "--vault".into(),
        vault_json.to_string_lossy().to_string(),
        "--plugin".into(),
        args.plugin.clone(),
        "--plugins-dir".into(),
        args.plugins_dir.to_string_lossy().to_string(),
        "--auto-pace".into(),
        "--refine-cuts".into(),
        "--rerank".into(),
        eff_rerank.clone(),
        "--out".into(),
        solved.to_string_lossy().to_string(),
    ];
    let generated = args.project_dir.join("auto_aligned.words.json");
    let generated_now = created && args.voice.is_some() && args.srt.is_none() && generated.is_file();
    if let Some(words) = args.word_timings.as_ref().or_else(|| generated_now.then_some(&generated)) {
        cut_args.extend(["--word-timings".into(), words.to_string_lossy().into_owned()]);
    } else if args.align_voice || changed_voice {
        cut_args.push("--align-voice".into());
    }
    if premixed { cut_args.push("--premixed".into()); }
    if !premixed && args.bgm.is_none() && (args.auto_bgm || (created && args.voice.is_none())){
        let mut plan=DirectorBlueprint::load(&bp)?;
        if plan.bgm_path.trim().is_empty() && plan.bgm_by_mood.is_empty() && plan.music_structure.is_none(){
            music_choice::choose(&mut plan,&args.plugin,&args.project_dir)?;
            plan.save(&bp)?;
        }
    }
    if let Some(dna) = args.style_dna.as_ref().filter(|p| p.is_file()) {
        cut_args.extend(["--style-dna".into(), dna.to_string_lossy().to_string()]);
    }
    run_step(&exe, "6/7 cut", &cut_args)?;
    let editorial_path=solved.with_extension("editorial.json");
    let check_selection=|| ->Result<cinecore_critic::editorial::EditorialPlan> {
        let plan=edit_plan::save_selection(&solved,&SolvedTimeline::load(&solved)?,&VaultStore::load(&vault_json)?)?;
        anyhow::ensure!(!plan.blocked(),"Edit blocked at beats {:?}. See {}",plan.blocked_beats,editorial_path.display());
        Ok(plan)
    };
    let before=check_selection()?;
    std::fs::write(solved.with_extension("before_critic.json"),std::fs::read(&solved)?)?;
    if eff_rerank == "none" {
        println!(
            "DIRECTOR TIP: Stage-2 contact sheets generated at {}\\rerank_sheets\\rerank_batch_01.jpg — inspect via MCP `cinecore_rerank_sheets` or pass `--rerank openai|gemini|ollama`.",
            args.project_dir.display()
        );
    }

    run_step(
        &exe,
        "6b/7 watch-critic --targeted",
        &[
            "watch-critic".into(),
            "--solved".into(),
            solved.to_string_lossy().to_string(),
            "--vault".into(),
            vault_json.to_string_lossy().to_string(),
            "--blueprint".into(),
            bp.to_string_lossy().to_string(),
            "--plugin".into(),
            args.plugin.clone(),
            "--plugins-dir".into(),
            args.plugins_dir.to_string_lossy().to_string(),
            "--out-dir".into(),
            critic_dir.to_string_lossy().to_string(),
            "--backend".into(),
            if args.backend.eq_ignore_ascii_case("auto") {"local".into()} else {args.backend.clone()},
            "--targeted".into(),
            "--apply".into(),
        ],
    )?;

    let final_plan=check_selection()?;
    let added:Vec<_>=final_plan.review_beats.iter().filter(|id|!before.review_beats.contains(id)).collect();
    let cleared:Vec<_>=before.review_beats.iter().filter(|id|!final_plan.review_beats.contains(id)).collect();
    std::fs::write(solved.with_extension("critic_changes.json"),serde_json::to_vec_pretty(&serde_json::json!({
        "new_review":added,"resolved_review":cleared,"still_needs_review":final_plan.review_beats
    }))?)?;
    if args.editorial_strict && !final_plan.review_beats.is_empty(){
        bail!("Editorial review needed at beats {:?}. See {}",final_plan.review_beats,editorial_path.display());
    }
    let mut exp_args = vec![
        "export".into(),
        "--solved".into(),
        solved.to_string_lossy().to_string(),
        "--vault".into(),
        vault_json.to_string_lossy().to_string(),
        "--plugin".into(),
        args.plugin.clone(),
        "--plugins-dir".into(),
        args.plugins_dir.to_string_lossy().to_string(),
        "--out-dir".into(),
        out_dir.to_string_lossy().to_string(),
        "--aspect".into(),
        args.aspect.clone(),
        "--theme".into(),
        args.theme.clone(),
        "--pro-overlays".into(),
        "--master-look".into(),
        args.master_look.clone(),
        "--master-audio".into(),
    ];
    if args.arrange_bgm_stems {
        exp_args.push("--arrange-bgm-stems".into());
    }
    if args.export_xml {
        exp_args.push("--export-xml".into());
    }
    if args.register_in_capcut {
        exp_args.push("--register-in-capcut".into());
    }
    run_step(&exe, "7/7 export", &exp_args)?;
    if args.render_review {
        let tl=SolvedTimeline::load(&solved)?;
        let draft=matching_export(&solved,&vault_json,None).context("Export did not match project")?;
        let program=out_dir.join("review.mp4");
        render_draft(&draft,&program,args.review_height,30,false,None,None,true)?;
        let has_voice=!tl.voice_path.trim().is_empty();
        let compact=has_voice && (cinecore_export::recording_plan(&tl)?.inserted_gaps ||
            tl.nodes.iter().any(|s|s.node.tier==BeatTier::Quote));
        sync_check::run(sync_check::Options{
            solved:solved.clone(),vault:vault_json.clone(),program,draft:Some(draft),
            reference:(has_voice && !compact).then(|| PathBuf::from(&tl.voice_path)),
            compare_slices:compact,pictures:true,tolerance:40.0,out:Some(out_dir.join("sync.json")),
        })?;
    }
    println!("Exported {} | Editorial {} | {} beat(s) need review -> {}",
        out_dir.display(),final_plan.status,final_plan.review_beats.len(),editorial_path.display());
    Ok(())
}

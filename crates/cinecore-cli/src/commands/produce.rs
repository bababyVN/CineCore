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
    #[arg(long)]
    bgm: Option<PathBuf>,
    #[arg(long)]
    media_dir: Option<PathBuf>,
    #[arg(long)]
    style_dna: Option<PathBuf>,
    /// Auto-hunt missing sources from zero-key web providers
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
}

fn resolve_auto_rerank(raw: &str) -> String {
    if !raw.trim().eq_ignore_ascii_case("auto") {
        return raw.trim().to_string();
    }
    if std::env::var("OPENAI_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
        "openai".into()
    } else if std::env::var("GEMINI_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
        "gemini".into()
    } else {
        "none".into()
    }
}

fn auto_pick_bgm_from_vault(plugin: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let vault_dir = std::env::var("CINECORE_MUSIC_VAULT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("music_vault"));
    let idx_p = vault_dir.join("music_vault.json");
    let raw = std::fs::read_to_string(idx_p).ok()?;
    let val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let target_mood = match plugin.trim() {
        "tstudio_tribute" => "epic_tribute",
        "investigative_news" => "investigative_dark",
        "phephim_recap" => "tension_rising",
        _ => "documentary_warm",
    };
    let tracks = val.get("tracks")?.as_array()?;
    let pick = tracks
        .iter()
        .find(|t| t.get("mood").and_then(|m| m.as_str()).is_some_and(|m| m.eq_ignore_ascii_case(target_mood)))
        .or_else(|| tracks.first())?;
    let p = PathBuf::from(pick.get("path")?.as_str()?);
    if !p.is_file() {
        return None;
    }
    let tid = pick.get("track_id").and_then(|v| v.as_str()).unwrap_or("");
    let map_p = (!tid.is_empty()).then(|| vault_dir.join("maps").join(tid).join("audiomap.json")).filter(|m| m.is_file());
    Some((p, map_p))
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
    std::fs::create_dir_all(&args.project_dir)?;
    let exe = std::env::current_exe().context("Cannot locate cinecore binary")?;
    let pdir = args.project_dir.to_string_lossy().to_string();
    let bp = args.project_dir.join("blueprint.json");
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

    if !bp.is_file() {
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
        if let Some(m) = args.media_dir.as_ref().filter(|p| p.exists()) {
            init_args.extend(["--media-dir".into(), m.to_string_lossy().to_string()]);
        }
        if let Some(b) = args.bgm.as_ref().filter(|p| p.is_file()) {
            init_args.extend(["--bgm".into(), b.to_string_lossy().to_string()]);
        } else if let Some((auto_bgm, _)) = auto_pick_bgm_from_vault(&args.plugin) {
            println!("Auto-Selected BGM from music_vault -> {}", auto_bgm.display());
            init_args.extend(["--bgm".into(), auto_bgm.to_string_lossy().to_string()]);
        }
        run_step(&exe, "1/7 init", &init_args)?;
    }

    if bp.is_file() {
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
                "2".into(),
                "--max-photos".into(),
                "2".into(),
            ],
        )?;
    }

    if mf.is_file() {
        let mut vi = vec![
            "vault-ingest".into(),
            "--manifest".into(),
            mf.to_string_lossy().to_string(),
            "--vault-dir".into(),
            vault_dir.to_string_lossy().to_string(),
        ];
        if args.srt.is_some() {
            vi.push("--no-whisper".into());
        }
        run_step(&exe, "5/7 vault-ingest", &vi)?;
    }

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
    if args.bgm.is_none() {
        if let Some((_, Some(amap))) = auto_pick_bgm_from_vault(&args.plugin) {
            cut_args.extend(["--music-map".into(), amap.to_string_lossy().to_string()]);
        }
    }
    if let Some(dna) = args.style_dna.as_ref().filter(|p| p.is_file()) {
        cut_args.extend(["--style-dna".into(), dna.to_string_lossy().to_string()]);
    }
    run_step(&exe, "6/7 cut", &cut_args)?;
    if eff_rerank == "none" {
        println!(
            "DIRECTOR TIP: Stage-2 contact sheets generated at {}\\rerank_sheets\\rerank_batch_01.jpg — inspect via MCP `cinecore_rerank_sheets` or pass `--rerank openai|gemini|ollama`.",
            args.project_dir.display()
        );
    }

    let _ = run_step(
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
            args.backend.clone(),
            "--targeted".into(),
            "--apply".into(),
        ],
    );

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
    println!("PRODUCE COMPLETE -> {} (solved={}, export={})", args.project_dir.display(), solved.display(), out_dir.display());
    Ok(())
}

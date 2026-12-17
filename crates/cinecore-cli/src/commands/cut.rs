use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    blueprint: PathBuf,
    /// Align unprotected narration cuts to recorded words (local Whisper small).
    #[arg(long)]
    align_voice: bool,
    /// Use A1 as the only audio and disable BGM-driven pacing.
    #[arg(long, conflicts_with = "music_map")]
    premixed: bool,
    /// Use an existing array of absolute {word,start_ms,end_ms} events instead of transcribing.
    #[arg(long)]
    word_timings: Option<PathBuf>,
    /// Local audiomap.json. Enables music-aware pacing without altering the VO clock.
    #[arg(long)]
    music_map: Option<PathBuf>,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value = "top15_docu")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    lock: Option<PathBuf>,
    #[arg(long)]
    materialize_dir: Option<PathBuf>,
    #[arg(long, default_value_t = 8)]
    beam_width: usize,
    #[arg(long, default_value_t = 0.5)]
    pad_sec: f64,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
    /// Disable automatic BGM music indexing + beat re-pacing when --music-map is omitted
    #[arg(long)]
    no_repace: bool,
    /// Pace unlocked shots by mood and measured speech gaps, using matching music markers when available.
    #[arg(long)]
    auto_pace: bool,
    /// Post-solve ±160ms frame-exact trim refinement via workers/video_read.py --refine-ms
    #[arg(long)]
    refine_cuts: bool,
    /// Stage-2 Top-5 visual reranker backend: none (sheets only) | ollama | gemini | openai
    #[arg(long)]
    rerank: Option<String>,
    /// Optional VLM model override for --rerank
    #[arg(long)]
    rerank_model: Option<String>,
    /// Optional style_dna.json path to apply extracted pacing & BGM curve onto CartridgeSpec
    #[arg(long)]
    style_dna: Option<PathBuf>,
}

/// Retain every unresolved beat. A high average or the first page of a
/// contact sheet must never conceal a missing take near the end.
pub(super) fn write_review_queue(
    path: &Path, solved: &SolvedTimeline, vs: &VaultStore, spec: &CartridgeSpec,
    alignment: Option<&Path>,
) -> Result<()> {
    use serde_json::{json, Value};
    let plan=edit_plan::save_selection(path,solved,vs)?;
    let report = cinecore_critic::evaluate_timeline(solved, vs, spec, None, None, 8.5);
    let media: HashMap<_,_> = vs.atoms.iter().map(|a| (a.atom_id.as_str(),a)).collect();
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    let mut inspections = 0;
    let mut gfx_pending = Vec::new();
    let mut a = Value::Null;
    if let Some(p) = alignment {
        a = serde_json::from_slice(&std::fs::read(p)?)?;
    }
    for (sn,beat_plan) in solved.nodes.iter().zip(&plan.beats) {
        let n = &sn.node;
        let picked = sn.chosen_atom_id.as_deref().and_then(|id|media.get(id).copied());
        let mut flags: Vec<&str> = report.issue_beats.iter().filter_map(|(issue,ids)| {
            let key=issue.as_str();
            (ids.contains(&n.id) && matches!(key,"missing_chosen_atom"|"take_constraint_conflict"|
                "broken_lock"|"insufficient_source"|"unverified_selection"|"low_siglip"|
                "lip_flap_on_broll"|"heavy_slowdown"|"needs_refill"|"burned_in_subtitles"|
                "streamer_pip_box"|"flagged_unclean"|"source_range_adjusted")).then_some(key)
        }).collect();
        if let Some(take)=picked {
            if take.audio_tags.iter().any(|s|s=="speech_without_detected_face") {
                flags.push("check_speech_frames");
            }
            if !Path::new(&take.uri).is_file() {flags.push("materialize_source");}
        } else {
            missing.push(n.id);
            if !flags.contains(&"missing_chosen_atom") {flags.push("missing_chosen_atom");}
        }
        if report.issue_beats.get("unverified_graphic").is_some_and(|ids|ids.contains(&n.id)) {
            gfx_pending.push(n.id);
        }
        for issue in beat_plan.blockers.iter().chain(&beat_plan.review) {
            if !flags.contains(&issue.as_str()){flags.push(issue);}
        }
        if flags.is_empty(){continue;}
        if picked.is_some() {inspections+=1;}
        rows.push(json!({
            "beat":n.id,"start_ms":n.start_ms,"end_ms":n.end_ms,
            "narration":n.narration,"visual":n.effective_cue(),
            "source":sn.chosen_atom_id,"issues":flags,"reason":sn.refill_reason,
            "evidence":beat_plan.evidence,"role":beat_plan.role,"action_at_ms":beat_plan.action_at_ms,
            "required_scope":n.required_scope,"required_scene":n.required_scene_id,
            "required_source":n.required_source_id,"required_characters":n.required_characters,
            "alternatives":sn.top_candidates.iter().filter(|c|Some(&c.atom_id)!=sn.chosen_atom_id.as_ref())
                .take(3).collect::<Vec<_>>()
        }));
    }
    let count=a["review"].as_array().map_or(0,Vec::len);
    let out=path.with_extension("review_queue.json");
    std::fs::write(&out,serde_json::to_vec_pretty(&json!({
        "stage":"selection","total":solved.nodes.len(),"missing_beats":missing,
        "editorial_status":plan.status,"blocking_issues":plan.blocking_issues,"blocked_beats":plan.blocked_beats,
        "selected_to_review":inspections,"review":rows,"graphics_pending":gfx_pending,
        "voice_alignment":a,
        "scope":"Source and recording checks before export. Verify the meaning of shots and dialogue in the rendered program."
    }))?)?;
    println!("Review: {} missing, {inspections} selected takes flagged, {count} transcript issues, {} graphics pending -> {}",
        missing.len(),gfx_pending.len(),out.display());
    Ok(())
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        blueprint,
        align_voice,
        premixed,
        word_timings,
        music_map,
        vault,
        plugin,
        plugins_dir,
        out,
        lock,
        materialize_dir,
        beam_width,
        pad_sec,
        cookies,
        cookies_browser,
        no_repace,
        auto_pace,
        refine_cuts,
        rerank,
        rerank_model,
        style_dna,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let mut bp = DirectorBlueprint::load(&blueprint)?;
    let premixed=premixed || bp.premixed;
    bp.premixed=premixed;
    let work = out.with_extension("solver_tmp");
    let align = align_voice || word_timings.is_some();
    if align {
        if bp.timeline_mode == cinecore_ir::TimelineMode::DialogueMontage {
            bail!("Voice alignment needs a narration timeline");
        }
        std::fs::create_dir_all(&work)?;
        let path = work.join("word_aligned.json");
        let mut cmd = Command::new(python_gpu_exe());
        cmd.env("PYTHONUTF8", "1")
            .env("HF_HUB_OFFLINE", "1")
            .arg(worker_script_path().with_file_name("align_voice.py"))
            .arg("--blueprint").arg(&blueprint)
            .arg("--out").arg(&path)
            .arg("--report").arg(work.join("alignment_report.json"));
        if let Some(words) = word_timings {
            cmd.arg("--words").arg(words);
        }
        if !cmd.status()?.success() {
            bail!("Narration alignment failed. Check the recording, local Whisper cache or --word-timings.");
        }
        bp = DirectorBlueprint::load(&path)?;
    }
    if premixed {
        anyhow::ensure!(music_map.is_none(),"Cannot layer a separate music map on a premixed track");
        if bp.voice_path.trim().is_empty() || bp.nodes.iter().any(|n| n.tier == cinecore_ir::BeatTier::Quote) {
            bail!("--premixed needs continuous voice audio without separate dialogue beats");
        }
        bp.bgm_path.clear();
        bp.bgm_by_mood.clear();
        bp.music_structure = None;
    }
    let same_track=|a:&Path,b:&Path|a==b || a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(x,y)|x==y);
    if let Some(map) = music_map {
        let m = cinecore_ir::MusicStructureMap::load(&map)?;
        if bp.bgm_path.is_empty() {
            bp.bgm_path = m.path.clone();
        }
        anyhow::ensure!(m.path.is_empty() || same_track(Path::new(&m.path),Path::new(&bp.bgm_path)),
            "Music map belongs to a different track");
        bp.music_structure = Some(m);
    } else if !no_repace && bp.music_structure.is_none() && !bp.bgm_path.trim().is_empty() {
        let bgm_p = Path::new(bp.bgm_path.trim());
        if bgm_p.is_file() {
            let auto_map_p = out.parent().unwrap_or(Path::new(".")).join("audiomap.json");
            let current_map=||{
                let m=cinecore_ir::MusicStructureMap::load(&auto_map_p).ok()?;
                let modified=|p:&Path|p.metadata().ok()?.modified().ok();
                (same_track(Path::new(&m.path),bgm_p) && modified(&auto_map_p)? >= modified(bgm_p)?).then_some(m)
            };
            if current_map().is_none() {
                let py = python_gpu_exe();
                let mi_script = worker_script_path().with_file_name("music_index.py");
                if mi_script.is_file() {
                    let _ = std::process::Command::new(&py)
                        .arg(&mi_script)
                        .arg(bgm_p)
                        .args(["--out"])
                        .arg(&auto_map_p)
                        .status();
                }
            }
            if let Some(m)=current_map(){
                    println!("Auto-Indexed MusicStructureMap -> {} (BPM={:.1})", auto_map_p.display(), m.bpm);
                    bp.music_structure = Some(m);
            }
        }
    }
    let mut vs = VaultStore::load(&vault)?;
    let mut spec = resolve_cartridge_or_plugin(None, Some(plugin), &plugins_dir)?;
    if let Some(dna_path) = style_dna.as_ref().filter(|p| p.is_file()) {
        if let Ok(dna) = cinecore_ir::StyleDna::load(dna_path) {
            dna.apply_to_cartridge(&mut spec);
            println!(
                "Applied Style DNA ({:.1} cuts/min, look={}) -> min={}ms max={}ms",
                dna.cuts_per_min, dna.recommended_master_look, spec.min_clip_ms, spec.max_clip_ms
            );
        }
    }
    let mut clean_before_lock=Vec::new();
    if let Some(lock_path) = lock {
        clean_before_lock=vs.atoms.iter().map(|a|a.clean).collect();
        let raw = std::fs::read_to_string(&lock_path).with_context(||format!("Cannot open edit lock {}",lock_path.display()))?;
        let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        let (pinned, rejected) = pre_apply_lock_before_solve(&mut bp, &mut vs, &lock_val)?;
        println!("Cut Lock Pre-Applied: pinned={pinned}, rejected_atoms={rejected}");
    }
    if !no_repace {
        cinecore_ir::pacing::arrange_with_options(&mut bp, auto_pace)?;
    }
    let has_embs = !bp.nodes.is_empty() && vs.atoms.iter().any(|a| !a.embedding.is_empty());
    let embs_opt = if has_embs {
        // A missing model used to silently turn a semantic cut into a mood-only cut.
        let vectors = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
        let dim = vs.atoms.iter().find(|a| !a.embedding.is_empty()).unwrap().embedding.len();
        if vectors.len() != bp.nodes.len() || vectors.iter().any(|v| v.len() != dim || v.iter().all(|&x| x == 0.0))
            || vs.atoms.iter().any(|a| a.clean && !a.embedding.is_empty() && a.embedding.len() != dim) {
            bail!("Mismatched or empty cue embeddings. Reindex visuals and text with the same model.");
        }
        Some(vectors)
    } else {
        None
    };
    let mut solved = solve_sequence(&bp, &vs, &spec, embs_opt.as_deref(), beam_width)?;
    if let Some(rr_backend) = rerank {
        let rr_script = worker_script_path().with_file_name("rerank_candidates.py");
        if rr_script.is_file() {
            let out_base = out.parent().unwrap_or(Path::new("."));
            let tmp_solved = out_base.join("solved_pre_rerank.json");
            let rr_dir = out_base.join("rerank_sheets");
            let rr_lock = out_base.join("rerank_lock.json");
            solved.save(&tmp_solved)?;
            let mut cmd = std::process::Command::new(python_gpu_exe());
            cmd.env("PYTHONUTF8", "1")
                .arg(&rr_script)
                .args(["--solved"])
                .arg(&tmp_solved)
                .args(["--vault"])
                .arg(&vault)
                .args(["--out-dir"])
                .arg(&rr_dir)
                .args(["--out-lock"])
                .arg(&rr_lock)
                .args(["--backend", rr_backend.trim()]);
            if let Some(mdl) = rerank_model.as_deref().filter(|s| !s.trim().is_empty()) {
                cmd.args(["--model", mdl.trim()]);
            }
            if cmd.status().is_ok_and(|s| s.success()) && rr_lock.is_file() {
                if !rr_backend.eq_ignore_ascii_case("none") {
                    if let Ok(raw_lk) = std::fs::read_to_string(&rr_lock) {
                        if let Ok(lk_val) = serde_json::from_str::<serde_json::Value>(raw_lk.trim_start_matches('\u{feff}')) {
                            let (swaps,disputed)=apply_rank_suggestions(&mut solved,&vs,&lk_val);
                            println!("Visual Rerank [{rr_backend}] selected={swaps}, disputed={disputed}");
                        }
                    }
                }
            }
        }
    }
    if refine_cuts {
        let vr_script = worker_script_path().with_file_name("video_read.py");
        let n_ref = cinecore_solver::refine_solved_cuts_with_video_read(&mut solved, &vs, &python_gpu_exe(), &vr_script);
        if n_ref > 0 {
            println!("Frame-Exact Cut Refinement: tuned {n_ref} Hero/Hook cut(s) within ±160ms");
        }
    }

    if let Some(mdir) = materialize_dir {
        std::fs::create_dir_all(&mdir)?;
        let mut seen_aids = std::collections::HashSet::new();
        struct MatJob {
            aid: String,
            url: String,
            raw_start_s: f64,
            source_len_ms: u64,
            s_s: f64,
            e_s: f64,
            dest: PathBuf,
        }
        let mut jobs: Vec<MatJob> = Vec::new();
        let mut already_local = 0usize;

        for sn in &solved.nodes {
            let Some(aid) = &sn.chosen_atom_id else {
                continue;
            };
            if !seen_aids.insert(aid.clone()) {
                continue;
            }
            let Some(atom) = vs.atoms.iter_mut().find(|a| &a.atom_id == aid) else {
                continue;
            };
            if !atom.uri.is_empty() && Path::new(&atom.uri).is_file() {
                already_local += 1;
                continue;
            }
            let Some(url) = atom.virtual_url.clone() else {
                continue;
            };
            let raw_start_s = atom.start_ms as f64 / 1000.0;
            let source_len_ms=atom.duration_ms();
            anyhow::ensure!(source_len_ms>0,"Missing source boundary for {aid}");
            let raw_end_s=atom.end_ms as f64/1000.0;
            let s_s = (raw_start_s - pad_sec.max(0.0)).max(0.0);
            let e_s = raw_end_s + pad_sec.max(0.0);
            let dest = mdir.join(format!("{}.mp4", atom.atom_id));

            // Reuse already downloaded valid HD clip on disk if present
            if dest.is_file() && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) > 20_000 {
                if let Ok((w, h, d)) = verify_downloaded_media(&dest, "video", 360) {
                    if w >= 720 {
                        let trim_in_ms = ((raw_start_s - s_s).max(0.0) * 1000.0).round() as u64;
                        let actual_end_ms = (d * 1000.0).round() as u64;
                        anyhow::ensure!(actual_end_ms>trim_in_ms,"Cached source {aid} ends before the requested in-point");
                        atom.uri = std::fs::canonicalize(&dest)
                            .unwrap_or_else(|_| dest.clone())
                            .to_string_lossy()
                            .replace("\\\\?\\", "");
                        atom.width = w;
                        atom.height = h;
                        atom.source_origin_ms=atom.source_origin_ms.saturating_add(atom.start_ms.saturating_sub(trim_in_ms));
                        atom.start_ms = trim_in_ms;
                        atom.end_ms = actual_end_ms.min(trim_in_ms.saturating_add(source_len_ms));
                        already_local += 1;
                        continue;
                    }
                }
            }

            jobs.push(MatJob {
                aid: aid.clone(),
                url,
                raw_start_s,
                source_len_ms,
                s_s,
                e_s,
                dest,
            });
        }

        if !jobs.is_empty() {
            let sources_dir = mdir.join("_sources");
            std::fs::create_dir_all(&sources_dir)?;
            let mut url_map: HashMap<String, PathBuf> = HashMap::new();
            let mut unique_sources: Vec<(String, PathBuf)> = Vec::new();
            for job in &jobs {
                if !url_map.contains_key(&job.url) {
                    let src_p = sources_dir.join(format!("{}.mp4", stable_id("yt", &job.url)));
                    url_map.insert(job.url.clone(), src_p.clone());
                    unique_sources.push((job.url.clone(), src_p));
                }
            }

            println!(
                        "Materializing {} virtual clip(s) from {} unique YouTube source(s) (already_local={})...",
                        jobs.len(),
                        unique_sources.len(),
                        already_local
                    );

            // Phase A: Download each unique YouTube video ONCE natively (--js-runtimes node -N 4)
            let src_idx = std::sync::atomic::AtomicUsize::new(0);
            let src_ok = std::sync::atomic::AtomicUsize::new(0);
            let dl_workers = 4usize.min(unique_sources.len().max(1));
            std::thread::scope(|s| {
                for _ in 0..dl_workers {
                    s.spawn(|| loop {
                        let i = src_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((url, out_p)) = unique_sources.get(i) else {
                            break;
                        };
                        if download_youtube_source_native(url, out_p, 150).is_ok() {
                            let done_n =
                                src_ok.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                            println!(
                                "  -> source ready {done_n}/{}: {}",
                                unique_sources.len(),
                                out_p.file_name().unwrap_or_default().to_string_lossy()
                            );
                        } else {
                            eprintln!("  -> source download failed: {url}");
                        }
                    });
                }
            });

            // Phase B: Fast local FFmpeg slice for every winning beat across 6 workers
            struct MatRes {
                aid: String,
                uri: String,
                w: u32,
                h: u32,
                start_ms: u64,
                end_ms: u64,
            }
            let next_idx = std::sync::atomic::AtomicUsize::new(0);
            let ok_cnt = std::sync::atomic::AtomicUsize::new(0);
            let fail_cnt = std::sync::atomic::AtomicUsize::new(0);
            let results_mtx = std::sync::Mutex::new(Vec::<MatRes>::new());

            let workers = 6usize.min(jobs.len().max(1));
            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(|| loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(job) = jobs.get(idx) else { break };
                        let Some(src_mp4) = url_map.get(&job.url) else {
                            fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            continue;
                        };
                        match trim_local_clip_fast(src_mp4, job.s_s, job.e_s, &job.dest) {
                            Ok(mp4) => match verify_downloaded_media(&mp4, "video", 240) {
                                Ok((w, h, d)) => {
                                    let trim_in_ms = ((job.raw_start_s - job.s_s).max(0.0) * 1000.0)
                                        .round()
                                        as u64;
                                    let actual_end_ms = (d * 1000.0).round() as u64;
                                    let uri = std::fs::canonicalize(&mp4)
                                        .unwrap_or(mp4)
                                        .to_string_lossy()
                                        .replace("\\\\?\\", "");
                                    if actual_end_ms<=trim_in_ms {
                                        fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                        continue;
                                    }
                                    let st_ms=trim_in_ms;
                                    let en_ms=actual_end_ms.min(st_ms.saturating_add(job.source_len_ms));
                                    if let Ok(mut g) = results_mtx.lock() {
                                        g.push(MatRes {
                                            aid: job.aid.clone(),
                                            uri,
                                            w,
                                            h,
                                            start_ms: st_ms,
                                            end_ms: en_ms,
                                        });
                                    }
                                    let n = ok_cnt
                                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                                        + 1;
                                    if n % 20 == 0 {
                                        println!("  -> trimmed {n}/{}", jobs.len());
                                    }
                                }
                                Err(_) => {
                                    fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            },
                            Err(_) => {
                                fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                    });
                }
            });

            let finished = results_mtx.into_inner().unwrap_or_default();
            let dl_ok = finished.len();
            let dl_fail = fail_cnt.load(std::sync::atomic::Ordering::Relaxed);
            for res in finished {
                if let Some(atom) = vs.atoms.iter_mut().find(|a| a.atom_id == res.aid) {
                    atom.source_origin_ms=atom.source_origin_ms.saturating_add(atom.start_ms.saturating_sub(res.start_ms));
                    atom.uri = res.uri;
                    atom.width = res.w;
                    atom.height = res.h;
                    atom.start_ms = res.start_ms;
                    atom.end_ms = res.end_ms;
                }
            }
            if dl_fail == 0 {
                let _ = std::fs::remove_dir_all(&sources_dir);
            }
            // A lock applies to this edit. Do not poison the shared vault.
            for (atom,clean) in vs.atoms.iter_mut().zip(&clean_before_lock){atom.clean=*clean;}
            vs.save(&vault)?;
            println!(
                "Materialized ok={dl_ok}, failed={dl_fail}, already_local={already_local} -> {}",
                mdir.display()
            );
        } else {
            println!(
                "Materialized ok=0, failed=0, already_local={already_local} -> {}",
                mdir.display()
            );
        }
    }

    solved.save(&out)?;
    let report = work.join("alignment_report.json");
    write_review_queue(&out, &solved, &vs, &spec, align.then_some(report.as_path()))?;
    let matched = solved
        .nodes
        .iter()
        .filter(|n| n.chosen_atom_id.is_some())
        .count();
    println!(
        "Cut Complete: {matched}/{} beats -> {}",
        solved.nodes.len(),
        out.display()
    );
    Ok(())
}

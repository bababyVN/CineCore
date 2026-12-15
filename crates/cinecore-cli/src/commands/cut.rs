use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    blueprint: PathBuf,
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
    /// Enable music-free idea pacing (split >6.5s B-roll & merge <1.1s fragments) when no BGM exists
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

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        blueprint,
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
    if let Some(map) = music_map {
        let m = cinecore_ir::MusicStructureMap::load(&map)?;
        if bp.bgm_path.is_empty() {
            bp.bgm_path = m.path.clone();
        }
        bp.music_structure = Some(m);
    } else if !no_repace && bp.music_structure.is_none() && !bp.bgm_path.trim().is_empty() {
        let bgm_p = Path::new(bp.bgm_path.trim());
        if bgm_p.is_file() {
            let auto_map_p = out.parent().unwrap_or(Path::new(".")).join("audiomap.json");
            if !auto_map_p.is_file() {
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
            if auto_map_p.is_file() {
                if let Ok(m) = cinecore_ir::MusicStructureMap::load(&auto_map_p) {
                    println!("Auto-Indexed MusicStructureMap -> {} (BPM={:.1})", auto_map_p.display(), m.bpm);
                    bp.music_structure = Some(m);
                }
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
    let work = out.parent().unwrap_or(Path::new(".")).join("solver_tmp");
    if let Some(lock_path) = lock.filter(|p| p.is_file()) {
        let raw = std::fs::read_to_string(&lock_path)?;
        let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        let (pinned, rejected) = pre_apply_lock_before_solve(&mut bp, &mut vs, &lock_val);
        println!("Cut Lock Pre-Applied: pinned={pinned}, rejected_atoms={rejected}");
    }
    if !no_repace {
        cinecore_ir::pacing::arrange_with_options(&mut bp, auto_pace)?;
    }
    let has_embs = !bp.nodes.is_empty() && vs.atoms.iter().any(|a| !a.embedding.is_empty());
    let embs_opt = if has_embs {
        encode_blueprint_cues(&bp, &work, &vs.model_id).ok()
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
                            let (pinned, rejected) = pre_apply_lock_before_solve(&mut bp, &mut vs, &lk_val);
                            if pinned > 0 || rejected > 0 {
                                println!("Visual Rerank [{rr_backend}] applied: pinned={pinned}, rejected={rejected}");
                                solved = solve_sequence(&bp, &vs, &spec, embs_opt.as_deref(), beam_width)?;
                            }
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
            let min_win_s = (sn.node.duration_ms() as f64 / 1000.0).max(4.5);
            let raw_end_s = (atom.end_ms as f64 / 1000.0).max(raw_start_s + min_win_s);
            let s_s = (raw_start_s - pad_sec.max(0.0)).max(0.0);
            let e_s = raw_end_s + pad_sec.max(0.0);
            let dest = mdir.join(format!("{}.mp4", atom.atom_id));

            // Reuse already downloaded valid HD clip on disk if present
            if dest.is_file() && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) > 20_000 {
                if let Ok((w, h, d)) = verify_downloaded_media(&dest, "video", 360) {
                    if w >= 720 {
                        let trim_in_ms = ((raw_start_s - s_s).max(0.0) * 1000.0).round() as u64;
                        let actual_end_ms = (d * 1000.0).round() as u64;
                        atom.uri = std::fs::canonicalize(&dest)
                            .unwrap_or_else(|_| dest.clone())
                            .to_string_lossy()
                            .replace("\\\\?\\", "");
                        atom.width = w;
                        atom.height = h;
                        atom.start_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                        atom.end_ms = actual_end_ms.max(atom.start_ms + 1500);
                        already_local += 1;
                        continue;
                    }
                }
            }

            jobs.push(MatJob {
                aid: aid.clone(),
                url,
                raw_start_s,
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
                                    let st_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                                    let en_ms = actual_end_ms.max(st_ms + 1500);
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
            vs.save(&vault)?;
            println!(
                "Materialized ok={dl_ok}, failed={dl_fail}, already_local={already_local} -> {}",
                mdir.display()
            );
        } else {
            vs.save(&vault)?;
            println!(
                "Materialized ok=0, failed=0, already_local={already_local} -> {}",
                mdir.display()
            );
        }
    } else {
        vs.save(&vault)?;
    }

    solved.save(&out)?;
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

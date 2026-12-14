use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long, default_value_t = 0.085)]
    siglip_threshold: f64,
    #[arg(long, default_value_t = 8)]
    max_queries: usize,
    #[arg(long, default_value_t = 0)]
    promote_top: usize,
    #[arg(long)]
    no_whisper: bool,
    #[arg(long)]
    out_report: Option<PathBuf>,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        blueprint,
        vault,
        project_dir,
        siglip_threshold,
        max_queries,
        promote_top,
        no_whisper,
        out_report,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let solved_tl = SolvedTimeline::load(&solved)?;
    let bp = DirectorBlueprint::load(&blueprint)?;
    let before_store = VaultStore::load(&vault)?;
    let before_clean = before_store.atoms.iter().filter(|a| a.clean).count();

    let (refill_bp, items) = collect_refill_beats(&solved_tl, &bp, siglip_threshold);
    let report_path = out_report.unwrap_or_else(|| project_dir.join("refill_report.md"));

    if items.is_empty() {
        let md = render_refill_report_md(solved_tl.nodes.len(), &items, &[], 0, 0);
        if let Some(p) = report_path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&report_path, md)?;
        println!(
            "Refill Complete: 0 weak non-GFX beats found -> {}",
            report_path.display()
        );
    } else {
        let manifest_path = project_dir.join("sources.json");
        let vault_dir = vault.parent().unwrap_or(Path::new(".")).to_path_buf();
        std::fs::create_dir_all(&vault_dir)?;

        if !manifest_path.is_file() {
            let fallback_topic = if !before_store.topic.trim().is_empty() {
                before_store.topic.clone()
            } else if !bp.video_title.trim().is_empty() {
                bp.video_title.clone()
            } else {
                bp.project_name.clone()
            };
            let m = SourceManifest {
                topic: fallback_topic,
                sources: Vec::new(),
            };
            m.save(&manifest_path)?;
        }

        let tried_log_path = project_dir.join("tried_queries.json");
        let mut tried_log = TriedQueriesLog::load_or_default(&tried_log_path);
        let mut tried_set = tried_log.tried_set();

        let refill_cfg = HunterConfig {
            gap_fill_mode: true,
            cluster_beats: false,
            ..HunterConfig::default()
        };
        let idx = hunt_blueprint_with_history(
            &refill_bp,
            Some(&solved_tl),
            siglip_threshold,
            max_queries,
            &refill_cfg,
            Some(&tried_set),
        )?;
        idx.save(&project_dir.join("refill_hunt_index.json"))?;

        tried_log.pass_count += 1;
        let current_pass = tried_log.pass_count;
        let mut queries_run: Vec<String> = Vec::with_capacity(idx.queries.len());
        for q in &idx.queries {
            let norm = norm_query_key(&q.query);
            if !norm.is_empty() && tried_set.insert(norm.clone()) {
                tried_log.tried_queries.push(norm);
            }
            tried_log.history.push(TriedQueryRecord {
                pass: current_pass,
                angle: q.angle.clone(),
                query: q.query.clone(),
                entity_query: q.entity_query.clone(),
                visual_query: q.visual_query.clone(),
                native_query: q.native_query.clone(),
                beat_ids: q.beat_ids.clone(),
            });
            queries_run.push(format!(
                "[{}] {} (entity={} | visual={} | native={})",
                q.angle, q.query, q.entity_query, q.visual_query, q.native_query
            ));
        }
        tried_log.save(&tried_log_path)?;

        let _ = materialize_index(
            &idx,
            &manifest_path,
            &project_dir.join("hunted_media"),
            2,
            1,
            500,
        )?;
        let mf = SourceManifest::load(&manifest_path)?;

        let model_id = if before_store.model_id.trim().is_empty() {
            "google/siglip2-so400m-patch14-384"
        } else {
            before_store.model_id.as_str()
        };
        let mut updated_store = if !mf.sources.is_empty() {
            build_deep_vault(&mf, &vault_dir, model_id, 0, no_whisper, false)?
        } else {
            before_store.clone()
        };
        // Preserve prior virtual/internet atoms & video_digests outside sources.json
        let mut seen_aids: std::collections::HashSet<String> = updated_store
            .atoms
            .iter()
            .map(|a| a.atom_id.clone())
            .collect();
        for old_a in &before_store.atoms {
            if (old_a.virtual_url.is_some() || old_a.source_id.starts_with("vyt_"))
                && seen_aids.insert(old_a.atom_id.clone())
            {
                updated_store.atoms.push(old_a.clone());
            }
        }
        if updated_store.video_digests.is_empty() && !before_store.video_digests.is_empty() {
            updated_store.video_digests = before_store.video_digests.clone();
        }
        let _ = populate_photo_focal_points(&mut updated_store);
        updated_store.save(&vault)?;

        let mut promoted_sources = 0usize;
        if promote_top > 0 {
            let picked = select_top_internet_sources_for_promotion(
                &updated_store,
                Some(&refill_bp),
                promote_top,
            );
            if !picked.is_empty() {
                let (ps, _) = promote_internet_sources_to_scdet(
                    &vault, &vault_dir, &picked, true, false, 0, no_whisper,
                )?;
                promoted_sources = ps;
                updated_store = VaultStore::load(&vault)?;
            }
        }

        let after_clean = updated_store.atoms.iter().filter(|a| a.clean).count();
        let added_clean_atoms = after_clean.saturating_sub(before_clean);
        let md = render_refill_report_md(
            solved_tl.nodes.len(),
            &items,
            &queries_run,
            added_clean_atoms,
            promoted_sources,
        );
        if let Some(p) = report_path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&report_path, md)?;
        println!(
                    "Refill Complete: targeted_beats={} | queries={} | added_clean_atoms={} | promoted={} -> {}",
                    items.len(),
                    queries_run.len(),
                    added_clean_atoms,
                    promoted_sources,
                    report_path.display()
                );
    }
    Ok(())
}

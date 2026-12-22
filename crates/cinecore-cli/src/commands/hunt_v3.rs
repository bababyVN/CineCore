use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    query: Option<String>,
    /// Execute a reviewed search.json from edit-plan in bounded batches.
    #[arg(long,conflicts_with_all=["query","blueprint","solved"])]
    search_plan: Option<PathBuf>,
    #[arg(long,requires="search_plan")]
    query_offset: Option<usize>,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    solved: Option<PathBuf>,
    #[arg(long, default_value_t = 0.088)]
    siglip_threshold: f64,
    #[arg(long, default_value = "")]
    scope: String,
    #[arg(long, default_value = "now")]
    phase: String,
    #[arg(long, default_value_t = 12)]
    max_queries: usize,
    #[arg(long, default_value_t = 6)]
    limit: usize,
    #[arg(long)]
    out_index: PathBuf,
    #[arg(long)]
    materialize: bool,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    /// Still-image fallback per query. Use zero to require moving footage.
    #[arg(long, default_value_t = 0)]
    max_photos: usize,
    /// Moving-footage budget per query.
    #[arg(long, default_value_t = 3)]
    max_videos: usize,
    #[arg(long, default_value_t = 500)]
    min_short_side: u32,
    #[arg(long)]
    no_youtube: bool,
    #[arg(long)]
    no_sniff: bool,
    #[arg(long)]
    no_cluster_beats: bool,
    #[arg(long)]
    gap_fill: bool,
    #[arg(long)]
    no_cache: bool,
    #[arg(long)]
    article_url: Option<String>,
    #[arg(long)]
    article_index: Option<PathBuf>,
    /// Auto-seed reference portraits (Wikipedia/Wikimedia/TMDB) into reference_faces/ from --blueprint or --scope
    #[arg(long)]
    seed_faces: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        query,
        search_plan,query_offset,
        blueprint,
        solved,
        siglip_threshold,
        scope,
        phase,
        max_queries,
        limit,
        out_index,
        materialize,
        manifest,
        media_dir,
        max_photos,
        max_videos,
        min_short_side,
        no_youtube,
        no_sniff,
        no_cluster_beats,
        gap_fill,
        no_cache,
        article_url,
        article_index,
        seed_faces,
    } = args;
    if seed_faces {
        let py = python_gpu_exe();
        let seed_script = worker_script_path().with_file_name("face_seed.py");
        if seed_script.is_file() {
            let mut scmd = std::process::Command::new(&py);
            scmd.env("PYTHONUTF8", "1").arg(&seed_script);
            if let Some(ref bp_p) = blueprint {
                scmd.args(["--blueprint"]).arg(bp_p);
            } else if !scope.trim().is_empty() {
                scmd.args(["--entity", scope.trim(), "--era", &phase]);
            }
            let _ = scmd.status();
        }
    }
    let cfg = HunterConfig {
        limit_per_provider: limit,
        enable_sniff: !no_sniff,
        enable_youtube_meta: !no_youtube,
        cluster_beats: !no_cluster_beats,
        gap_fill_mode: gap_fill,
        use_cache: !no_cache,
    };
    let seed_query = query.clone().unwrap_or_default();
    let mut idx = if let Some(path)=search_plan{
        anyhow::ensure!(path!=out_index && (!out_index.exists() || path.canonicalize()?!=out_index.canonicalize()?),"Use a separate output index");
        let rows:Vec<cinecore_hunter::EntityQuery>=serde_json::from_slice(&std::fs::read(path)?)?;
        let start=query_offset.unwrap_or(0);
        let batch:Vec<_>=rows.into_iter().skip(start).take(max_queries).collect();
        anyhow::ensure!(!batch.is_empty(),"No queries in the requested batch");
        cinecore_hunter::hunt_search_plan(batch,&cfg)?
    }else if let Some(q) = query {
        hunt_universal(&q, &scope, &phase, &cfg)?
    } else if let Some(bp_path) = blueprint {
        let bp = DirectorBlueprint::load(&bp_path)?;
        let st = if let Some(sp) = solved {
            Some(SolvedTimeline::load(&sp)?)
        } else {
            None
        };
        hunt_blueprint(&bp, st.as_ref(), siglip_threshold, max_queries, &cfg)?
    } else if article_url.is_some() || article_index.is_some() {
        UniversalHuntIndex {
            mode: "article_extract".into(),
            active_providers: vec!["web_extract_article".into()],
            queries: Vec::new(),
            evidences: Vec::new(),
            candidates: Vec::new(),
        }
    } else {
        bail!("Specify --query <text>, --blueprint <path>, --article-url, or --article-index for hunt-v3");
    };
    let effective_q = if !seed_query.trim().is_empty() {
        seed_query
    } else {
        idx.queries.first().map(|q| q.query.clone()).unwrap_or_else(|| "article evidence".into())
    };
    if let Some(aurl) = article_url {
        let extracted_json = out_index.with_extension("article.json");
        let py = python_gpu_exe();
        let script = worker_script_path().with_file_name("web_extract.py");
        if script.is_file() {
            let status = std::process::Command::new(&py)
                .env("PYTHONUTF8", "1")
                .arg(&script)
                .args(["--url", &aurl, "--out"])
                .arg(&extracted_json)
                .status();
            if status.is_ok_and(|s| s.success()) && extracted_json.is_file() {
                if let Ok(extra) = load_article_index_candidates(&extracted_json, &effective_q, &scope, &phase) {
                    idx.candidates.extend(extra);
                    if !idx.active_providers.iter().any(|p| p == "web_extract_article") {
                        idx.active_providers.push("web_extract_article".into());
                    }
                }
            }
        }
    }
    if let Some(aidx) = article_index {
        if aidx.is_file() {
            if let Ok(extra) = load_article_index_candidates(&aidx, &effective_q, &scope, &phase) {
                idx.candidates.extend(extra);
                if !idx.active_providers.iter().any(|p| p == "web_extract_article") {
                    idx.active_providers.push("web_extract_article".into());
                }
            }
        }
    }
    idx.save(&out_index)?;
    println!(
                "Mắt Thần v3 [{}]: {} provider(s), {} query(ies), {} article evidence(s), {} clean candidate(s) -> {}",
                idx.mode,
                idx.active_providers.len(),
                idx.queries.len(),
                idx.evidences.len(),
                idx.candidates.len(),
                out_index.display()
            );
    if materialize {
        let mf_path = manifest.unwrap_or_else(|| media_dir.join("manifest.json"));
        let rep = materialize_index(
            &idx,
            &mf_path,
            &media_dir,
            max_photos,
            max_videos,
            min_short_side,
        )?;
        println!(
            "Materialize v3: +{} photo(s), +{} video(s) (rejected={}, dups={}) -> {}",
            rep.added_photos,
            rep.added_videos,
            rep.rejected_quality,
            rep.skipped_duplicates,
            mf_path.display()
        );
    }
    Ok(())
}

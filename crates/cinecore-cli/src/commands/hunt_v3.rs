use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    query: Option<String>,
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
    #[arg(long, default_value_t = 3)]
    max_photos: usize,
    #[arg(long, default_value_t = 1)]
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
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        query,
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
    } = args;
    let cfg = HunterConfig {
        limit_per_provider: limit,
        enable_sniff: !no_sniff,
        enable_youtube_meta: !no_youtube,
        cluster_beats: !no_cluster_beats,
        gap_fill_mode: gap_fill,
        use_cache: !no_cache,
    };
    let idx = if let Some(q) = query {
        hunt_universal(&q, &scope, &phase, &cfg)?
    } else if let Some(bp_path) = blueprint {
        let bp = DirectorBlueprint::load(&bp_path)?;
        let st = if let Some(sp) = solved {
            Some(SolvedTimeline::load(&sp)?)
        } else {
            None
        };
        hunt_blueprint(&bp, st.as_ref(), siglip_threshold, max_queries, &cfg)?
    } else {
        bail!("Specify either --query <text> or --blueprint <path> for hunt-v3");
    };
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

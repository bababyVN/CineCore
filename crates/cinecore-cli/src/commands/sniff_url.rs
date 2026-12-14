use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    url: String,
    #[arg(long, default_value = "")]
    query: String,
    #[arg(long, default_value = "")]
    scope: String,
    #[arg(long, default_value = "now")]
    phase: String,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long, default_value_t = 3)]
    max_photos: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        url,
        query,
        scope,
        phase,
        out,
        manifest,
        media_dir,
        max_photos,
    } = args;
    let (ev, cands) = sniff_webpage(&url, &query, &scope, &phase, 12, max_photos.max(4))?;
    let idx = UniversalHuntIndex {
        mode: "zero_key_sniffer".into(),
        active_providers: vec!["web_sniffer".into()],
        queries: vec![cinecore_hunter::EntityQuery {
            query: if query.is_empty() {
                ev.headline.clone()
            } else {
                query
            },
            scope,
            phase,
            desired_kind: "photo".into(),
            beat_ids: vec![],
            ..Default::default()
        }],
        evidences: vec![ev.clone()],
        candidates: cands,
    };
    idx.save(&out)?;
    println!(
        "Web Sniffer [{}]: headline=\"{}\" | {} clean image(s), {} video(s) -> {}",
        ev.domain,
        ev.headline,
        idx.candidates.len(),
        ev.video_urls.len(),
        out.display()
    );
    if let Some(mf_path) = manifest {
        let rep = materialize_index(&idx, &mf_path, &media_dir, max_photos, 0, 400)?;
        println!(
            "Materialize Sniff: +{} photo(s) (rejected={}, dups={}) -> {}",
            rep.added_photos,
            rep.rejected_quality,
            rep.skipped_duplicates,
            mf_path.display()
        );
    }
    Ok(())
}

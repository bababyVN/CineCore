use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    index: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long, default_value_t = 3)]
    max_photos_per_query: usize,
    #[arg(long, default_value_t = 1)]
    max_videos_per_query: usize,
    #[arg(long, default_value_t = 500)]
    min_short_side: u32,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        index,
        manifest,
        media_dir,
        max_photos_per_query,
        max_videos_per_query,
        min_short_side,
    } = args;
    let idx = UniversalHuntIndex::load(&index)?;
    let rep = materialize_index(
        &idx,
        &manifest,
        &media_dir,
        max_photos_per_query,
        max_videos_per_query,
        min_short_side,
    )?;
    println!(
        "Materialize v3: +{} photo(s), +{} video(s) (rejected={}, dups={}) -> {}",
        rep.added_photos,
        rep.added_videos,
        rep.rejected_quality,
        rep.skipped_duplicates,
        manifest.display()
    );
    Ok(())
}

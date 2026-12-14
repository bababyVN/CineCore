use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    index: PathBuf,
    #[arg(long)]
    picks: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        index,
        picks,
        manifest,
        media_dir,
    } = args;
    let added = virtual_materialize(&index, &picks, &manifest, &media_dir)?;
    println!(
        "Virtual Materialize: downloaded/cached {} new slice(s) -> {}",
        added,
        manifest.display()
    );
    Ok(())
}

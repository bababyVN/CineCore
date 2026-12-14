use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    bible: Option<PathBuf>,
    #[arg(long)]
    out: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { vault, bible, out } = args;
    let vs = VaultStore::load(&vault)?;
    let bible_opt = bible
        .as_ref()
        .filter(|p| p.is_file())
        .and_then(|p| FilmStoryBible::load(p).ok());
    let out_path = out.unwrap_or_else(|| {
        vault
            .parent()
            .unwrap_or(Path::new("."))
            .join("vault_inventory.md")
    });
    let stats = generate_vault_inventory_md(&vs, bible_opt.as_ref(), &out_path)?;
    println!(
                "Vault Inventory Ready -> {} | clean={} (video={}, photo={}) | arcs={} | 1080p={} 720p={} 480p={}",
                out_path.display(),
                stats.total_clean,
                stats.video_atoms,
                stats.photo_atoms,
                stats.event_arcs,
                stats.res_1080p,
                stats.res_720p,
                stats.res_480p
            );
    Ok(())
}

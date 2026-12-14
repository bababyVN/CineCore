use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_bible: PathBuf,
    #[arg(long, default_value = "scene_sheets")]
    sheets_dir: PathBuf,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long, default_value = "")]
    film_title: String,
    #[arg(long, default_value = "story_cache")]
    whisper_cache_dir: PathBuf,
    #[arg(long, default_value_t = 48)]
    max_scenes: usize,
    #[arg(long)]
    enrichment: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        out_bible,
        sheets_dir,
        srt,
        film_title,
        whisper_cache_dir,
        max_scenes,
        enrichment,
    } = args;
    let bible = index_film_to_story_bible(
        &vault,
        &out_bible,
        &sheets_dir,
        srt.as_deref(),
        &film_title,
        &whisper_cache_dir,
        max_scenes,
    )?;
    println!(
        "Story Bible Indexed [{}]: {} scenes | {} character clusters -> {} (sheets: {})",
        bible.film_title,
        bible.scenes.len(),
        bible.character_map.len(),
        out_bible.display(),
        sheets_dir.display()
    );
    if let Some(enr_p) = enrichment.filter(|p| p.is_file()) {
        let (cu, su) = enrich_story_bible(&out_bible, &vault, &enr_p)?;
        println!(
                    "Story Bible Enriched: {} character name(s), {} scene summary(ies) stamped onto Vault atoms.",
                    cu, su
                );
    }
    if let Ok(vs_inv) = VaultStore::load(&vault) {
        let inv_path = vault
            .parent()
            .unwrap_or(Path::new("."))
            .join("vault_inventory.md");
        if let Ok(inv_stats) = generate_vault_inventory_md(&vs_inv, Some(&bible), &inv_path) {
            println!(
                "Vault Inventory Updated -> {} ({} clean atoms, {} EventArcs)",
                inv_path.display(),
                inv_stats.total_clean,
                inv_stats.event_arcs
            );
        }
    }
    Ok(())
}

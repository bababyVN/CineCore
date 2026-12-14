use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value = "auto")]
    vlm_backend: String,
    #[arg(long)]
    vlm_model: Option<String>,
    #[arg(long, default_value_t = 0)]
    max_atoms: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        vlm_backend,
        vlm_model,
        max_atoms,
    } = args;
    enrich_vault_deep(&vault, &vlm_backend, vlm_model.as_deref(), max_atoms)?;
    let mut vs = VaultStore::load(&vault)?;
    let gstats = build_temporal_context_graph(&mut vs);
    let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
    let story_vecs = populate_story_embeddings(&mut vs, &work_dir).unwrap_or(0);
    vs.save(&vault)?;
    let inv_path = vault
        .parent()
        .unwrap_or(Path::new("."))
        .join("vault_inventory.md");
    let inv_stats = generate_vault_inventory_md(&vs, None, &inv_path)?;
    println!(
        "EnrichVault Complete -> {} | arcs={} | story_vecs={} | inventory={} ({} clean atoms)",
        vault.display(),
        gstats.event_arcs,
        story_vecs,
        inv_path.display(),
        inv_stats.total_clean
    );
    Ok(())
}

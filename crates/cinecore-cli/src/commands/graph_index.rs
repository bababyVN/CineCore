use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value_t = false)]
    skip_story_gpu: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        skip_story_gpu,
    } = args;
    let t0 = std::time::Instant::now();
    let mut vs = VaultStore::load(&vault)?;
    let gstats = build_temporal_context_graph(&mut vs);
    let graph_ms = t0.elapsed().as_millis();
    let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
    let story_vecs = if skip_story_gpu {
        0
    } else {
        populate_story_embeddings(&mut vs, &work_dir)?
    };
    vs.save(&vault)?;
    let inv_path = vault
        .parent()
        .unwrap_or(Path::new("."))
        .join("vault_inventory.md");
    let _ = generate_vault_inventory_md(&vs, None, &inv_path);
    let total_ms = t0.elapsed().as_millis();
    println!(
                "GraphIndex Complete ({total_ms}ms total, pure_rust_graph={graph_ms}ms): clean={} | event_arcs={} | linked_edges={} | temporal_vecs={} | context_texts={} | story_vecs_added={} -> {} (inventory={})",
                gstats.total_clean,
                gstats.event_arcs,
                gstats.linked_edges,
                gstats.temporal_vecs_built,
                gstats.context_texts_built,
                story_vecs,
                vault.display(),
                inv_path.display()
            );
    Ok(())
}

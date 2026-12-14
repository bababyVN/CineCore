use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    query: String,
    #[arg(long)]
    global_dir: Option<PathBuf>,
    #[arg(long, default_value_t = 12)]
    max_results: usize,
    #[arg(long, default_value_t = false)]
    include_catalog: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        query,
        global_dir,
        max_results,
        include_catalog,
    } = args;
    let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
    let atoms = query_global_vault(&gdir, &query, max_results)?;
    println!("GlobalVault matches ({}) for '{}':", atoms.len(), query);
    for (i, a) in atoms.iter().enumerate() {
        let objs: Vec<String> = a
            .detected_objects
            .iter()
            .take(4)
            .map(|o| format!("{}({:.2})", o.label, o.score))
            .collect();
        println!(
            "  [{}] {} | {}..{}ms | {} | objs=[{}]",
            i + 1,
            a.atom_id,
            a.start_ms,
            a.end_ms,
            a.source_id,
            objs.join(", ")
        );
    }
    if include_catalog {
        let cat = query_offline_catalog(&gdir, &query, max_results)?;
        println!("OfflineCatalog matches ({}) for '{}':", cat.len(), query);
        for (i, c) in cat.iter().enumerate() {
            println!(
                "  [{}] [{}] {} | {}s..{}s | {}",
                i + 1,
                c.source_kind,
                c.title,
                c.start_s,
                c.end_s,
                c.media_url
            );
        }
    }
    Ok(())
}

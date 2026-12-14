use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    global_dir: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { vault, global_dir } = args;
    let vs = VaultStore::load(&vault)?;
    let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
    let stats = sync_project_to_global_vault(&vs, &gdir)?;
    println!(
        "GlobalSync Complete -> {} | added={} updated={} total_global_atoms={}",
        gdir.display(),
        stats.added,
        stats.updated,
        stats.total_global_atoms
    );
    Ok(())
}

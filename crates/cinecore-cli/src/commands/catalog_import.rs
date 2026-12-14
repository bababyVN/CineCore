use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    input: PathBuf,
    #[arg(long, default_value = "auto")]
    kind: String,
    #[arg(long)]
    global_dir: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        input,
        kind,
        global_dir,
    } = args;
    let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
    let n = import_offline_catalog(&input, &kind, &gdir)?;
    println!(
        "CatalogImport Complete -> imported {} entries ({}) from {} into {}",
        n,
        kind,
        input.display(),
        gdir.display()
    );
    Ok(())
}

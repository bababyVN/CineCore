use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    query: String,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 6)]
    limit: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { query, out, limit } = args;
    let idx = virtual_search(&query, &out, limit)?;
    println!(
        "Virtual Web Index [0 MB media downloaded]: {} item(s) -> {}",
        idx.items.len(),
        out.display()
    );
    Ok(())
}

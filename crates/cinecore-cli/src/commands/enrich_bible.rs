use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    bible: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    enrichment: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        bible,
        vault,
        enrichment,
    } = args;
    let (cu, su) = enrich_story_bible(&bible, &vault, &enrichment)?;
    println!(
        "Enriched Story Bible: {} character name(s), {} scene summary(ies) updated.",
        cu, su
    );
    Ok(())
}

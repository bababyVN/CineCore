use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    strict: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        strict,
    } = args;
    let tl = SolvedTimeline::load(&solved)?;
    let vs = VaultStore::load(&vault)?;
    let rep = validate_solved_timeline(&tl, &vs, strict)?;
    println!(
                "AUDIT PASS: nodes={} | duration={:.2}s | gaps={}ms | dup_atoms={} | hero_mismatches={} | missing={}",
                rep.total_nodes, rep.total_duration_ms as f64 / 1000.0,
                rep.timeline_gaps_ms, rep.repeated_atoms, rep.hero_mismatches, rep.missing_assets
            );
    Ok(())
}

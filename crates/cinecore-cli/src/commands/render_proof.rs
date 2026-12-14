use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_jpg: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        out_jpg,
    } = args;
    run_proof_renderer(&solved, &vault, &out_jpg)?;
    Ok(())
}

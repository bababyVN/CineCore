use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 8)]
    rows_per_sheet: usize,
    #[arg(long)]
    only_priority: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        out_dir,
        rows_per_sheet,
        only_priority,
    } = args;
    run_vlm_sheet_renderer(&solved, &vault, &out_dir, rows_per_sheet, only_priority)?;
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 10)]
    batch_size: usize,
    #[arg(long, default_value_t = 5)]
    top_k: usize,
    #[arg(long)]
    start_beat: Option<usize>,
    #[arg(long)]
    end_beat: Option<usize>,
    /// Auto-pass crystal-clear non-Hero B-roll beats to save 30-60% LLM vision & text tokens
    #[arg(long, default_value_t = false)]
    smart: bool,
    #[arg(long, default_value_t = 0.175)]
    auto_accept_siglip: f64,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        out_dir,
        batch_size,
        top_k,
        start_beat,
        end_beat,
        smart,
        auto_accept_siglip,
    } = args;
    let summary = run_edit_pack_verb(
        &solved,
        &vault,
        &out_dir,
        batch_size,
        top_k,
        start_beat,
        end_beat,
        smart,
        auto_accept_siglip,
    )?;
    println!(
                "EditPack Complete: range_beats={} | review={} | auto_ok={} | gfx={} | token_savings={:.1}% | batches={} -> {}",
                summary.total_beats_in_range,
                summary.review_beats,
                summary.auto_ok_beats,
                summary.gfx_beats,
                summary.token_savings_pct,
                summary.batches.len(),
                out_dir.display()
            );
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, default_value = "sheets")]
    mode: String,
    #[arg(long)]
    solved: Option<PathBuf>,
    #[arg(long)]
    vault: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 8)]
    rows_per_sheet: usize,
    #[arg(long)]
    only_priority: bool,
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long, default_value_t = 0.0)]
    start: f64,
    #[arg(long, default_value_t = 8.0)]
    end: f64,
    #[arg(long, default_value_t = 4.0)]
    fps: f64,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        mode,
        solved,
        vault,
        out,
        rows_per_sheet,
        only_priority,
        input,
        start,
        end,
        fps,
    } = args;
    match mode.trim().to_ascii_lowercase().as_str() {
        "sheets" | "sheet" => {
            let s = solved.ok_or_else(|| anyhow::anyhow!("--solved required for --mode sheets"))?;
            let v = vault.ok_or_else(|| anyhow::anyhow!("--vault required for --mode sheets"))?;
            run_vlm_sheet_renderer(&s, &v, &out, rows_per_sheet, only_priority)?;
        }
        "clip" | "fps" => {
            let inp = input.ok_or_else(|| anyhow::anyhow!("--input required for --mode clip"))?;
            let rep = inspect_clip_filmstrip(&inp, start, end, fps, &out)?;
            println!(
                "See Clip -> {} ({:.2}s..{:.2}s @ {:.1}fps, {} frames, audio_waveform={})",
                rep.out_image, rep.start_s, rep.end_s, rep.fps, rep.frame_count, rep.has_audio
            );
        }
        other => bail!("Unknown --mode '{other}'. Expected 'sheets' or 'clip'."),
    }
    Ok(())
}

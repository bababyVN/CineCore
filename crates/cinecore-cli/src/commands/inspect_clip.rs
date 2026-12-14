use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    input: PathBuf,
    #[arg(long, default_value_t = 0.0)]
    start: f64,
    #[arg(long, default_value_t = 8.0)]
    end: f64,
    #[arg(long, default_value_t = 4.0)]
    fps: f64,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        input,
        start,
        end,
        fps,
        out,
    } = args;
    let rep = inspect_clip_filmstrip(&input, start, end, fps, &out)?;
    println!(
        "Inspect Clip Saved -> {} ({:.2}s..{:.2}s @ {:.1}fps, {} frames, audio_waveform={})",
        rep.out_image, rep.start_s, rep.end_s, rep.fps, rep.frame_count, rep.has_audio
    );
    Ok(())
}

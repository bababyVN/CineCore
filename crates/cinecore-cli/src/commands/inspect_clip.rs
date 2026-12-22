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
    /// Return a structured inspection receipt and require a new output path.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        input,
        start,
        end,
        fps,
        out,
        json,
    } = args;
    if json {
        anyhow::ensure!(!out.exists(), "Choose a new filmstrip output path");
    }
    let rep = inspect_clip_filmstrip(&input, start, end, fps, &out)?;
    if json {
        println!("{}", serde_json::to_string(&rep)?);
        return Ok(());
    }
    println!(
        "Inspect Clip Saved -> {} ({:.2}s..{:.2}s @ {:.1}fps, {} frames, audio_waveform={})",
        rep.out_image, rep.start_s, rep.end_s, rep.fps, rep.frame_count, rep.has_audio
    );
    Ok(())
}

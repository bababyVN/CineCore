use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    voice: PathBuf,
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    out_prosody: Option<PathBuf>,
    #[arg(long)]
    out_blueprint: Option<PathBuf>,
    #[arg(long)]
    transcribe_srt: Option<PathBuf>,
    #[arg(long)]
    words_out: Option<PathBuf>,
    #[arg(long, default_value_t = 280)]
    max_snap_ms: u64,
    #[arg(long, default_value_t = 1500)]
    min_clip_ms: u64,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        voice,
        blueprint,
        out_prosody,
        out_blueprint,
        transcribe_srt,
        words_out,
        max_snap_ms,
        min_clip_ms,
    } = args;
    if let Some(srt_out) = transcribe_srt {
        transcribe_voice_to_srt_with_words(&voice, &srt_out, words_out.as_deref())?;
        println!("Transcribed SRT -> {}", srt_out.display());
    }
    let pros = analyze_voice_prosody(&voice)?;
    let pros_out = out_prosody.unwrap_or_else(|| {
        blueprint
            .parent()
            .unwrap_or(Path::new("."))
            .join("prosody_profile.json")
    });
    pros.save(&pros_out)?;
    let mut bp = DirectorBlueprint::load(&blueprint)?;
    let snapped = snap_blueprint_to_prosody(&mut bp, &pros, max_snap_ms, min_clip_ms);
    let bp_out = out_blueprint.unwrap_or_else(|| blueprint.clone());
    bp.save(&bp_out)?;
    println!(
        "Voice Prosody Ready: pauses={} | peaks={} | snapped_cuts={} -> {}",
        pros.pauses.len(),
        pros.emphasis_peaks.len(),
        snapped,
        bp_out.display()
    );
    Ok(())
}

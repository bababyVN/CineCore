use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    voice: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    out_blueprint: Option<PathBuf>,
    #[arg(long, default_value_t = 280)]
    max_snap_ms: u64,
    #[arg(long, default_value_t = 1500)]
    min_clip_ms: u64,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        voice,
        out,
        blueprint,
        out_blueprint,
        max_snap_ms,
        min_clip_ms,
    } = args;
    let prof = analyze_voice_prosody(&voice)?;
    prof.save(&out)?;
    println!(
                "Voice Prosody [{}]: duration={:.2}s | median_db={:.1}dB | pauses={} | emphasis_peaks={} -> {}",
                voice.display(),
                prof.duration_ms as f64 / 1000.0,
                prof.median_speech_db,
                prof.pauses.len(),
                prof.emphasis_peaks.len(),
                out.display()
            );
    if let Some(bp_path) = blueprint {
        let mut bp = DirectorBlueprint::load(&bp_path)?;
        let snapped = snap_blueprint_to_prosody(&mut bp, &prof, max_snap_ms, min_clip_ms);
        let save_p = out_blueprint.unwrap_or(bp_path);
        bp.save(&save_p)?;
        println!(
            "Prosody Cut Snap: {} cut boundary(ies) snapped -> {}",
            snapped,
            save_p.display()
        );
    }
    Ok(())
}

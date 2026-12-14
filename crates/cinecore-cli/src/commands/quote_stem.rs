use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    input: PathBuf,
    #[arg(long, default_value_t = 0)]
    start_ms: u64,
    #[arg(long, default_value_t = 0)]
    duration_ms: u64,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    reverb: bool,
}

pub(super) fn run(a: Options) -> Result<()> {
    let dry = if a.reverb {
        a.out.with_extension("dry.wav")
    } else {
        a.out.clone()
    };
    if !a
        .out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        || a.input == a.out
        || a.input == dry
    {
        bail!("Choose a separate WAV output");
    }
    cinecore_audio::separate_quote_vocal_stem(&a.input, a.start_ms, a.duration_ms, &dry)?;
    if a.reverb {
        cinecore_audio::stem::reverb_tail(&dry, &a.out)?;
    }
    println!("{}", a.out.display());
    Ok(())
}

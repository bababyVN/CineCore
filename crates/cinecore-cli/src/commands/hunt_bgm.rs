use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, default_value = "nostalgic")]
    mood: String,
    #[arg(long, default_value = "bgm_vault")]
    out_dir: PathBuf,
    #[arg(long)]
    music_index: Option<PathBuf>,
    #[arg(long)]
    climax_ms: Option<u64>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        mood,
        out_dir,
        music_index,
        climax_ms,
    } = args;
    let mut args = vec![
        "--mode".into(),
        "hunt-bgm".into(),
        "--mood".into(),
        mood,
        "--out-dir".into(),
        out_dir.to_string_lossy().to_string(),
    ];
    if let Some(path) = music_index {
        args.extend(["--music-index".into(), path.display().to_string()]);
    }
    if let Some(ms) = climax_ms {
        args.extend(["--climax-ms".into(), ms.to_string()]);
    }
    let out = run_source_hunter(&args)?;
    println!("{}", out.trim());
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, default_value = "nostalgic")]
    mood: String,
    #[arg(long, default_value = "bgm_vault")]
    out_dir: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { mood, out_dir } = args;
    let args = vec![
        "--mode".into(),
        "hunt-bgm".into(),
        "--mood".into(),
        mood,
        "--out-dir".into(),
        out_dir.to_string_lossy().to_string(),
    ];
    let out = run_source_hunter(&args)?;
    println!("{}", out.trim());
    Ok(())
}

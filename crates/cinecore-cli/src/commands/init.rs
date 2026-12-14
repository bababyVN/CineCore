use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long)]
    topic: String,
    #[arg(long)]
    title: String,
    #[arg(long, default_value = "top15_docu")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long, default_value = "")]
    voice: String,
    #[arg(long, default_value = "")]
    bgm: String,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        project_dir,
        topic,
        title,
        plugin,
        plugins_dir,
        srt,
        voice,
        bgm,
    } = args;
    let bp_path = run_init_verb(
        &project_dir,
        &topic,
        &title,
        &plugin,
        &plugins_dir,
        srt.as_deref(),
        &voice,
        &bgm,
    )?;
    println!(
        "Initialized CineCore 5.0 project [{}] -> {} (blueprint={})",
        plugin,
        project_dir.display(),
        bp_path.display()
    );
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project_name: String,
    #[arg(long)]
    video_title: String,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long, default_value = "")]
    voice: String,
    #[arg(long, default_value = "")]
    bgm: String,
    #[arg(long)]
    cartridge: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        project_name,
        video_title,
        srt,
        voice,
        bgm,
        cartridge,
        out,
    } = args;
    let spec = CartridgeSpec::load(&cartridge)?;
    let out_dir = out.parent().unwrap_or(Path::new("."));
    let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, out_dir)?;
    let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
    bp.save(&out)?;
    println!(
        "Compiled DirectorBlueprint ({} nodes) -> {}",
        bp.nodes.len(),
        out.display()
    );
    Ok(())
}

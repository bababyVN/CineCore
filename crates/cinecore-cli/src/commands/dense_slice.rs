use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    bible: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    scene_id: String,
    #[arg(long)]
    cue: String,
    #[arg(long, default_value_t = 6)]
    max_clips: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        bible,
        vault,
        scene_id,
        cue,
        max_clips,
    } = args;
    let created = dense_slice_scene_2fps(&bible, &vault, &scene_id, &cue, max_clips)?;
    println!(
        "Dense 2fps Action Slice [{}]: created {} peak-action atom(s) -> {}",
        scene_id,
        created.len(),
        vault.display()
    );
    Ok(())
}

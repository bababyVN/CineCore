use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long)]
    cartridge: Option<PathBuf>,
    #[arg(long, default_value = "cartridges")]
    cartridges_dir: PathBuf,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long, default_value = "127.0.0.1:8787")]
    addr: String,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        blueprint,
        manifest,
        cartridge,
        cartridges_dir,
        media_dir,
        addr,
    } = args;
    let tl = SolvedTimeline::load(&solved)?;
    let default_cart =
        cartridge.unwrap_or_else(|| cartridges_dir.join(format!("{}.toml", tl.cartridge_name)));
    serve_director_ui(&StudioConfig {
        solved_path: solved,
        vault_path: vault,
        blueprint_path: blueprint,
        manifest_path: manifest,
        cartridge_path: default_cart,
        cartridges_dir,
        media_dir,
        addr,
    })?;
    Ok(())
}

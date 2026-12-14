use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(a: Options) -> Result<()> {
    cinecore_audio::master::master_program(&a.input, &a.out)
}

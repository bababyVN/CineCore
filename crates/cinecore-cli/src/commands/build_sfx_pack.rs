use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, default_value = "sfx_pack")]
    out_dir: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { out_dir } = args;
    let pack = ensure_sfx_pack(&out_dir)?;
    println!(
        "Studio Micro-SFX Pack ({} assets) -> {}",
        pack.files.len(),
        out_dir.display()
    );
    for (k, p) in &pack.files {
        let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        println!(
            "  - {:?}: {} ({:.1} KB)",
            k,
            p.display(),
            sz as f64 / 1024.0
        );
    }
    Ok(())
}

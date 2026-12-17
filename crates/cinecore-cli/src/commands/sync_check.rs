use super::*;
use anyhow::Context;

/// Check a file already encoded from the actual draft. No media is uploaded.
#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    pub(super) solved: PathBuf,
    #[arg(long)]
    pub(super) vault: PathBuf,
    /// Defaults to the export matching the solved edit and vault.
    #[arg(long)]
    pub(super) draft: Option<PathBuf>,
    #[arg(long)]
    pub(super) program: PathBuf,
    /// Original, continuous voice or program mix, on the picture clock.
    #[arg(long, conflicts_with="compare_slices")]
    pub(super) reference: Option<PathBuf>,
    /// Check a compact voice recording against the A1 splice list.
    #[arg(long)]
    pub(super) compare_slices: bool,
    /// Also compare a rendered midpoint against each selected source.
    #[arg(long)]
    pub(super) pictures: bool,
    #[arg(long, default_value_t=40.0)]
    pub(super) tolerance: f64,
    #[arg(long)]
    pub(super) out: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let draft = args.draft.or_else(||matching_export(&args.solved, &args.vault, None))
        .context("No matching export. Supply --draft or export this solve first.")?;
    let out = args.out.unwrap_or_else(||args.program.with_extension("sync.json"));
    let mut check = Command::new(review_python());
    check.env("PYTHONUTF8","1")
        .arg(worker_script_path().with_file_name("sync_qc.py"))
        .arg("--draft").arg(draft)
        .arg("--program").arg(args.program)
        .arg("--solved").arg(args.solved)
        .arg("--vault").arg(args.vault)
        .arg("--tolerance").arg(args.tolerance.to_string())
        .arg("--out").arg(&out);
    if let Some(p)=args.reference { check.arg("--reference").arg(p); }
    if args.pictures { check.arg("--pictures"); }
    if args.compare_slices { check.arg("--compare-slices"); }
    if !check.status()?.success() {
        bail!("Sync check failed. See diagnostic output and {}",out.display());
    }
    println!("Sync report -> {}", out.display());
    Ok(())
}

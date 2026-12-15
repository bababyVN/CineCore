use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    /// Person/entity name to seed reference faces for (optional if --blueprint is given)
    #[arg(long, default_value = "")]
    entity: String,
    /// Optional era: then | now
    #[arg(long, default_value = "")]
    era: String,
    /// Optional DirectorBlueprint JSON to auto-seed all named entities
    #[arg(long)]
    blueprint: Option<PathBuf>,
    /// Output directory (defaults to CINECORE_REFERENCE_FACES or reference_faces)
    #[arg(long, default_value = "reference_faces")]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 3)]
    max_photos: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("face_seed.py");
    if !script.is_file() {
        bail!("Missing face_seed worker: {}", script.display());
    }
    let mut cmd = std::process::Command::new(&py);
    cmd.env("PYTHONUTF8", "1")
        .arg(&script)
        .args(["--out-dir"])
        .arg(&args.out_dir)
        .args(["--max-photos", &args.max_photos.to_string()]);
    if !args.entity.trim().is_empty() {
        cmd.args(["--entity", args.entity.trim()]);
    }
    if !args.era.trim().is_empty() {
        cmd.args(["--era", args.era.trim()]);
    }
    if let Some(bp) = args.blueprint {
        cmd.args(["--blueprint"]).arg(bp);
    }
    let out = cmd
        .output()
        .with_context(|| format!("Failed to run {}", script.display()))?;
    if !out.status.success() {
        bail!(
            "face_seed.py failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    print!("{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

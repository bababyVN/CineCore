use super::*;
use anyhow::Context;
use serde_json::json;
use std::io::Write;
use std::process::Stdio;

const REFERENCE_STYLE_COMPARE: &str = include_str!("../../../../workers/reference_style_compare.py");
const STYLE_DNA: &str = include_str!("../../../../workers/style_dna.py");

#[derive(clap::Args)]
pub(super) struct Options {
    /// Local reference video used as the measurable creative target.
    #[arg(long)]
    reference: PathBuf,
    /// Candidate workprint to audit.
    #[arg(long)]
    candidate: PathBuf,
    /// JSON audit output.
    #[arg(long, visible_alias = "out-json")]
    out: PathBuf,
    #[arg(long, default_value = "medium", value_parser = ["low", "medium", "high"])]
    mode: String,
    /// Block visual regression when the candidate is a sound-only iteration.
    #[arg(long)]
    picture_lock: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let mut argv = vec![
        "--reference".to_owned(),
        args.reference.to_string_lossy().into_owned(),
        "--candidate".to_owned(),
        args.candidate.to_string_lossy().into_owned(),
        "--out".to_owned(),
        args.out.to_string_lossy().into_owned(),
        "--mode".to_owned(),
        args.mode.clone(),
    ];
    if args.picture_lock {
        argv.push("--picture-lock".to_owned());
    }
    // Keep Studio, portable MCP and checkout CLI on the exact same worker build.
    let output = {
        let mut child = std::process::Command::new(&py)
            .env("PYTHONUTF8", "1")
            .args(["-I", "-B", "-X", "utf8", "-"])
            .args(argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to start the embedded reference compare worker")?;
        {
            let input = child.stdin.as_mut().context("Missing worker input")?;
            writeln!(input, "import types, sys")?;
            writeln!(input, "m = sys.modules['style_dna'] = types.ModuleType('style_dna')")?;
            writeln!(input, "exec(compile({}, 'style_dna', 'exec'), m.__dict__)", json!(STYLE_DNA))?;
            writeln!(input, "exec(compile({}, 'reference_style_compare', 'exec'))", json!(REFERENCE_STYLE_COMPARE))?;
        }
        child.wait_with_output()?
    };
    if !output.status.success() {
        bail!(
            "reference_style_compare.py failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!("{}", String::from_utf8_lossy(&output.stdout).trim());
    Ok(())
}

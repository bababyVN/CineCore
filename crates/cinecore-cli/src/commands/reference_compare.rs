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
}

pub(super) fn run(args: Options) -> Result<()> {
    let py = python_gpu_exe();
    let script = worker_script_path().with_file_name("reference_style_compare.py");
    let argv = [
        "--reference",
        &args.reference.to_string_lossy(),
        "--candidate",
        &args.candidate.to_string_lossy(),
        "--out",
        &args.out.to_string_lossy(),
        "--mode",
        &args.mode,
    ];
    let output = if script.is_file() {
        std::process::Command::new(&py)
            .env("PYTHONUTF8", "1")
            .arg(&script)
            .args(argv)
            .output()
            .with_context(|| format!("Failed to run {}", script.display()))?
    } else {
        // Installed Studio skills intentionally contain one executable and no
        // checkout workers. Keep the audit available by executing the signed,
        // embedded worker and its one stdlib-only dependency from stdin.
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
            let source = REFERENCE_STYLE_COMPARE
                .replace("from __future__ import annotations\r\n", "")
                .replace("from __future__ import annotations\n", "");
            input.write_all(source.as_bytes())?;
        }
        child.wait_with_output()?
    };
    if !output.status.success() {
        bail!(
            "reference_style_compare.py failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!(
        "Reference compare -> {} ({})",
        args.out.display(),
        String::from_utf8_lossy(&output.stdout).trim()
    );
    Ok(())
}

//! Explicit, local entry points. Never install packages or switch to an external model here.
use super::*;
use anyhow::{ensure, Context};
use serde_json::json;

pub(super) fn worker(name: &str) -> Result<Command> {
    let script = cinecore_ir::workers_dir().join(name);
    ensure!(
        script.is_file(),
        "Missing {}. Set CINECORE_HOME to your CineCore installation.",
        script.display()
    );
    let mut cmd = Command::new(python_gpu_exe());
    cmd.arg(script)
        .env("PYTHONUTF8", "1")
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .env("CINECORE_ALLOW_CLOUD_AI", "0")
        .env_remove("GEMINI_API_KEY")
        .env_remove("OPENAI_API_KEY");
    Ok(cmd)
}

fn finish(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().context(
        "Could not start the Studio worker. Check CINECORE_PYTHON and installation paths.",
    )?;
    ensure!(status.success(), "Studio worker exited with {status}");
    Ok(())
}

fn finish_json(cmd: &mut Command) -> Result<()> {
    let output = cmd.output().context(
        "Could not start the Studio worker. Check CINECORE_PYTHON and installation paths.",
    )?;
    ensure!(
        output.status.success(),
        "Studio worker exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        print!("{stdout}");
    }
    Ok(())
}

fn find(tool: &str) -> Option<PathBuf> {
    let exe = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&exe))
        .find(|p| p.is_file())
}
pub(super) fn doctor() -> Result<()> {
    let root = cinecore_ir::install_root();
    let py = python_gpu_exe();
    let has_py = py.is_file() || find(&py.to_string_lossy()).is_some();
    let node = find("node");
    let has_mcp = root.join("mcp/cinecore-mcp.mjs").is_file() && node.is_some();
    let tools = ["ffmpeg", "ffprobe", "yt-dlp", "ollama", "node", "cargo"]
        .into_iter()
        .map(|t| (t, find(t)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let components = [
        "studio_research.py",
        "voice_omni.py",
        "model_policy.py",
        "voice_f5.py",
        "align_voice.py",
        "deep_analyze.py",
        "media_extractor.py",
    ]
    .into_iter()
    .map(|w| (w, cinecore_ir::workers_dir().join(w).is_file()))
    .collect::<std::collections::BTreeMap<_, _>>();
    println!(
        "{}",
        json!({"version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,
        "architecture":std::env::consts::ARCH,"home":root,"cli":std::env::current_exe()?,
        "metadata":true,"mcp_files_and_node":has_mcp,"python":py,"python_found":has_py,"workers":components,
        "tools":tools,"studio_cloud_ai":false,"inference_checked":false,
        "note":"File discovery only. Python package, GPU, codec, rights and media quality checks are separate."})
    );
    Ok(())
}

#[derive(clap::Args)]
pub(super) struct Index {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    catalog: PathBuf,
}

/// Build the shared local evidence index for video, audio and images.
#[derive(clap::Args)]
pub(super) struct MediaIndex {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn media_index(args: MediaIndex) -> Result<()> {
    finish(
        worker("media_extractor.py")?
            .arg(args.input)
            .arg("--out")
            .arg(args.out),
    )
}

/// Route a completed Studio report to the cheapest safe editorial modes.
#[derive(clap::Args)]
pub(super) struct Route {
    #[arg(long)]
    report: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, default_value = "high", value_parser = ["high", "xhigh", "max"])]
    escalation_mode: String,
    #[arg(long, default_value_t = 0.2)]
    high_fraction: f64,
    #[arg(long, default_value_t = 0.4)]
    low_fraction: f64,
}

pub(super) fn route(args: Route) -> Result<()> {
    let mut cmd = worker("adaptive_routing.py")?;
    cmd
        .arg(&args.report)
        .arg("--escalation-mode")
        .arg(&args.escalation_mode)
        .arg("--high-fraction")
        .arg(args.high_fraction.to_string())
        .arg("--low-fraction")
        .arg(args.low_fraction.to_string());
    if let Some(out) = args.out {
        cmd.arg("--out").arg(out);
    }
    finish_json(&mut cmd)
}

pub(super) fn index(args: Index) -> Result<()> {
    finish(
        worker("studio_research.py")?
            .arg("index")
            .arg("--input")
            .arg(args.input)
            .arg("--catalog")
            .arg(args.catalog),
    )
}

#[derive(clap::Args)]
pub(super) struct Discover {
    /// Reviewed research.json, optionally reduced to just the approved queries.
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, required_unless_present = "online")]
    catalog: Option<PathBuf>,
    /// Send the reviewed query text to public metadata services. Never downloads media.
    #[arg(long)]
    online: bool,
    #[arg(long, default_value = "vi")]
    language: String,
    #[arg(long, default_value_t = 12)]
    max_requests: u32,
    #[arg(long, default_value_t = 0)]
    offset: u32,
    #[arg(long, default_value_t = 32)]
    batch: u32,
    #[arg(long, default_value_t = 8)]
    limit: u32,
}
pub(super) fn discover(args: Discover) -> Result<()> {
    let mut cmd = worker("studio_research.py")?;
    cmd.arg("search")
        .arg("--plan")
        .arg(args.plan)
        .arg("--out")
        .arg(args.out)
        .arg("--language")
        .arg(args.language)
        .arg("--max-requests")
        .arg(args.max_requests.to_string())
        .arg("--offset")
        .arg(args.offset.to_string())
        .arg("--batch")
        .arg(args.batch.to_string())
        .arg("--limit")
        .arg(args.limit.to_string());
    if let Some(path) = args.catalog {
        cmd.arg("--catalog").arg(path);
    }
    if args.online {
        cmd.arg("--online");
    }
    finish(&mut cmd)
}

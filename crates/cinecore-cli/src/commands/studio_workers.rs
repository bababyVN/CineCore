//! Explicit, local entry points. Never install packages or switch to an external model here.
use super::*;
use anyhow::{ensure, Context};
use serde_json::json;

use std::io::Write;
use std::process::Stdio;

// Studio is distributable as one executable. The Python interpreter runs
// only embedded, build-time modules, never a worker from a movie folder.
// -I ignores PYTHONPATH, user site and cwd. No temporary source is extracted.
const RESEARCH: &str = include_str!("../../../../workers/studio_research.py");
const EXTRACTOR: &str = include_str!("../../../../workers/media_extractor.py");
const ACQUIRE: &str = include_str!("../../../../workers/studio_acquire.py");
const FIND: &str = include_str!("../../../../workers/studio_find.py");
const VOICE: &str = include_str!("../../../../workers/studio_voice.py");
const ROUTING: &str = include_str!("../../../../workers/adaptive_routing.py");
const REEL: &str = include_str!("../../../../workers/studio_reel.py");
const SOURCE_REUSE_POLICY: &str = include_str!("../../../../workers/source_reuse_policy.py");
const AUDIO_STRATEGY: &str = include_str!("../../../../workers/audio_strategy.py");
const FACTORY_INTAKE: &str = include_str!("../../../../workers/factory_intake.py");
const PRODUCTION_MIX: &str = include_str!("../../../../workers/production_mix.py");
const SOUND_EDITORIAL: &str = include_str!("../../../../workers/sound_editorial.py");
const SOUND_CRITIC: &str = include_str!("../../../../workers/sound_critic.py");
const SOUND_REEL_BRIDGE: &str = include_str!("../../../../workers/sound_reel_bridge.py");
const CINEMATIC_SCORE: &str = include_str!("../../../../workers/cinematic_score.py");
const QUALITY_LOOP: &str = include_str!("../../../../workers/quality_loop.py");
const AUDIO_REVIEW_PACKET: &str = include_str!("../../../../workers/audio_review_packet.py");
const CREATIVE_LAYERS: &str = include_str!("../../../../workers/creative_layers.py");

fn worker() -> Command {
    let mut cmd = Command::new(python_gpu_exe());
    cmd.args(["-I", "-B", "-X", "utf8", "-"])
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .env("CINECORE_ALLOW_CLOUD_AI", "0")
        .env_remove("GEMINI_API_KEY")
        .env_remove("OPENAI_API_KEY");
    cmd
}

fn finish(cmd: &mut Command, source: &'static str, with_imports: bool) -> Result<()> {
    let mut child = cmd.stdin(Stdio::piped()).spawn().context(
        "Studio metadata needs Python 3.10+. Install it or set CINECORE_PYTHON to the interpreter.",
    )?;
    let mut write = || -> Result<()> {
        let mut input = child.stdin.take().context("Missing worker input")?;
        if with_imports {
            writeln!(input, "import types, sys")?;
            for (name, module) in [
                ("studio_research", RESEARCH),
                ("media_extractor", EXTRACTOR),
            ] {
                writeln!(
                    input,
                    "m = sys.modules['{name}'] = types.ModuleType('{name}')"
                )?;
                writeln!(
                    input,
                    "exec(compile({}, '{name}', 'exec'), m.__dict__)",
                    serde_json::to_string(module)?
                )?;
            }
            // The acquisition module has a future import, so compile it in
            // its own unit after loading its two packaged dependencies.
            writeln!(
                input,
                "exec(compile({}, 'studio_worker', 'exec'))",
                serde_json::to_string(source)?
            )?;
        } else {
            input.write_all(source.as_bytes())?;
        }
        Ok(())
    };
    let sent = write();
    let status = child.wait()?;
    sent.context("Could not start the embedded Studio worker. Check the Python interpreter.")?;
    ensure!(status.success(), "Studio worker exited with {status}");
    Ok(())
}

fn finish_quality(cmd: &mut Command) -> Result<()> {
    let mut child = cmd.stdin(Stdio::piped()).spawn().context(
        "Studio quality loop needs Python 3.10+. Install it or set CINECORE_PYTHON to the interpreter.",
    )?;
    let mut input = child.stdin.take().context("Missing worker input")?;
    writeln!(input, "import types, sys")?;
    for (name, module) in [("production_mix", PRODUCTION_MIX), ("sound_critic", SOUND_CRITIC)] {
        writeln!(input, "m = sys.modules['{name}'] = types.ModuleType('{name}')")?;
        writeln!(input, "exec(compile({}, '{name}', 'exec'), m.__dict__)", serde_json::to_string(module)?)?;
    }
    // The worker has already been bootstrapped with its two embedded imports,
    // so its future-import line would no longer be the first statement.
    let source = QUALITY_LOOP
        .replace("from __future__ import annotations\r\n", "")
        .replace("from __future__ import annotations\n", "");
    input.write_all(source.as_bytes())?;
    drop(input);
    let status = child.wait()?;
    ensure!(status.success(), "Studio quality loop exited with {status}");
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
    // Use the same isolated environment as the packaged workers. PATH alone
    // can point at a Windows Store alias or a different Python installation.
    let runtime = Command::new(&py)
        .args(["-I", "-B", "-X", "utf8", "-c", r#"import sys,json,importlib.util
ok = sys.version_info >= (3, 11)
try:
    import cv2,numpy
    vision = True
except (ImportError, OSError):
    vision = False
print(json.dumps(dict(executable=sys.executable,version=sys.version.split()[0],supported=ok,vision=vision,
    yt_dlp=importlib.util.find_spec("yt_dlp") is not None,
    kokoro=importlib.util.find_spec("kokoro_onnx") is not None,
    frame_search=all(importlib.util.find_spec(name) is not None for name in ("torch", "transformers", "PIL")))))"#])
        .output().ok().filter(|p| p.status.success())
        .and_then(|p| serde_json::from_slice::<serde_json::Value>(&p.stdout).ok())
        .unwrap_or_default();
    let metadata_ready = runtime["supported"] == true;
    let node = find("node");
    let has_mcp = node.is_some();
    let tools = ["ffmpeg", "ffprobe", "yt-dlp", "ollama", "node", "cargo"]
        .into_iter()
        .map(|t| (t, find(t)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let components = [
        "studio_research.py",
        "studio_acquire.py",
        "studio_find.py",
        "studio_voice.py",
        "voice_omni.py",
        "model_policy.py",
        "voice_f5.py",
        "align_voice.py",
        "deep_analyze.py",
        "media_extractor.py",
    ]
    .into_iter()
    .map(|w| {
        (
            w,
            matches!(
                w,
                "studio_acquire.py" | "studio_research.py" | "media_extractor.py" | "studio_find.py" | "studio_voice.py"
            ) || cinecore_ir::workers_dir().join(w).is_file(),
        )
    })
    .collect::<std::collections::BTreeMap<_, _>>();
    println!(
        "{}",
        json!({"version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,
        "architecture":std::env::consts::ARCH,"home":root,"cli":std::env::current_exe()?,
        "metadata":true,"mcp_files_and_node":has_mcp,"runtime":runtime,
        "readiness":{"discovery":metadata_ready,"web_checked":false,
            "reference_compare":metadata_ready && runtime["vision"] == true &&
                tools["ffmpeg"].is_some() && tools["ffprobe"].is_some()},
        "studio":{"embedded_workers":true,"source_checkout_required":false,
             "guide":"studio-guide","start":"studio-start","mcp":"studio-mcp",
             "installed_skill":super::skill::installed_root().is_some(),
             "search":{"sweep":true,"resume":true,"online_by_default":false},
             "can_plan_without_python":true,"chapter_map":true,"minute_map":true},
        "python":py,"python_found":has_py,"workers":components,
        "model_cache":std::env::var_os("HF_HOME").map(PathBuf::from),
        "sfx_manifest":std::env::var_os("CINECORE_SFX_MANIFEST").map(PathBuf::from),
        "tools":tools,"studio_cloud_ai":false,"inference_checked":false,
        "note":"Local interpreter and package probe only. Network access, provider results, GPU, codecs, rights and media quality require separate checks."})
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

#[derive(clap::Args)]
pub(super) struct Find {
    /// Local video or authorized video directory.
    #[arg(long)]
    input: PathBuf,
    /// Match authorized local copies against the acquisition receipt by file digest and beat.
    #[arg(long)]
    receipt: Option<PathBuf>,
    /// JSON array with beat, kind=video and a visual description in text.
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value = "high", value_parser = ["low", "medium", "high"])]
    mode: String,
    /// Inspect another page of local matches without re-embedding the video.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1000))]
    candidate_offset: u32,
}

pub(super) fn find_frames(args: Find) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--input").arg(args.input).arg("--plan").arg(args.plan)
        .arg("--out-dir").arg(args.out_dir).arg("--mode").arg(args.mode)
        .arg("--candidate-offset").arg(args.candidate_offset.to_string());
    if let Some(receipt) = args.receipt {
        cmd.arg("--receipt").arg(receipt);
    }
    finish(&mut cmd, FIND, true)
}

/// Render a frame-accurate local workprint from an agent-authored reel plan.
#[derive(clap::Args)]
pub(super) struct Reel {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value = "high", value_parser = ["low", "medium", "high"])]
    mode: String,
    #[arg(long)]
    cache: bool,
}

pub(super) fn reel(args: Reel) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--plan")
        .arg(args.plan)
        .arg("--out-dir")
        .arg(args.out_dir)
        .arg("--mode")
        .arg(args.mode);
    if args.cache {
        cmd.arg("--cache");
    }
    finish_reel(&mut cmd)
}

fn finish_reel(cmd: &mut Command) -> Result<()> {
    let mut child = cmd.stdin(Stdio::piped()).spawn().context(
        "Studio reel needs Python 3.10+. Install it or set CINECORE_PYTHON to the interpreter.",
    )?;
    let mut input = child.stdin.take().context("Missing worker input")?;
    writeln!(input, "import types, sys")?;
    writeln!(input, "m = sys.modules['source_reuse_policy'] = types.ModuleType('source_reuse_policy')")?;
    writeln!(input, "exec(compile({}, 'source_reuse_policy', 'exec'), m.__dict__)", serde_json::to_string(SOURCE_REUSE_POLICY)?)?;
    writeln!(input, "exec(compile({}, 'studio_reel', 'exec'))", serde_json::to_string(REEL)?)?;
    drop(input);
    let status = child.wait()?;
    ensure!(status.success(), "Studio reel worker exited with {status}");
    Ok(())
}

pub(super) fn media_index(args: MediaIndex) -> Result<()> {
    finish(
        worker().arg(args.input).arg("--out").arg(args.out),
        EXTRACTOR,
        false,
    )
}

/// Recommend source_control, txt_independent or an explicitly reviewed hybrid audio path.
#[derive(clap::Args)]
pub(super) struct AudioStrategy {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn audio_strategy(args: AudioStrategy) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--input").arg(args.input).arg("--out").arg(args.out);
    finish(&mut cmd, AUDIO_STRATEGY, false)
}

/// Create the compact intake route for an idea, script, song, footage file or media folder.
#[derive(clap::Args)]
pub(super) struct FactoryIntake {
    #[arg(long, conflicts_with = "idea")]
    input: Option<PathBuf>,
    #[arg(long, conflicts_with = "input")]
    idea: Option<String>,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value = "high", value_parser = ["low", "medium", "high"])]
    mode: String,
    #[arg(long)]
    title: Option<String>,
}

pub(super) fn factory_intake(args: FactoryIntake) -> Result<()> {
    ensure!(args.input.is_some() || args.idea.as_ref().is_some_and(|s| !s.trim().is_empty()),
        "Provide --input or --idea");
    let mut cmd = worker();
    cmd.arg("--out").arg(args.out).arg("--mode").arg(args.mode);
    if let Some(input) = args.input { cmd.arg("--input").arg(input); }
    if let Some(idea) = args.idea { cmd.arg(format!("--idea={idea}")); }
    if let Some(title) = args.title { cmd.arg(format!("--title={title}")); }
    finish(&mut cmd, FACTORY_INTAKE, false)
}

#[derive(clap::Args)]
pub(super) struct Voice {
    /// One English thought per line in UTF-8 text. A blank line adds a pause.
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value = "am_fenrir")]
    voice: String,
    #[arg(long, default_value_t = 1.)]
    speed: f32,
}

pub(super) fn voice(args: Voice) -> Result<()> {
    finish(worker().arg("--input").arg(args.input).arg("--out-dir").arg(args.out_dir)
        .arg(format!("--voice={}", args.voice)).arg("--speed").arg(args.speed.to_string()), VOICE, false)
}

/// Render explicit voice, music, SFX and room-tone layers into a dialogue-first master.
#[derive(clap::Args)]
pub(super) struct ProductionMix {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn production_mix(args: ProductionMix) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--plan").arg(args.plan).arg("--out").arg(args.out);
    finish(&mut cmd, PRODUCTION_MIX, false)
}

/// Render a portable phrase-based score from reviewed local samples or its bounded fallback.
#[derive(clap::Args)]
pub(super) struct CinematicScore {
    #[arg(long)]
    plan: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    duration: f64,
    #[arg(long, default_value = "neutral")]
    mood: String,
    #[arg(long)]
    sample_dir: Option<PathBuf>,
    #[arg(long)]
    manifest: Option<PathBuf>,
}

pub(super) fn cinematic_score(args: CinematicScore) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--out").arg(args.out).arg("--duration").arg(args.duration.to_string()).arg("--mood").arg(args.mood);
    if let Some(path) = args.sample_dir { cmd.arg("--sample-dir").arg(path); }
    if let Some(path) = args.plan { cmd.arg("--plan").arg(path); }
    if let Some(path) = args.manifest { cmd.arg("--manifest").arg(path); }
    finish(&mut cmd, CINEMATIC_SCORE, false)
}

/// Audit a rendered master for duration, peak, silence, finite samples and mono safety.
#[derive(clap::Args)]
pub(super) struct AudioAudit {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn audio_audit(args: AudioAudit) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--audit").arg(args.input).arg("--out").arg(args.out);
    finish(&mut cmd, PRODUCTION_MIX, false)
}

/// Spot dialogue, score, ambience and action-locked SFX from a beat map.
#[derive(clap::Args)]
pub(super) struct SoundEditorial {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn sound_editorial(args: SoundEditorial) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--input").arg(args.input).arg("--out").arg(args.out);
    finish(&mut cmd, SOUND_EDITORIAL, false)
}

/// Score a rendered master against the editorial spotting plan.
#[derive(clap::Args)]
pub(super) struct SoundCritic {
    #[arg(long)]
    bed: Option<PathBuf>,
    #[arg(long)]
    mix_report: Option<PathBuf>,
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn sound_critic(args: SoundCritic) -> Result<()> {
    let mut cmd = worker();
    if let Some(path) = args.bed {
        cmd.arg("--bed").arg(path);
    }
    if let Some(path) = args.mix_report {
        cmd.arg("--mix-report").arg(path);
    }
    cmd.arg("--input").arg(args.input).arg("--plan").arg(args.plan).arg("--out").arg(args.out);
    finish(&mut cmd, SOUND_CRITIC, false)
}

/// Bind selected reel trims to local production sound candidates.
#[derive(clap::Args)]
pub(super) struct SoundReelBridge {
    #[arg(long)]
    audition: Option<PathBuf>,
    /// Keep reviewed production texture automatically, or leave candidates for review.
    #[arg(long, default_value = "review", value_parser = ["review", "auto-safe", "auto-source-control"])]
    policy: String,
    #[arg(long, default_value = "medium", value_parser = ["low", "medium", "high"])]
    mode: String,
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    word_clock: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn sound_reel_bridge(args: SoundReelBridge) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--mode").arg(args.mode);
    cmd.arg("--policy").arg(args.policy);
    if let Some(path) = args.audition {
        cmd.arg("--audition").arg(path);
    }
    cmd.arg("--plan").arg(args.plan).arg("--out").arg(args.out);
    if let Some(path) = args.word_clock {
        cmd.arg("--word-clock").arg(path);
    }
    finish(&mut cmd, SOUND_REEL_BRIDGE, false)
}

/// Export short listenable clips and a multimodal review contract.
#[derive(clap::Args)]
pub(super) struct AudioReviewPacket {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    plan: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value = "medium", value_parser = ["low", "medium", "high"])]
    mode: String,
}

pub(super) fn audio_review_packet(args: AudioReviewPacket) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--input").arg(args.input).arg("--out").arg(args.out).arg("--mode").arg(args.mode);
    if let Some(path) = args.plan { cmd.arg("--plan").arg(path); }
    finish(&mut cmd, AUDIO_REVIEW_PACKET, false)
}

/// Validate the voice performance clock and timed text/GFX contract before rendering.
#[derive(clap::Args)]
pub(super) struct CreativeLayers {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn creative_layers(args: CreativeLayers) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--input").arg(args.input).arg("--out").arg(args.out);
    finish(&mut cmd, CREATIVE_LAYERS, false)
}

/// Re-render and self-critique an editorial mix with bounded safe policy patches.
#[derive(clap::Args)]
pub(super) struct QualityLoop {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    max_iterations: Option<u8>,
    #[arg(long, default_value_t = 96.0)]
    min_score: f64,
    #[arg(long, default_value = "medium", value_parser = ["low", "medium", "high"])]
    mode: String,
}

pub(super) fn quality_loop(args: QualityLoop) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--plan").arg(args.plan).arg("--out").arg(args.out)
        .arg("--min-score").arg(args.min_score.to_string())
        .arg("--mode").arg(args.mode);
    if let Some(iterations) = args.max_iterations {
        cmd.arg("--max-iterations").arg(iterations.to_string());
    }
    finish_quality(&mut cmd)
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
    let mut cmd = worker();
    cmd.arg(&args.report)
        .arg("--escalation-mode")
        .arg(&args.escalation_mode)
        .arg("--high-fraction")
        .arg(args.high_fraction.to_string())
        .arg("--low-fraction")
        .arg(args.low_fraction.to_string());
    if let Some(out) = args.out {
        cmd.arg("--out").arg(out);
    }
    finish(&mut cmd, ROUTING, false)
}

pub(super) fn index(args: Index) -> Result<()> {
    finish(
        worker()
            .arg("index")
            .arg("--input")
            .arg(args.input)
            .arg("--catalog")
            .arg(args.catalog),
        RESEARCH,
        false,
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
    /// Include YouTube metadata for other topics too. Film/interview terms already use it online.
    #[arg(long, requires = "online")]
    youtube: bool,
    #[arg(long, default_value = "vi")]
    language: String,
    /// Limit all attempts in this call, including gap recovery. Default sweeps start at 24 per active minute.
    #[arg(long, value_parser = clap::value_parser!(u32).range(0..=5000))]
    max_requests: Option<u32>,
    #[arg(long, default_value_t = 0)]
    offset: u32,
    /// Set a batch size explicitly. Timed video jobs otherwise sweep the whole list.
    #[arg(long)]
    batch: Option<u32>,
    #[arg(long, default_value_t = 8)]
    limit: u32,
    /// Target 500 distinct candidate URLs per finished minute.
    #[arg(long)]
    duration_minutes: Option<f64>,
    /// Explicit distinct candidate URL target.
    #[arg(long)]
    candidate_target: Option<u32>,
    /// Browse the next ranked video leads for each job, without repeating downloads.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1000000))]
    candidate_offset: u32,
    /// Continue through every reviewed query in bounded batches.
    #[arg(long)]
    sweep: bool,
    /// Reuse identical public requests and rescore hits after a change to reviewed terms.
    #[arg(long, requires = "online")]
    resume: Option<PathBuf>,
}
pub(super) fn discover(args: Discover) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("search")
        .arg("--plan")
        .arg(args.plan)
        .arg("--out")
        .arg(args.out)
        .arg("--language")
        .arg(args.language)
        .arg("--offset")
        .arg(args.offset.to_string())
        .arg("--limit")
        .arg(args.limit.to_string());
    if let Some(batch) = args.batch {
        cmd.arg("--batch").arg(batch.to_string());
    }
    if let Some(minutes) = args.duration_minutes {
        cmd.arg("--duration-minutes").arg(minutes.to_string());
    }
    if let Some(target) = args.candidate_target {
        cmd.arg("--candidate-target").arg(target.to_string());
    }
    cmd.arg("--candidate-offset").arg(args.candidate_offset.to_string());
    if let Some(cap) = args.max_requests {
        cmd.arg("--max-requests").arg(cap.to_string());
    }
    if args.sweep {
        ensure!(args.offset == 0, "Use --sweep without --offset");
        cmd.arg("--sweep");
    }
    if let Some(previous) = args.resume {
        cmd.arg("--resume").arg(previous);
    }
    if let Some(path) = args.catalog {
        cmd.arg("--catalog").arg(path);
    }
    if args.online {
        cmd.arg("--online");
    }
    if args.youtube {
        cmd.arg("--youtube");
    }
    finish(&mut cmd, RESEARCH, false)
}

#[derive(clap::Args)]
pub(super) struct Acquire {
    /// Authorized video folder. Files are registered in place. Never combined with web access.
    #[arg(long, required_unless_present = "online", conflicts_with = "online")]
    local_dir: Option<PathBuf>,
    /// Output from studio-discover. With --local-dir, bind picks to relative files without a transfer.
    #[arg(long, requires = "picks")]
    discovery: Option<PathBuf>,
    /// JSON array of individually cleared picks with id, origin and reviewed rights.
    #[arg(long, requires = "discovery")]
    picks: Option<PathBuf>,
    /// Allow HTTPS to supported provider endpoints for the approved picks only.
    #[arg(long, requires_all = ["discovery", "picks"])]
    online: bool,
    /// New batch directory under the project. Never replaces an existing directory.
    #[arg(long)]
    out_dir: PathBuf,
    /// Maximum transfer per web asset in MiB.
    #[arg(long, default_value_t = 512, value_parser = clap::value_parser!(u32).range(1..=2048))]
    max_file_mib: u32,
    /// Maximum total web transfer for this batch, including failed partial downloads.
    #[arg(long, default_value_t = 2048, value_parser = clap::value_parser!(u32).range(1..=8192))]
    max_total_mib: u32,
}

pub(super) fn acquire(args: Acquire) -> Result<()> {
    let mut cmd = worker();
    cmd.arg("--out-dir")
        .arg(args.out_dir)
        .arg("--max-file-mib")
        .arg(args.max_file_mib.to_string())
        .arg("--max-total-mib")
        .arg(args.max_total_mib.to_string());
    if let Some(path) = args.local_dir {
        cmd.arg("--local-dir").arg(path);
    }
    if args.online {
        cmd.arg("--online");
    }
    if let (Some(plan), Some(picks)) = (args.discovery, args.picks) {
        cmd.arg("--discovery")
            .arg(plan)
            .arg("--picks")
            .arg(picks);
    }
    finish(&mut cmd, ACQUIRE, true)
}

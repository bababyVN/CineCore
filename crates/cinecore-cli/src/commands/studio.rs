//! Studio planning/verification must stay independent of Python, codecs, network and model caches.
use super::*;
use anyhow::{ensure, Context};
use cinecore_studio::{write_new, ProductionMode, Project, Release, Status, StudioBrief};
use serde_json::json;
use std::fs;

#[derive(clap::Args)]
pub(super) struct Init {
    /// Folder with blueprint.json. Or supply --srt for a new project.
    #[arg(long)]
    pub(super) project_dir: PathBuf,
    #[arg(long)]
    pub(super) genre: String,
    /// Editorial effort for new projects. High is the default. XHigh and Max
    /// always keep a final agent/user review gate.
    #[arg(long, default_value = "high")]
    pub(super) mode: String,
    /// Required footage share of the full picture clock. Use 0 only for an agreed static style.
    #[arg(long, default_value_t = 80, value_parser = clap::value_parser!(u8).range(0..=100))]
    pub(super) min_video_percent: u8,
    /// Approved creative intent. No automatic script rewrite.
    #[arg(long)]
    pub(super) intent: String,
    #[arg(long)]
    pub(super) srt: Option<PathBuf>,
    #[arg(long)]
    pub(super) title: Option<String>,
    /// Relative to project-dir. Only records a reference.
    #[arg(long)]
    pub(super) voice: Option<String>,
    /// Opt in to still images. The default for script-first projects is video-only.
    #[arg(long)]
    pub(super) allow_photos: bool,
}

#[derive(clap::Args)]
pub(super) struct Plan {
    #[arg(long)]
    pub(super) project_dir: PathBuf,
    /// Fresh output directory. Defaults to a new revision under studio-plans.
    #[arg(long)]
    pub(super) out_dir: Option<PathBuf>,
    /// Continue the unchanged research schedule at next_query_offset. Does not change the edit.
    #[arg(long, default_value_t = 0)]
    pub(super) query_offset: usize,
    /// Exit nonzero after preserving the handoff if any beat still needs work.
    #[arg(long)]
    pub(super) strict: bool,
}
#[derive(clap::Args)]
pub(super) struct Check {
    #[arg(long)]
    project_dir: PathBuf,
    /// Detect stale plans and edited picks in an earlier solved.json.
    #[arg(long)]
    solved: Option<PathBuf>,
    /// Include the complete local decision record instead of a brief summary.
    #[arg(long)]
    full: bool,
    /// Print only the decision for this beat.
    #[arg(long, conflicts_with = "full")]
    beat: Option<usize>,
    /// Read a minute of script, visual choices and comparison gaps in context (1-based).
    #[arg(long, conflicts_with_all = ["full", "beat"])]
    minute: Option<usize>,
}
#[derive(clap::Args)]
pub(super) struct Export {
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long)]
    drafts_root: Option<PathBuf>,
    /// Explicitly add the new draft to the chosen CapCut library.
    #[arg(long)]
    register_in_capcut: bool,
}
pub(super) fn profiles() -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(&cinecore_studio::profiles())?
    );
    Ok(())
}

pub(super) fn init(args: Init) -> Result<()> {
    println!("{}", initialize(args)?);
    Ok(())
}

pub(super) fn initialize(args: Init) -> Result<serde_json::Value> {
    let root = &args.project_dir;
    ensure!(
        !args.intent.trim().is_empty(),
        "Describe the agreed style and audience"
    );
    ensure!(
        cinecore_studio::profiles().contains_key(&args.genre),
        "Unknown starter genre. Use studio-genres or add a custom profile after initialization."
    );
    let mode: ProductionMode = args.mode.parse().map_err(anyhow::Error::msg)?;
    let path = root.join("blueprint.json");
    let studio = root.join("studio.json");
    ensure!(!studio.exists(), "Existing studio.json preserved");
    let bp = if let Some(srt) = args.srt {
        ensure!(
            !path.exists(),
            "A blueprint already exists. Omit --srt to attach Studio."
        );
        let name = root
            .file_name()
            .and_then(|s| s.to_str())
            .context("Choose a project folder with a name")?;
        let style = serde_json::from_value(json!({"name":"studio","narration_media":"auto"}))?;
        let mut bp = compile_blueprint_from_srt(
            name,
            args.title.as_deref().unwrap_or(name),
            &srt,
            args.voice.as_deref().unwrap_or_default(),
            "",
            &style,
        )?;
        bp.srt_path.clear();
        fs::create_dir_all(root)?;
        write_new(&path, &bp)?;
        bp
    } else {
        ensure!(
            args.voice.is_none() && args.title.is_none(),
            "Set voice_path and video_title in your existing blueprint"
        );
        DirectorBlueprint::load(&path)?
    };
    let id = uuid::Uuid::new_v4().to_string();
    let mut b = StudioBrief::new(&bp, id.clone(), args.genre);
    b.mode = mode;
    b.footage.min_video_percent = args.min_video_percent;
    b.no_photos = !args.allow_photos;
    b.max_queries = mode.policy().max_web_queries;
    b.intent = args.intent;
    write_new(&studio, &b)?;
    Ok(
        json!({"project_id":id,"studio":studio,"beats":b.beats.len(),
        "footage":b.footage,"next":"studio-plan"}),
    )
}

pub(super) fn plan(args: Plan) -> Result<()> {
    let project = Project::open(&args.project_dir)?;
    let result = project.plan_at(args.query_offset)?;
    let folder = project.write_plan(&result, args.out_dir.as_deref())?;
    let mut summary = result.report.summary();
    summary["folder"] = json!(folder.to_string_lossy().trim_start_matches(r"\\?\"));
    summary["read_first"] = json!(["summary.json", "chapter-plan.json", "source-budget.json"]);
    summary["next_guide_topic"] = json!(if result.report.status == Status::Pass {
        "delivery"
    } else if result.report.search_window.total_video_jobs > 0 {
        "search"
    } else {
        "evidence"
    });
    println!("{summary}");
    ensure!(
        !args.strict || result.report.status == Status::Pass,
        "Studio plan needs attention"
    );
    Ok(())
}
pub(super) fn check(args: Check) -> Result<()> {
    let project = Project::open(&args.project_dir)?;
    let result = project.check(args.solved.as_deref())?;
    let report = &result.report;
    if args.full {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else if let Some(minute) = args.minute {
        println!("{}", report.minute_brief(minute)?);
    } else if let Some(id) = args.beat {
        let row = report
            .decisions
            .iter()
            .find(|d| d.beat == id)
            .context("Unknown beat")?;
        println!(
            "{}",
            json!({"status":report.status,"global_issues":report.global_issues,"beat":row})
        );
    } else {
        println!("{}", report.summary());
    }
    ensure!(report.status == Status::Pass, "Release gate closed");
    Ok(())
}
pub(super) fn export(args: Export) -> Result<()> {
    let release = Release::authorize(&args.project_dir, &args.solved)?;
    let result = cinecore_export::studio::export(
        &release,
        &args.out_dir,
        args.drafts_root.as_deref(),
        args.register_in_capcut,
    )?;
    println!(
        "{}",
        json!({"draft":result.draft_dir,"revision":release.report().revision,"output":args.out_dir})
    );
    Ok(())
}

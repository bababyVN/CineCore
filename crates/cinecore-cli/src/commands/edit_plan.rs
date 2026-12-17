//! Metadata-only planning. This command deliberately has no processing backend.
use super::*;
use cinecore_critic::editorial::EditorialPlan;

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("input").required(true).args(["blueprint","solved"])))]
pub(super) struct Options {
    /// Check the script before selection. Optionally count compatible takes in a vault.
    #[arg(long)]
    blueprint: Option<PathBuf>,
    /// Check the selected takes against the vault, including their actual in/out ranges.
    #[arg(long, requires = "vault")]
    solved: Option<PathBuf>,
    #[arg(long)]
    vault: Option<PathBuf>,
    /// Apply original source timestamps to the in-memory vault only.
    #[arg(long, requires = "vault")]
    manifest: Option<PathBuf>,
    /// Known duration of the recording, in milliseconds. No media is opened.
    #[arg(long)]
    recording_ms: Option<u64>,
    /// Create a fresh local handoff folder. Returns a short JSON summary.
    #[arg(long, conflicts_with = "out")]
    agent_dir: Option<PathBuf>,
    /// Optional discovery metadata to associate candidates with beats.
    #[arg(long, requires = "agent_dir")]
    hunt_index: Option<PathBuf>,
    /// Optional style for sound and graphics cue sheets on selected timelines.
    #[arg(long, requires_all=["solved","agent_dir"])]
    cartridge: Option<PathBuf>,
    /// Optional measured voice emphasis and pauses, read as JSON only.
    #[arg(long, requires = "cartridge")]
    prosody: Option<PathBuf>,
    /// Write JSON here. Otherwise print it to stdout.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Return an error after writing the report if any checks need attention.
    #[arg(long)]
    strict: bool,
}

pub(super) fn save_selection(
    path: &Path,
    tl: &SolvedTimeline,
    vault: &VaultStore,
) -> Result<EditorialPlan> {
    let plan = EditorialPlan::selected(tl, vault, None);
    let destination = path.with_extension("editorial.json");
    std::fs::write(&destination, serde_json::to_vec_pretty(&plan)?)?;
    Ok(plan)
}

pub(super) fn run(args: Options) -> Result<()> {
    let mut vault = args.vault.as_deref().map(VaultStore::load).transpose()?;
    if let (Some(v), Some(file)) = (vault.as_mut(), args.manifest.as_deref()) {
        v.bind_source_observations(&SourceManifest::load(file)?)?;
    }
    let bp = args
        .blueprint
        .as_deref()
        .map(DirectorBlueprint::load)
        .transpose()?;
    let tl = args
        .solved
        .as_deref()
        .map(SolvedTimeline::load)
        .transpose()?;
    let plan = match (&bp, &tl) {
        (Some(bp), None) => EditorialPlan::before_selection(bp, vault.as_ref(), args.recording_ms),
        (None, Some(tl)) => EditorialPlan::selected(
            tl,
            vault
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("--solved requires --vault"))?,
            args.recording_ms,
        ),
        _ => bail!("Supply exactly one of --blueprint or --solved"),
    };
    let summary = if let Some(dir) = args.agent_dir.as_deref() {
        let index = args
            .hunt_index
            .as_deref()
            .map(UniversalHuntIndex::load)
            .transpose()?;
        let style = args
            .cartridge
            .as_deref()
            .map(CartridgeSpec::load)
            .transpose()?;
        let prosody = args
            .prosody
            .as_deref()
            .map(VoiceProsodyProfile::load)
            .transpose()?;
        if let (Some(p), Some(t)) = (&prosody, &tl) {
            anyhow::ensure!(
                p.duration_ms.abs_diff(plan.duration_ms) <= 50
                    && (p.voice_path.is_empty() || p.voice_path == t.voice_path),
                "Prosody does not match timeline duration or voice path"
            );
        }
        Some(agent_folder::create(
            dir,
            &plan,
            bp.as_ref(),
            tl.as_ref(),
            vault.as_ref(),
            index.as_ref(),
            style.as_ref(),
            prosody.as_ref(),
        )?)
    } else {
        None
    };
    let json = if let Some(s) = summary {
        serde_json::to_string(&s)?
    } else {
        serde_json::to_string_pretty(&plan)?
    };
    if let Some(out) = args.out.as_ref() {
        for input in [&args.blueprint, &args.solved, &args.vault, &args.manifest]
            .into_iter()
            .flatten()
        {
            anyhow::ensure!(
                input != out && (!out.exists() || out.canonicalize()? != input.canonicalize()?),
                "Output must be distinct from input"
            );
        }
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, json)?;
        println!(
            "Editorial {} | blocked {:?} | review {:?} -> {}",
            plan.status,
            plan.blocked_beats,
            plan.review_beats,
            out.display()
        );
    } else {
        println!("{json}");
    }
    if args.strict && (plan.blocked() || !plan.review_beats.is_empty()) {
        bail!("Editorial plan requires attention");
    }
    Ok(())
}

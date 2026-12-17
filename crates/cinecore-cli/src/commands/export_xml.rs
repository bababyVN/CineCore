use super::*;
use cinecore_export::{export_fcp7_xml, export_otio_json};

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    /// Output FCP7 XMEML path (DaVinci Resolve / Adobe Premiere Pro)
    #[arg(long)]
    out_xml: Option<PathBuf>,
    /// Output OpenTimelineIO (.otio) JSON path
    #[arg(long)]
    out_otio: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {

    cinecore_studio::guard_legacy(&args.solved)?;
    let tl = SolvedTimeline::load(&args.solved)?;
    anyhow::ensure!(tl.studio.is_none(),"Use studio-export for this timeline");
    let vs = VaultStore::load(&args.vault)?;
    let gp = args
        .gfx_plan
        .as_ref()
        .filter(|p| p.is_file())
        .map(|p| MotionGfxPlan::load(p))
        .transpose()?;

    let base_dir = args.solved.parent().unwrap_or(Path::new("."));
    let xml_p = args
        .out_xml
        .unwrap_or_else(|| base_dir.join("timeline.xml"));
    let otio_p = args
        .out_otio
        .unwrap_or_else(|| base_dir.join("timeline.otio"));

    if let Some(draft) =
        super::preview::matching_export(&args.solved, &args.vault, args.gfx_plan.as_deref())
    {
        cinecore_export::xml_export::export_interchange_from_draft(&tl, &draft, &xml_p, &otio_p)?;
        println!("Using media and timing from {}", draft.display());
    } else {
        eprintln!("No matching draft. Exporting the base edit without rendered audio stems.");
        export_fcp7_xml(&tl, &vs, gp.as_ref(), &xml_p)?;
        export_otio_json(&tl, &vs, gp.as_ref(), &otio_p)?;
    }
    println!(
        "Exported Resolve/Premiere XML -> {} | OTIO -> {}",
        xml_p.display(),
        otio_p.display()
    );
    Ok(())
}

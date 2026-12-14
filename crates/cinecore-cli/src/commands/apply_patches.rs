use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    patches: PathBuf,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    solved: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long)]
    vault: Option<PathBuf>,
    #[arg(long)]
    out_blueprint: Option<PathBuf>,
    #[arg(long)]
    out_solved: Option<PathBuf>,
    #[arg(long)]
    out_gfx_plan: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        patches,
        blueprint,
        solved,
        gfx_plan,
        vault,
        out_blueprint,
        out_solved,
        out_gfx_plan,
    } = args;
    let raw = std::fs::read_to_string(&patches)?;
    let ops: Vec<CriticPatchOp> = parse_critic_patches(&raw)?;
    let mut bp_opt = blueprint
        .as_ref()
        .map(|p| DirectorBlueprint::load(p))
        .transpose()?;
    let mut tl_opt = solved
        .as_ref()
        .map(|p| SolvedTimeline::load(p))
        .transpose()?;
    let mut gp_opt = gfx_plan
        .as_ref()
        .map(|p| MotionGfxPlan::load(p))
        .transpose()?;
    let vs_opt = vault.as_ref().map(|p| VaultStore::load(p)).transpose()?;

    let report = apply_critic_patches(
        &ops,
        bp_opt.as_mut(),
        tl_opt.as_mut(),
        gp_opt.as_mut(),
        vs_opt.as_ref(),
    );

    if let (Some(bp), Some(src_p)) = (bp_opt.as_ref(), blueprint.as_ref()) {
        let dst = out_blueprint.as_ref().unwrap_or(src_p);
        bp.save(dst)?;
    }
    if let (Some(tl), Some(src_p)) = (tl_opt.as_ref(), solved.as_ref()) {
        let dst = out_solved.as_ref().unwrap_or(src_p);
        tl.save(dst)?;
    }
    if let (Some(gp), Some(src_p)) = (gp_opt.as_ref(), gfx_plan.as_ref()) {
        let dst = out_gfx_plan.as_ref().unwrap_or(src_p);
        gp.save(dst)?;
    }
    println!(
        "ApplyPatches Complete | total={} applied={} skipped={}",
        report.total_ops, report.applied, report.skipped
    );
    for note in &report.notes {
        println!("  - {note}");
    }
    Ok(())
}

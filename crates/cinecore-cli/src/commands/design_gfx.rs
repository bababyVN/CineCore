use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    cartridge: Option<PathBuf>,
    #[arg(long)]
    plugin: Option<String>,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    prosody: Option<PathBuf>,
    #[arg(long)]
    hunt_index: Option<PathBuf>,
    #[arg(long)]
    render: bool,
    #[arg(long, default_value = "gfx_assets")]
    render_dir: PathBuf,
    #[arg(long, default_value_t = 8)]
    max_render: usize,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        prosody,
        hunt_index,
        render,
        render_dir,
        max_render,
        out,
    } = args;
    let tl = SolvedTimeline::load(&solved)?;
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
    let prof = match prosody {
        Some(p) => Some(VoiceProsodyProfile::load(&p)?),
        None => None,
    };
    let hunt = match hunt_index {
        Some(p) => Some(UniversalHuntIndex::load(&p)?),
        None => None,
    };
    let mut plan = build_motion_gfx_plan(&tl, &vs, &spec, prof.as_ref(), hunt.as_ref());
    if render {
        let (rs, rc) = render_gfx_plan_assets(&mut plan, &render_dir, max_render)?;
        println!(
            "Rendered Motion GFX MP4s: {} split-screen(s), {} newspaper card(s) -> {}",
            rs,
            rc,
            render_dir.display()
        );
    }
    plan.save(&out)?;
    println!(
                "Motion GFX Plan [{}]: punch_ins={} | callouts={} | split_screens={} | newspaper_cards={} | interrupts/min={:.2} -> {}",
                plan.project_name,
                plan.stats.total_punch_ins,
                plan.stats.total_kinetic_callouts,
                plan.stats.total_split_screens,
                plan.stats.total_newspaper_cards,
                plan.stats.visual_interrupts_per_min,
                out.display()
            );
    Ok(())
}

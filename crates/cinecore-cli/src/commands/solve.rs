use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    blueprint: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    cartridge: Option<PathBuf>,
    #[arg(long)]
    plugin: Option<String>,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 8)]
    beam_width: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        blueprint,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        out,
        beam_width,
    } = args;
    let bp = DirectorBlueprint::load(&blueprint)?;
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
    let work = out.parent().unwrap_or(Path::new(".")).join("solver_tmp");
    let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
    let solved = solve_sequence(&bp, &vs, &spec, Some(&embs), beam_width)?;
    solved.save(&out)?;
    cut::write_review_queue(&out,&solved,&vs,&spec,None)?;
    let chosen = solved
        .nodes
        .iter()
        .filter(|n| n.chosen_atom_id.is_some())
        .count();
    println!(
        "Solved [{}]: {}/{} nodes matched -> {}",
        spec.name,
        chosen,
        solved.nodes.len(),
        out.display()
    );
    Ok(())
}

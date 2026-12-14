use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value = "")]
    labels: String,
    #[arg(long, default_value_t = 0)]
    max_atoms: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        labels,
        max_atoms,
    } = args;
    let py = python_gpu_exe();
    let worker = worker_script_path()
        .parent()
        .map(|p| p.join("sam2_track.py"))
        .unwrap_or_else(|| PathBuf::from("workers/sam2_track.py"));
    let mut cmd = Command::new(&py);
    cmd.arg(&worker)
        .arg("--mode")
        .arg("detect-vault")
        .arg("--vault")
        .arg(&vault)
        .arg("--labels")
        .arg(&labels)
        .arg("--max-atoms")
        .arg(max_atoms.to_string());
    let st = cmd.status()?;
    if !st.success() {
        bail!("sam2_track.py --mode detect-vault failed with status {st}");
    }
    let mut vs = VaultStore::load(&vault)?;
    let gstats = build_temporal_context_graph(&mut vs);
    let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
    let story_vecs = populate_story_embeddings(&mut vs, &work_dir).unwrap_or(0);
    vs.save(&vault)?;
    let inv_path = vault
        .parent()
        .unwrap_or(Path::new("."))
        .join("vault_inventory.md");
    let inv_stats = generate_vault_inventory_md(&vs, None, &inv_path)?;
    println!(
        "DetectObjects Complete -> {} | arcs={} | story_vecs={} | inventory={} ({} clean atoms)",
        vault.display(),
        gstats.event_arcs,
        story_vecs,
        inv_path.display(),
        inv_stats.total_clean
    );
    Ok(())
}

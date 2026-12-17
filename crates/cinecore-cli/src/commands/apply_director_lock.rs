use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    lock_json: PathBuf,
    #[arg(long, default_value = "missing_sources_checklist.md")]
    out_checklist: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        lock_json,
        out_checklist,
    } = args;
    let mut tl = SolvedTimeline::load(&solved)?;
    let mut vs = VaultStore::load(&vault)?;
    let raw = std::fs::read_to_string(&lock_json)?;
    let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    let (picked, rejected, notes) = apply_director_lock_impl(&mut tl, &mut vs, &lock_val)?;
    tl.save(&solved)?;
    vs.save(&vault)?;
    edit_plan::save_selection(&solved,&tl,&vs)?;
    let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
    if let Some(p) = out_checklist.parent() {
        if !p.as_os_str().is_empty() {
            std::fs::create_dir_all(p)?;
        }
    }
    std::fs::write(&out_checklist, &md)?;
    println!(
        "Applied Director Lock: picks={}, rejected_atoms={}, missing_checklist_items={} -> {}",
        picked,
        rejected,
        weak_cnt,
        out_checklist.display()
    );
    Ok(())
}

use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    cards_json: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { vault, cards_json } = args;
    let mut vs = VaultStore::load(&vault)?;
    let raw = std::fs::read_to_string(&cards_json)?;
    let map: HashMap<String, SceneCard> = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    let mut updated = 0usize;
    for atom in &mut vs.atoms {
        if let Some(card) = map.get(&atom.atom_id).or_else(|| map.get(&atom.source_id)) {
            atom.clean = card.vlm_verified_clean;
            atom.scene_card = Some(card.clone());
            updated += 1;
        }
    }
    vs.save(&vault)?;
    println!(
        "Tagged SceneCard on {updated}/{} atom(s) -> {}",
        vs.atoms.len(),
        vault.display()
    );
    Ok(())
}

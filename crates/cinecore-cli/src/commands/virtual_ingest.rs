use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    query: String,
    #[arg(long, default_value_t = 3)]
    top: usize,
    #[arg(long, default_value = "")]
    scope: String,
    #[arg(long, default_value = "now")]
    phase: String,
    #[arg(long)]
    vault_dir: PathBuf,
    #[arg(long, default_value_t = 6)]
    max_sheets: usize,
    #[arg(long, default_value_t = 3)]
    frames_per_atom: usize,
    #[arg(long, default_value = "google/siglip2-so400m-patch14-384")]
    model: String,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        query,
        top,
        scope,
        phase,
        vault_dir,
        max_sheets,
        frames_per_atom,
        model,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    std::fs::create_dir_all(&vault_dir)?;
    let sprite_dir = vault_dir.join("virtual_sprites");
    let virtual_atoms = build_virtual_internet_atoms(
        &query,
        top,
        &scope,
        &phase,
        &sprite_dir,
        max_sheets,
        frames_per_atom,
    )?;

    let vault_json = vault_dir.join("vault.json");
    let mut store = if vault_json.is_file() {
        VaultStore::load(&vault_json)?
    } else {
        VaultStore {
            topic: if scope.is_empty() {
                query.clone()
            } else {
                scope.clone()
            },
            model_id: model.clone(),
            atoms: Vec::new(),
            ..Default::default()
        }
    };

    let existing_ids: std::collections::HashSet<String> =
        store.atoms.iter().map(|a| a.atom_id.clone()).collect();
    let to_analyze: Vec<cinecore_ir::MediaAtom> = virtual_atoms
        .into_iter()
        .filter(|a| !existing_ids.contains(&a.atom_id))
        .collect();

    let analyzed = if !to_analyze.is_empty() {
        analyze_atoms_gpu(&to_analyze, &vault_dir, &model, true)?
    } else {
        Vec::new()
    };
    if !analyzed
        .iter()
        .any(|a| a.thumb_path.contains("virtual_sprites"))
    {
        let _ = std::fs::remove_dir_all(&sprite_dir);
    }

    let added_n = analyzed.len();
    let clean_n = analyzed.iter().filter(|a| a.clean).count();
    let gated_n = added_n.saturating_sub(clean_n);
    store.atoms.extend(analyzed);
    store.save(&vault_json)?;

    println!(
                "Virtual Ingest Complete: +{} virtual atoms ({} clean, {} filtered by Trash Gate) -> {} (total={})",
                added_n,
                clean_n,
                gated_n,
                vault_json.display(),
                store.atoms.len()
            );
    Ok(())
}

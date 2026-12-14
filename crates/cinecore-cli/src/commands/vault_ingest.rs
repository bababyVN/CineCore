use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    vault_dir: PathBuf,
    #[arg(long, default_value = "google/siglip2-so400m-patch14-384")]
    model: String,
    #[arg(long, default_value_t = 0)]
    max_shots: usize,
    #[arg(long)]
    no_whisper: bool,
    #[arg(long)]
    force_rebuild: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        manifest,
        vault_dir,
        model,
        max_shots,
        no_whisper,
        force_rebuild,
    } = args;
    let mf = SourceManifest::load(&manifest)?;
    let store = build_deep_vault(
        &mf,
        &vault_dir,
        &model,
        max_shots,
        no_whisper,
        force_rebuild,
    )?;
    let clean_cnt = store.atoms.iter().filter(|a| a.clean).count();
    let emb_cnt = store
        .atoms
        .iter()
        .filter(|a| !a.embedding.is_empty())
        .count();
    let speech_cnt = store.atoms.iter().filter(|a| a.has_lip_flap).count();
    let cropped_cnt = store.atoms.iter().filter(|a| a.crop_zoom > 1.01).count();
    println!(
                "Vault Ingest Complete: {} atoms ({} clean, {} SigLIP2-indexed, {} speech, {} auto-crop) -> {}",
                store.atoms.len(), clean_cnt, emb_cnt, speech_cnt, cropped_cnt, vault_dir.join("vault.json").display()
            );
    Ok(())
}

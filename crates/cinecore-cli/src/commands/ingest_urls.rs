use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    urls: String,
    #[arg(long, default_value = "")]
    cue: String,
    #[arg(long, default_value = "")]
    scope: String,
    #[arg(long, default_value = "now")]
    phase: String,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    vault_dir: Option<PathBuf>,
    #[arg(long, default_value = "hunted_media")]
    media_dir: PathBuf,
    #[arg(long, default_value_t = 12)]
    slice_sec: usize,
    /// Only materialize a matching indexed 10–15 s section. Does not require SigLIP.
    #[arg(long, requires="cue")]
    transcript_only: bool,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        urls,
        cue,
        scope,
        phase,
        manifest,
        vault_dir,
        media_dir,
        slice_sec,
        transcript_only,
        cookies,
        cookies_browser,
    } = args;
    let mut args = vec![
        "--mode".into(),
        "ingest-urls".into(),
        "--urls".into(),
        urls,
        "--cue".into(),
        cue,
        "--scope".into(),
        scope,
        "--phase".into(),
        phase,
        "--manifest".into(),
        manifest.to_string_lossy().to_string(),
        "--media-dir".into(),
        media_dir.to_string_lossy().to_string(),
        "--slice-sec".into(),
        slice_sec.to_string(),
    ];
    if transcript_only {
        args.push("--transcript-only".into());
    }
    if let Some(ck) = cookies {
        args.push("--cookies".into());
        args.push(ck.to_string_lossy().to_string());
    }
    if let Some(br) = cookies_browser {
        args.push("--cookies-from-browser".into());
        args.push(br);
    }
    let out = run_source_hunter(&args)?;
    println!("{}", out.trim());
    if let Some(vd) = vault_dir {
        let mf = SourceManifest::load(&manifest)?;
        let model = if vd.join("vault.json").is_file() {
            VaultStore::load(&vd.join("vault.json"))?.model_id
        } else {
            "google/siglip2-so400m-patch14-384".to_string()
        };
        let vs = build_deep_vault(&mf, &vd, &model, 0, false, false)?;
        println!(
            "Incremental Vault updated: {} total atoms -> {}",
            vs.atoms.len(),
            vd.join("vault.json").display()
        );
    }
    Ok(())
}

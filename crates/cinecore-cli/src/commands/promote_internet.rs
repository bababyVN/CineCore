use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    source_ids: Option<String>,
    #[arg(long, default_value_t = 3)]
    top: usize,
    #[arg(long)]
    in_ram: bool,
    #[arg(long)]
    no_ram: bool,
    #[arg(long)]
    drop_cache: bool,
    #[arg(long, default_value_t = 0)]
    max_shots: usize,
    #[arg(long)]
    no_whisper: bool,
    #[arg(long)]
    out_bible: Option<PathBuf>,
    #[arg(long)]
    sheets_dir: Option<PathBuf>,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        blueprint,
        source_ids,
        top,
        in_ram,
        no_ram,
        drop_cache,
        max_shots,
        no_whisper,
        out_bible,
        sheets_dir,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let vs = VaultStore::load(&vault)?;
    let bp_opt = blueprint
        .as_ref()
        .filter(|p| p.is_file())
        .and_then(|p| DirectorBlueprint::load(p).ok());
    let target_ids: Vec<String> = if let Some(sids) = source_ids {
        sids.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        select_top_internet_sources_for_promotion(&vs, bp_opt.as_ref(), top)
    };
    if target_ids.is_empty() {
        println!("Filter-1 PromoteInternet: 0 eligible unpromoted Internet sources found.");
    } else {
        let vault_dir = vault.parent().unwrap_or(Path::new(".")).to_path_buf();
        let in_ram_preferred = in_ram || !no_ram;
        println!(
            "Promoting {} Internet Source(s) via scdet + 5-frame 1.0fps Salience (in_ram={}): {}",
            target_ids.len(),
            in_ram_preferred,
            target_ids.join(", ")
        );
        let (ps, ca) = promote_internet_sources_to_scdet(
            &vault,
            &vault_dir,
            &target_ids,
            in_ram_preferred,
            drop_cache,
            max_shots,
            no_whisper,
        )?;
        println!(
            "PromoteInternet Complete: promoted_sources={ps}, clean_scdet_atoms={ca} -> {}",
            vault.display()
        );

        let project_root = vault_dir.parent().unwrap_or(&vault_dir);
        let default_bible = project_root.join("story_bible.json");
        let bible_target = out_bible.or_else(|| {
            if default_bible.is_file() {
                Some(default_bible)
            } else {
                None
            }
        });
        if let Some(bp_out) = bible_target {
            let sdir = sheets_dir.unwrap_or_else(|| project_root.join("scene_sheets"));
            let cache_d = project_root.join("story_cache");
            let bible =
                index_film_to_story_bible(&vault, &bp_out, &sdir, None, &vs.topic, &cache_d, 48)?;
            println!(
                "Universal Story Bible Refreshed: {} scenes | {} subject clusters -> {} + {}",
                bible.scenes.len(),
                bible.character_map.len(),
                bp_out.display(),
                sdir.display()
            );
        }
    }
    Ok(())
}

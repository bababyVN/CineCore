use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long)]
    query: Option<String>,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    local_dir: Option<PathBuf>,
    #[arg(long, default_value_t = 3)]
    youtube_top: usize,
    #[arg(long)]
    no_whisper: bool,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
    #[arg(long, default_value_t = 0)]
    promote_top: usize,
    #[arg(long)]
    drop_cache: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        project_dir,
        query,
        blueprint,
        local_dir,
        youtube_top,
        no_whisper,
        cookies,
        cookies_browser,
        promote_top,
        drop_cache,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let bp_for_promote = blueprint
        .as_ref()
        .filter(|p| p.is_file())
        .and_then(|p| DirectorBlueprint::load(p).ok());
    let vault_dir = project_dir.join("vault");
    std::fs::create_dir_all(&vault_dir)?;
    let manifest_path = project_dir.join("sources.json");
    let mut mf = if manifest_path.is_file() {
        SourceManifest::load(&manifest_path)?
    } else {
        SourceManifest {
            topic: query.clone().unwrap_or_else(|| "cinecore".into()),
            sources: Vec::new(),
        }
    };

    if let Some(ld) = local_dir {
        if ld.is_dir() {
            for entry in std::fs::read_dir(&ld)? {
                let p = entry?.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    ext.as_str(),
                    "mp4" | "mov" | "mkv" | "webm" | "jpg" | "jpeg" | "png" | "webp"
                ) {
                    let abs = std::fs::canonicalize(&p)
                        .unwrap_or_else(|_| p.clone())
                        .to_string_lossy()
                        .replace("\\\\?\\", "");
                    if !mf.sources.iter().any(|s| s.path == abs) {
                        let title = p
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("local")
                            .to_string();
                        mf.sources.push(SourceEntry {
                            id: stable_id("loc", &abs),
                            title,
                            path: abs,
                            phase: "now".into(),
                            tags: vec!["local".into()],
                            ..Default::default()
                        });
                    }
                }
            }
            mf.save(&manifest_path)?;
        }
    }

    if let Some(bp_p) = blueprint.filter(|p| p.is_file()) {
        let bp = DirectorBlueprint::load(&bp_p)?;
        let idx = hunt_blueprint(&bp, None, 0.088, 10, &HunterConfig::default())?;
        idx.save(&project_dir.join("hunt_index.json"))?;
        let _ = materialize_index(
            &idx,
            &manifest_path,
            &project_dir.join("hunted_media"),
            2,
            1,
            500,
        )?;
        mf = SourceManifest::load(&manifest_path)?;
    }

    let mut store = if !mf.sources.is_empty() {
        build_deep_vault(
            &mf,
            &vault_dir,
            "google/siglip2-so400m-patch14-384",
            0,
            no_whisper,
            false,
        )?
    } else {
        VaultStore {
            topic: mf.topic.clone(),
            model_id: "google/siglip2-so400m-patch14-384".into(),
            atoms: Vec::new(),
            ..Default::default()
        }
    };

    if let Some(q) = query {
        if !q.trim().is_empty() && youtube_top > 0 {
            let sprite_dir = vault_dir.join("virtual_sprites");
            let v_atoms =
                build_virtual_internet_atoms(&q, youtube_top, "", "now", &sprite_dir, 4, 3)?;
            let seen: std::collections::HashSet<String> =
                store.atoms.iter().map(|a| a.atom_id.clone()).collect();
            let fresh: Vec<_> = v_atoms
                .into_iter()
                .filter(|a| !seen.contains(&a.atom_id))
                .collect();
            let mut keep_sprites = false;
            if !fresh.is_empty() {
                let analyzed = analyze_atoms_gpu(
                    &fresh,
                    &vault_dir,
                    "google/siglip2-so400m-patch14-384",
                    true,
                )?;
                keep_sprites = analyzed
                    .iter()
                    .any(|a| a.thumb_path.contains("virtual_sprites"));
                store.atoms.extend(analyzed);
            }
            if !keep_sprites {
                let _ = std::fs::remove_dir_all(&sprite_dir);
            }
        }
    }

    let focals = populate_photo_focal_points(&mut store);
    let vault_json_path = vault_dir.join("vault.json");
    store.save(&vault_json_path)?;
    println!(
        "Hunt Complete -> {} (atoms={}, photo_focals={})",
        vault_json_path.display(),
        store.atoms.len(),
        focals
    );

    if promote_top > 0 {
        let picked_ids =
            select_top_internet_sources_for_promotion(&store, bp_for_promote.as_ref(), promote_top);
        if !picked_ids.is_empty() {
            println!(
                "Filter-1 Selected {} Internet Source(s) for First-Class scdet Promotion: {}",
                picked_ids.len(),
                picked_ids.join(", ")
            );
            let (ps, ca) = promote_internet_sources_to_scdet(
                &vault_json_path,
                &vault_dir,
                &picked_ids,
                true,
                drop_cache,
                0,
                no_whisper,
            )?;
            println!(
                "Internet Promotion Complete: promoted_sources={ps}, clean_scdet_5frame_atoms={ca}"
            );
            store = VaultStore::load(&vault_json_path)?;
        }
    }

    let unindexed_clean = store
        .atoms
        .iter()
        .filter(|a| a.clean && a.scene_id.is_empty())
        .count();
    let has_long_unindexed = unindexed_clean >= 12
        || store
            .atoms
            .iter()
            .any(|a| !a.is_photo() && a.end_ms >= 180_000 && a.scene_id.is_empty());
    if has_long_unindexed {
        let bible_p = project_dir.join("story_bible.json");
        let sheets_p = project_dir.join("scene_sheets");
        let cache_p = project_dir.join("story_cache");
        let bible = index_film_to_story_bible(
            &vault_json_path,
            &bible_p,
            &sheets_p,
            None,
            &store.topic,
            &cache_p,
            48,
        )?;
        println!(
                    "Universal Story Bible Auto-Indexed (Local + 0-MB Internet + Web Photos): {} scenes | {} subject clusters -> {} + {} (Director: inspect scene_sheets, enrich with 'cinecore understand --enrichment ...', and lock scene/character arcs before 'cut')",
                    bible.scenes.len(),
                    bible.character_map.len(),
                    bible_p.display(),
                    sheets_p.display()
                );
    }
    Ok(())
}

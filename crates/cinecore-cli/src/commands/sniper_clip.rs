use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    url: String,
    #[arg(long)]
    start: f64,
    #[arg(long)]
    end: f64,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long, default_value = "")]
    scope: String,
    #[arg(long, default_value = "now")]
    phase: String,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    vault: Option<PathBuf>,
    #[arg(long)]
    literal: Option<String>,
    #[arg(long)]
    vibes: Option<String>,
    #[arg(long)]
    camera: Option<String>,
    #[arg(long)]
    color_mood: Option<String>,
    #[arg(long)]
    aesthetic: Option<f32>,
    #[arg(long)]
    intents: Option<String>,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        url,
        start,
        end,
        out,
        manifest,
        scope,
        phase,
        title,
        vault,
        literal,
        vibes,
        camera,
        color_mood,
        aesthetic,
        intents,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    let mp4 = sniper_download_clip(&url, start, end, &out)?;
    let clip_title = title.unwrap_or_else(|| format!("Sniper clip ({start:.1}s..{end:.1}s)"));
    let sid = stable_id("snp", &format!("{url}#{start:.2}-{end:.2}"));
    let abs_uri = std::fs::canonicalize(&mp4)
        .unwrap_or_else(|_| mp4.clone())
        .to_string_lossy()
        .to_string();

    if let Some(m_path) = manifest {
        let mut mf = if m_path.is_file() {
            SourceManifest::load(&m_path)?
        } else {
            SourceManifest {
                topic: scope.clone(),
                sources: Vec::new(),
            }
        };
        if !mf.sources.iter().any(|s| s.id == sid || s.path == abs_uri) {
            let mut tags = vec!["sniper_clip".to_string()];
            if !scope.is_empty() {
                tags.push(scope.clone());
            }
            mf.sources.push(SourceEntry {
                id: sid.clone(),
                title: clip_title.clone(),
                path: abs_uri.clone(),
                phase: phase.clone(),
                tags,
                ..Default::default()
            });
            mf.save(&m_path)?;
        }
        println!("Registered SourceEntry [{}] -> {}", sid, m_path.display());
    }

    if let Some(v_path) = vault {
        if literal.is_some()
            || vibes.is_some()
            || camera.is_some()
            || color_mood.is_some()
            || intents.is_some()
            || aesthetic.is_some()
        {
            let mut vs = VaultStore::load(&v_path)?;
            let parsed_intents: Vec<DirectorIntent> = intents
                .as_deref()
                .unwrap_or("")
                .split(',')
                .filter_map(|s| {
                    let tr = s.trim();
                    if tr.is_empty() {
                        None
                    } else {
                        serde_json::from_str::<DirectorIntent>(&format!("\"{tr}\"")).ok()
                    }
                })
                .collect();
            let card = SceneCard {
                literal_action: literal.unwrap_or_default(),
                vibes: vibes
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
                camera_movement: camera.unwrap_or_default(),
                color_mood: color_mood.unwrap_or_default(),
                aesthetic_score: aesthetic.unwrap_or_default(),
                vlm_verified_clean: false,
                auto_inferred: true,
                best_for_intents: parsed_intents,
                ..Default::default()
            };
            let mut tagged = 0usize;
            for a in &mut vs.atoms {
                if a.source_id == sid || a.uri == abs_uri {
                    a.scene_card = Some(card.clone());
                    a.clean = true;
                    tagged += 1;
                }
            }
            vs.save(&v_path)?;
            println!(
                "Attached SceneCard to {tagged} atom(s) in {}",
                v_path.display()
            );
        }
    }
    println!(
        "Sniper Clip Saved -> {} ({:.1}s..{:.1}s, id={})",
        mp4.display(),
        start,
        end,
        sid
    );
    Ok(())
}

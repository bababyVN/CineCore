use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    media_dir: PathBuf,
    #[arg(long, default_value_t = 0.5)]
    pad_sec: f64,
    #[arg(long)]
    cookies: Option<PathBuf>,
    #[arg(long = "cookies-from-browser")]
    cookies_browser: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        media_dir,
        pad_sec,
        cookies,
        cookies_browser,
    } = args;
    apply_cookie_env(cookies, cookies_browser);
    std::fs::create_dir_all(&media_dir)?;
    let tl = SolvedTimeline::load(&solved)?;
    let mut vs = VaultStore::load(&vault)?;

    let mut target_ids: Vec<(String, u64)> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for sn in &tl.nodes {
        if let Some(aid) = &sn.chosen_atom_id {
            if seen_ids.insert(aid.clone()) {
                target_ids.push((aid.clone(), sn.node.duration_ms()));
            }
        }
    }

    let mut downloaded = 0usize;
    let mut already_local = 0usize;
    let mut failed = 0usize;

    for (aid, beat_dur_ms) in target_ids {
        let Some(atom) = vs.atoms.iter_mut().find(|a| a.atom_id == aid) else {
            continue;
        };
        if !atom.uri.is_empty() && Path::new(&atom.uri).is_file() {
            already_local += 1;
            continue;
        }
        let Some(url) = atom.virtual_url.clone() else {
            continue;
        };
        let raw_start_s = atom.start_ms as f64 / 1000.0;
        let min_win_s = (beat_dur_ms as f64 / 1000.0).max(4.5);
        let raw_end_s = (atom.end_ms as f64 / 1000.0).max(raw_start_s + min_win_s);
        let dl_start_s = (raw_start_s - pad_sec.max(0.0)).max(0.0);
        let dl_end_s = raw_end_s + pad_sec.max(0.0);
        let dest_mp4 = media_dir.join(format!("{}.mp4", atom.atom_id));

        match sniper_download_clip(&url, dl_start_s, dl_end_s, &dest_mp4) {
            Ok(mp4_path) => {
                let abs_uri = std::fs::canonicalize(&mp4_path)
                    .unwrap_or_else(|_| mp4_path.clone())
                    .to_string_lossy()
                    .replace("\\\\?\\", "");
                match verify_downloaded_media(&mp4_path, "video", 360) {
                    Ok((w, h, dur_s)) => {
                        let trim_in_ms =
                            ((raw_start_s - dl_start_s).max(0.0) * 1000.0).round() as u64;
                        let actual_end_ms = (dur_s * 1000.0).round() as u64;
                        atom.uri = abs_uri;
                        atom.width = w;
                        atom.height = h;
                        atom.start_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                        atom.end_ms = actual_end_ms.max(atom.start_ms + 1500);
                        downloaded += 1;
                        println!(
                            "Materialized [{}] -> {} ({}x{}, {:.2}s)",
                            atom.atom_id,
                            mp4_path.display(),
                            w,
                            h,
                            dur_s
                        );
                    }
                    Err(e) => {
                        eprintln!("Verify failed for {}: {e}", atom.atom_id);
                        failed += 1;
                    }
                }
            }
            Err(e) => {
                eprintln!("Sniper download failed for {} ({url}): {e}", atom.atom_id);
                failed += 1;
            }
        }
    }
    vs.save(&vault)?;
    println!(
        "Materialize Solved Complete: downloaded={}, already_local={}, failed={}",
        downloaded, already_local, failed
    );
    Ok(())
}

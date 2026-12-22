use anyhow::{bail, ensure, Context, Result};
use cinecore_ir::{
    parse_srt, DirectorBlueprint, MediaAtom, ShotSize, SourceManifest, SrtCue, VaultStore,
    VideoDigest,
};
use regex::Regex;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

pub mod dense_2fps;
pub mod global_index;
pub mod global_vault;
pub mod graph;
pub mod inventory;
pub mod shot_slicer;
pub mod story_bible;
pub mod virtual_media;

pub use global_vault::{
    default_global_vault_dir, import_offline_catalog, load_global_atoms, query_global_vault,
    query_global_vault_with_embedding, query_offline_catalog, sync_project_to_global_vault,
    CatalogEntry, GlobalSyncStats,
};
pub use graph::{build_temporal_context_graph, populate_story_embeddings, GraphBuildStats};
pub use inventory::{generate_vault_inventory_md, InventoryStats};

pub fn cosine_sim_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn load_dotenv_map() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let cwd_env = PathBuf::from(".env");
    let exe_env = env::current_exe()
        .ok()
        .and_then(|p| p.parent()?.parent()?.parent().map(|r| r.join(".env")));
    for p in [Some(cwd_env), exe_env].into_iter().flatten() {
        if let Ok(raw) = fs::read_to_string(&p) {
            for ln in raw.lines() {
                let s = ln.trim();
                if s.is_empty() || s.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = s.split_once('=') {
                    let key = k.trim().to_string();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if !key.is_empty() && !val.is_empty() {
                        out.entry(key).or_insert(val);
                    }
                }
            }
        }
    }
    for k in [
        "TMDB_API_KEY",
        "PEXELS_API_KEY",
        "BRAVE_API_KEY",
        "SEARXNG_URL",
        "YOUTUBE_API_KEY",
        "CINECORE_COOKIES_BROWSER",
    ] {
        if let Ok(val) = env::var(k) {
            if !val.trim().is_empty() {
                out.insert(k.to_string(), val.trim().to_string());
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct MediaProbe {
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub has_audio: bool,
}

pub fn probe_media(path: &Path) -> Result<MediaProbe> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,width,height:format=duration", "-of", "json"])
        .arg(path)
        .output()
        .with_context(|| format!("Failed to run ffprobe on {}", path.display()))?;
    if !out.status.success() {
        bail!("ffprobe failed for {}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_audio = false;
    if let Some(streams) = v.get("streams").and_then(|s| s.as_array()) {
        for st in streams {
            match st.get("codec_type").and_then(|c| c.as_str()) {
                Some("video") if width == 0 => {
                    width = st.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    height = st.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                }
                Some("audio") => has_audio = true,
                _ => {}
            }
        }
    }
    let dur_s: f64 = v
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);

    Ok(MediaProbe {
        width,
        height,
        duration_ms: (dur_s * 1000.0).round() as u64,
        has_audio,
    })
}

pub fn adaptive_max_shots(duration_ms: u64, requested_max: usize) -> usize {
    if requested_max > 0 {
        return requested_max;
    }
    if duration_ms >= 1_800_000 {
        1500
    } else if duration_ms >= 600_000 {
        320
    } else {
        48
    }
}

pub fn build_shot_windows_from_cuts(cuts_ms: &[u64], cap: usize) -> Vec<(u64, u64)> {
    shot_slicer::build_natural_shot_windows(cuts_ms, cap)
}

fn detect_shot_windows_from_input_checked(
    input_arg: &str,
    duration_ms: u64,
    max_shots: usize,
    timeout_secs: u64,
) -> Result<Vec<(u64, u64)>> {
    let cap = adaptive_max_shots(duration_ms, max_shots);
    if duration_ms < 700 {
        return Ok(Vec::new());
    }
    let (safe_start, safe_end) = shot_slicer::safe_clip_bounds_ms(duration_ms);

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-nostats", "-hide_banner", "-i", input_arg, "-vf",
        "setpts=PTS-STARTPTS,scale=320:-2,scdet=threshold=7.5:sc_pass=0", "-an", "-f", "null", "-"]);
    let out = cinecore_hunter::run_command_with_timeout(&mut cmd, std::time::Duration::from_secs(timeout_secs))?;
    if !out.status.success() {
        bail!(
            "ffmpeg scdet failed on {}: {}",
            input_arg,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let mut cuts_ms: Vec<u64> = vec![safe_start];
    let stderr = String::from_utf8_lossy(&out.stderr);
    let re = Regex::new(r"lavfi\.scd\.time:\s*([0-9]+(?:\.[0-9]+)?)").unwrap();
    for cap_re in re.captures_iter(&stderr) {
        if let Ok(sec) = cap_re[1].parse::<f64>() {
            let ms = (sec * 1000.0).round() as u64;
            // Reject a short shot, never its boundary. Dropping the cut
            // itself would silently glue two distinct camera angles together.
            if ms > safe_start && ms < safe_end && cuts_ms.last().is_none_or(|&p| ms > p) {
                cuts_ms.push(ms);
            }
        }
    }
    cuts_ms.push(safe_end);

    Ok(build_shot_windows_from_cuts(&cuts_ms, cap))
}

pub fn detect_shot_windows(video_path: &Path, info: MediaProbe, max_shots: usize) -> Vec<(u64, u64)> {
    detect_shot_windows_from_input_checked(
        &video_path.to_string_lossy(),
        info.duration_ms,
        max_shots,
        180,
    )
    .unwrap_or_default()
}

/// Run FFmpeg scene detection directly over a remote HTTP/HLS stream URL (0 MB MP4 downloaded).
pub fn detect_shot_windows_on_stream(
    stream_url: &str,
    duration_ms: u64,
    max_shots: usize,
) -> Result<Vec<(u64, u64)>> {
    detect_shot_windows_from_input_checked(stream_url, duration_ms, max_shots, 90)
}

fn map_srt_to_window(cues: &[SrtCue], s_ms: u64, e_ms: u64) -> (String, bool, Vec<cinecore_ir::DialogueSpan>) {
    let mut spans=Vec::new();
    if cues.is_empty() {
        return (String::new(), false,spans);
    }
    let dur = e_ms.saturating_sub(s_ms).max(1) as f64;
    let mut ov_ms = 0u64;
    let mut texts = Vec::new();
    for c in cues {
        let ov = e_ms.min(c.end_ms).saturating_sub(s_ms.max(c.start_ms));
        if ov > 0 {
            ov_ms += ov;
            texts.push(c.text.as_str());
            spans.push(cinecore_ir::DialogueSpan{text:c.text.clone(),start_ms:c.start_ms.saturating_sub(s_ms),
                end_ms:c.end_ms.min(e_ms)-s_ms,partial:c.start_ms<s_ms || c.end_ms>e_ms});
        }
    }
    (texts.join(" "), (ov_ms as f64 / dur) >= 0.35,spans)
}

pub fn python_gpu_exe() -> PathBuf {
    env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python())
}

fn hf_home_dir() -> PathBuf {
    env::var("HF_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::cache_root().join("hf"))
}

pub fn worker_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_ANALYZER") {
        return PathBuf::from(p);
    }
    cinecore_ir::workers_dir().join("deep_analyze.py")
}

fn source_hunter_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_HUNTER") {
        return PathBuf::from(p);
    }
    cinecore_ir::workers_dir().join("source_hunter.py")
}

pub fn is_remote_url(path: &str) -> bool {
    let low = path.trim().to_ascii_lowercase();
    low.starts_with("http://") || low.starts_with("https://") || low.starts_with("ytsearch")
}

pub fn is_remote_image_url(path: &str) -> bool {
    let trimmed = path.trim();
    let low = trimmed.to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return false;
    }
    if low.contains("youtube.com/") || low.contains("youtu.be/") {
        return false;
    }
    let clean_path = low.split('?').next().unwrap_or(&low);
    clean_path.ends_with(".jpg")
        || clean_path.ends_with(".jpeg")
        || clean_path.ends_with(".png")
        || clean_path.ends_with(".webp")
}

pub fn parse_ytsearch_top(path: &str) -> usize {
    let trimmed = path.trim();
    let low = trimmed.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("ytsearch") {
        if let Some((num_str, _)) = rest.split_once(':') {
            if let Ok(n) = num_str.trim().parse::<usize>() {
                return n.clamp(1, 5);
            }
        }
    }
    1
}

pub fn analyze_atoms_gpu(
    atoms: &[MediaAtom],
    vault_dir: &Path,
    model_id: &str,
    no_whisper: bool,
) -> Result<Vec<MediaAtom>> {
    analyze_atoms_gpu_with_topic(atoms, vault_dir, model_id, no_whisper, "")
}

pub fn analyze_atoms_gpu_with_topic(
    atoms: &[MediaAtom],
    vault_dir: &Path,
    model_id: &str,
    no_whisper: bool,
    topic: &str,
) -> Result<Vec<MediaAtom>> {
    if atoms.is_empty() {
        return Ok(Vec::new());
    }
    // Keep the sampled PIL frame set bounded on 8 GB GPUs. The old single
    // invocation held every frame for every source until SigLIP2 finished,
    // which could terminate Windows with 0xffffffff before writing a vault.
    // Each batch remains deterministic and returns the original atom order.
    const MAX_ANALYSIS_ATOMS: usize = 160;
    if atoms.len() > MAX_ANALYSIS_ATOMS {
        let mut combined = Vec::with_capacity(atoms.len());
        for (batch_index, chunk) in atoms.chunks(MAX_ANALYSIS_ATOMS).enumerate() {
            let batch_dir = vault_dir.join(format!("analysis-batch-{batch_index:03}"));
            combined.extend(analyze_atoms_gpu_with_topic(
                chunk,
                &batch_dir,
                model_id,
                no_whisper,
                topic,
            )?);
        }
        return Ok(combined);
    }
    fs::create_dir_all(vault_dir)?;
    let in_json = vault_dir.join("atoms_raw.json");
    let out_json = vault_dir.join("atoms_analyzed.json");
    let thumbs_dir = vault_dir.join("thumbs");
    fs::write(&in_json, serde_json::to_string_pretty(atoms)?)?;

    let py = python_gpu_exe();
    let script = worker_script_path();
    let mut cmd = Command::new(&py);
    cmd.env("HF_HOME", hf_home_dir())
        .arg(&script)
        .args(["--mode", "atoms", "--model", model_id, "--input"])
        .arg(&in_json)
        .args(["--output"])
        .arg(&out_json)
        .args(["--thumbs-dir"])
        .arg(&thumbs_dir);
    if !topic.trim().is_empty() {
        cmd.args(["--topic", topic.trim()]);
    }
    if no_whisper {
        cmd.arg("--no-whisper");
    }

    let status = cmd.status().context("Failed to execute deep_analyze.py")?;
    if !status.success() {
        bail!("deep_analyze.py failed with status {}", status);
    }
    let analyzed: Vec<MediaAtom> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
    Ok(analyzed)
}

/// Fast Pure-Rust 5D SceneCard fallback from physics when GPU SigLIP2 is unavailable (e.g. unit tests / offline).
pub fn infer_fallback_scene_card(a: &MediaAtom) -> cinecore_ir::SceneCard {
    let color_mood = if a.luma < 0.34 {
        "moody_dark"
    } else if a.luma > 0.68 {
        "vibrant_bright"
    } else {
        "warm_cinematic"
    };
    let composition = match a.shot_size {
        ShotSize::CU => "portrait_closeup",
        ShotSize::MS => "medium_shot",
        ShotSize::WS => "wide_establishing",
        ShotSize::Unknown => "wide_establishing",
    };
    let footage_type = if a.is_photo() {
        "archival_photo"
    } else if a.has_lip_flap {
        "interview_talking"
    } else if a.virtual_url.is_some() {
        "documentary_real"
    } else {
        "cinematic_film"
    };
    let camera_movement = if a.is_photo() {
        "still_photo"
    } else if a.motion_energy < 0.02 {
        "static_locked"
    } else if a.motion_energy < 0.08 {
        "slow_cinematic"
    } else {
        "handheld_dynamic"
    };
    let lighting_mood = if a.luma < 0.34 {
        "dramatic_lowkey"
    } else {
        "natural_daylight"
    };
    let focal_balance = if a.focal_x < 0.39 {
        "rule_of_thirds_left"
    } else if a.focal_x > 0.61 {
        "rule_of_thirds_right"
    } else if a.focal_y < 0.37 {
        "top_framed"
    } else {
        "centered_subject"
    };
    let primary_vibe = if a.luma < 0.34 {
        "tense_suspense"
    } else if a.motion_energy >= 0.10 {
        "epic_dramatic"
    } else {
        "informative_explainer"
    };
    let mut aesthetic = 6.2f32;
    if a.has_corner_bug {
        aesthetic -= 1.0;
    }
    if a.letterbox_ratio > 0.08 {
        aesthetic -= 0.6;
    }
    let title_short: String = a.source_title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(64).collect();
    cinecore_ir::SceneCard {
        literal_action: format!("[{footage_type} | {composition} | {color_mood} | {primary_vibe}] {title_short}").trim().to_string(),
        vibes: vec![primary_vibe.to_string()],
        camera_movement: camera_movement.to_string(),
        color_mood: color_mood.to_string(),
        aesthetic_score: aesthetic,
        vlm_verified_clean: false,
        best_for_intents: vec![cinecore_ir::DirectorIntent::StandardBroll],
        composition: composition.to_string(),
        footage_type: footage_type.to_string(),
        lighting_mood: lighting_mood.to_string(),
        focal_balance: focal_balance.to_string(),
        auto_inferred: true,
    }
}

/// Profile 5D SceneCards on all clean embedded atoms that do not yet have a SceneCard (or only have stale nulls).
/// Uses GPU SigLIP2 probe bank (`--mode enrich-cards`) without re-decoding videos, falling back to Rust physics heuristics.
pub fn enrich_missing_scene_cards_gpu(
    atoms: &mut [MediaAtom],
    work_dir: &Path,
    model_id: &str,
    topic: &str,
) -> Result<usize> {
    let need_gpu = atoms
        .iter()
        .any(|a| a.clean && !a.embedding.is_empty() && a.scene_card.is_none());
    if !need_gpu {
        return Ok(0);
    }
    fs::create_dir_all(work_dir)?;
    let in_json = work_dir.join("_enrich_cards_in.json");
    let out_json = work_dir.join("_enrich_cards_out.json");
    fs::write(&in_json, serde_json::to_string(atoms)?)?;

    let py = python_gpu_exe();
    let script = worker_script_path();
    if Path::new(&py).is_file() && script.is_file() {
        let model_arg = if model_id.trim().is_empty() {
            "google/siglip2-so400m-patch14-384"
        } else {
            model_id
        };
        let mut cmd = Command::new(&py);
        cmd.env("HF_HOME", hf_home_dir())
            .arg(&script)
            .args(["--mode", "enrich-cards", "--model", model_arg, "--input"])
            .arg(&in_json)
            .args(["--output"])
            .arg(&out_json);
        if !topic.trim().is_empty() {
            cmd.args(["--topic", topic.trim()]);
        }
        if let Ok(st) = cmd.status() {
            if st.success() && out_json.is_file() {
                if let Ok(raw) = fs::read_to_string(&out_json) {
                    if let Ok(updated_atoms) = serde_json::from_str::<Vec<MediaAtom>>(&raw) {
                        let by_id: HashMap<String, MediaAtom> = updated_atoms
                            .into_iter()
                            .map(|ua| (ua.atom_id.clone(), ua))
                            .collect();
                        let mut applied = 0usize;
                        for a in atoms.iter_mut() {
                            if let Some(ua) = by_id.get(&a.atom_id) {
                                a.clean = ua.clean;
                                a.tags = ua.tags.clone();
                                if ua.scene_card.is_some() {
                                    a.scene_card = ua.scene_card.clone();
                                    applied += 1;
                                }
                            }
                        }
                        let _ = fs::remove_file(&in_json);
                        let _ = fs::remove_file(&out_json);
                        if applied > 0 {
                            return Ok(applied);
                        }
                    }
                }
            }
        }
    }
    let _ = fs::remove_file(&in_json);
    let _ = fs::remove_file(&out_json);

    let mut fallback_cnt = 0usize;
    for a in atoms.iter_mut() {
        if a.clean && a.scene_card.is_none() {
            a.scene_card = Some(infer_fallback_scene_card(a));
            fallback_cnt += 1;
        }
    }
    Ok(fallback_cnt)
}

fn triage_word_set(s: &str) -> std::collections::HashSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect()
}

/// Filter-1 Triage Selector: picks up to `top_n` clean, editorial-safe Internet video sources
/// ready to promote into first-class `scdet` 5-frame 1.0 fps Salience sources.
pub fn select_top_internet_sources_for_promotion(
    vault: &VaultStore,
    blueprint: Option<&DirectorBlueprint>,
    top_n: usize,
) -> Vec<String> {
    if top_n == 0 {
        return Vec::new();
    }
    let bp_words: std::collections::HashSet<String> = blueprint
        .map(|bp| {
            let blob = bp
                .nodes
                .iter()
                .map(|n| format!("{} {}", n.narration, n.visual_cue))
                .collect::<Vec<_>>()
                .join(" ");
            triage_word_set(&blob)
        })
        .unwrap_or_default();

    let wants_bts = ["behind", "making", "crew", "filming"].iter().any(|w| bp_words.contains(*w));
    let wants_game = ["game", "cgi", "3d", "animation"].iter().any(|w| bp_words.contains(*w));

    let mut by_src: HashMap<String, Vec<&MediaAtom>> = HashMap::new();
    for a in &vault.atoms {
        if !a.is_photo()
            && a.virtual_url.is_some()
            && !a.tags.iter().any(|t| t == "promoted_scdet")
        {
            by_src.entry(a.source_id.clone()).or_default().push(a);
        }
    }

    let mut ranked: Vec<(f64, String)> = Vec::new();
    for (src_id, atoms) in by_src {
        let total = atoms.len();
        let clean_atoms: Vec<&MediaAtom> = atoms.iter().copied().filter(|a| a.clean).collect();
        let clean_n = clean_atoms.len();
        if clean_n < 2 || (clean_n as f64 / total.max(1) as f64) < 0.25 {
            continue;
        }

        let mut ft_counts: HashMap<&str, usize> = HashMap::new();
        let mut aes_sum = 0.0f64;
        let mut aes_n = 0usize;
        let mut has_transcript = false;
        let mut text_blob = clean_atoms[0].source_title.clone();
        for a in &clean_atoms {
            if !a.transcript.trim().is_empty() {
                has_transcript = true;
                text_blob.push(' ');
                text_blob.push_str(&a.transcript);
            }
            if let Some(ref sc) = a.scene_card {
                if !sc.footage_type.is_empty() {
                    *ft_counts.entry(sc.footage_type.as_str()).or_insert(0) += 1;
                }
                if sc.aesthetic_score > 0.0 {
                    aes_sum += sc.aesthetic_score as f64;
                    aes_n += 1;
                }
            }
        }
        let dom_ft = ft_counts
            .into_iter()
            .max_by_key(|(_, c)| *c)
            .map(|(k, _)| k.to_string())
            .or_else(|| vault.video_digests.get(&src_id).map(|d| d.footage_type.clone()))
            .unwrap_or_default();

        if dom_ft == "gameplay_or_cgi" && !wants_game {
            continue;
        }
        if dom_ft == "text_heavy_slide" {
            continue;
        }
        if dom_ft == "behind_the_scenes" && !wants_bts {
            continue;
        }

        if let Some(dg) = vault.video_digests.get(&src_id) {
            text_blob.push(' ');
            text_blob.push_str(&dg.summary_transcript);
            text_blob.push(' ');
            text_blob.push_str(&dg.key_topics.join(" "));
        }
        let overlap = if bp_words.is_empty() {
            0.0
        } else {
            bp_words.intersection(&triage_word_set(&text_blob)).count() as f64
        };
        let avg_aes = if aes_n > 0 { aes_sum / aes_n as f64 } else { 5.5 };
        let ft_bonus = if matches!(dom_ft.as_str(), "documentary_real" | "cinematic_film") {
            2.0
        } else {
            0.0
        };
        let tr_bonus = if has_transcript { 3.0 } else { 0.0 };
        let sc = overlap * 4.0 + (clean_n.min(20) as f64) * 0.4 + avg_aes + tr_bonus + ft_bonus;
        ranked.push((sc, src_id));
    }

    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    ranked.into_iter().take(top_n).map(|(_, id)| id).collect()
}

fn map_coarse_transcript_window(segs: &[(u64, u64, String)], s_ms: u64, e_ms: u64) -> (String, bool) {
    let mut parts = Vec::new();
    let mut ov_ms = 0u64;
    let dur = e_ms.saturating_sub(s_ms).max(1) as f64;
    for (ts, te, txt) in segs {
        let ov = e_ms.min(*te).saturating_sub(s_ms.max(*ts));
        if ov > 0 && !txt.trim().is_empty() {
            ov_ms += ov;
            if !parts.iter().any(|p| p == txt) {
                parts.push(txt.clone());
            }
        }
    }
    (parts.join(" "), (ov_ms as f64 / dur) >= 0.35)
}

/// Promote selected Internet virtual sources after Filter 1 into full `scdet=threshold=11`
/// shot cuts + 5-frame (~1.0 fps) Salience-Preserving SigLIP2 atoms (in-RAM HTTP stream OR fast cached MP4).
pub fn promote_internet_sources_to_scdet(
    vault_path: &Path,
    vault_dir: &Path,
    source_ids: &[String],
    in_ram_preferred: bool,
    drop_cache: bool,
    max_shots_per_source: usize,
    no_whisper: bool,
) -> Result<(usize, usize)> {
    if source_ids.is_empty() {
        return Ok((0, 0));
    }
    let mut vault = VaultStore::load(vault_path)?;
    fs::create_dir_all(vault_dir)?;
    let promo_dir = vault_dir.join("_promoted_sources");

    let mut promoted_sources = 0usize;
    let mut total_clean_added = 0usize;

    for src_id in source_ids {
        let existing: Vec<&MediaAtom> = vault.atoms.iter().filter(|a| &a.source_id == src_id).collect();
        if existing.is_empty() {
            continue;
        }
        let Some(vurl) = existing.iter().find_map(|a| a.virtual_url.clone()) else {
            continue;
        };
        let title = existing[0].source_title.clone();
        let phase = existing[0].phase.clone();
        let mut base_tags = existing[0].tags.clone();
        if !base_tags.iter().any(|t| t == "promoted_scdet") {
            base_tags.push("promoted_scdet".to_string());
        }
        let coarse_tr: Vec<(u64, u64, String)> = existing
            .iter()
            .filter(|a| !a.transcript.trim().is_empty())
            .map(|a| (a.start_ms, a.end_ms, a.transcript.trim().to_string()))
            .collect();
        let coarse_dur_ms = existing.iter().map(|a| a.end_ms).max().unwrap_or(60_000);

        let mut new_atoms: Vec<MediaAtom> = Vec::new();
        let mut downloaded_tmp: Option<PathBuf> = None;

        if in_ram_preferred || !cinecore_hunter::is_youtube_query_or_url(&vurl) {
            if let Ok((stream_url, dur_s)) = cinecore_hunter::resolve_remote_stream_for_scdet(&vurl) {
                let dur_ms = ((dur_s * 1000.0).round() as u64).max(coarse_dur_ms);
                if let Ok(windows) = detect_shot_windows_on_stream(&stream_url, dur_ms, max_shots_per_source) {
                    if !windows.is_empty() {
                        let spec5 = cinecore_hunter::encode_stream5_spec(&stream_url);
                        for (idx, (s_ms, e_ms)) in windows.into_iter().enumerate() {
                            let (tr, lf) = map_coarse_transcript_window(&coarse_tr, s_ms, e_ms);
                            new_atoms.push(MediaAtom {
                                atom_id: format!("{src_id}_s{:03}", idx + 1),
                                source_id: src_id.clone(),
                                source_title: title.clone(),
                                uri: String::new(),
                                kind: "video".to_string(),
                                phase: phase.clone(),
                                start_ms: s_ms,
                                end_ms: e_ms,
                                width: 1280,
                                height: 720,
                                luma: 0.5,
                                motion_energy: 0.0,
                                shot_size: ShotSize::Unknown,
                                has_lip_flap: lf,
                                transcript: tr,
                                phash: String::new(),
                                clean: true,
                                tags: base_tags.clone(),
                                thumb_path: spec5.clone(),
                                crop_zoom: 1.0,
                                virtual_url: Some(vurl.clone()),
                                ..Default::default()
                            });
                        }
                    }
                }
            }
        }

        if new_atoms.is_empty() {
            fs::create_dir_all(&promo_dir)?;
            let cache_mp4 = promo_dir.join(format!("{src_id}.mp4"));
            let dl_ok = if cinecore_hunter::is_youtube_query_or_url(&vurl) {
                cinecore_hunter::download_youtube_source_native(&vurl, &cache_mp4, 180).is_ok()
            } else {
                cinecore_hunter::net::http_download_file(&vurl, &cache_mp4, 60, Some(600_000_000)).is_ok()
                    || cinecore_hunter::download_youtube_source_native(&vurl, &cache_mp4, 180).is_ok()
            };
            if dl_ok && cache_mp4.is_file() {
                let info = probe_media(&cache_mp4)?;
                let abs = fs::canonicalize(&cache_mp4)?
                    .to_string_lossy()
                    .replace("\\\\?\\", "");
                let windows = detect_shot_windows(&cache_mp4, info, max_shots_per_source);
                for (idx, (s_ms, e_ms)) in windows.into_iter().enumerate() {
                    let (tr, lf) = map_coarse_transcript_window(&coarse_tr, s_ms, e_ms);
                    new_atoms.push(MediaAtom {
                        atom_id: format!("{src_id}_s{:03}", idx + 1),
                        source_id: src_id.clone(),
                        source_title: title.clone(),
                        uri: abs.clone(),
                        kind: "video".to_string(),
                        phase: phase.clone(),
                        start_ms: s_ms,
                        end_ms: e_ms,
                        width: info.width,
                        height: info.height,
                        luma: 0.5,
                        motion_energy: 0.0,
                        shot_size: ShotSize::Unknown,
                        has_lip_flap: lf,
                        transcript: tr,
                        phash: String::new(),
                        clean: true,
                        tags: base_tags.clone(),
                        crop_zoom: 1.0,
                        virtual_url: Some(vurl.clone()),
                        ..Default::default()
                    });
                }
                downloaded_tmp = Some(cache_mp4);
            }
        }

        if new_atoms.is_empty() {
            eprintln!("Promote skipped for {src_id}: could not resolve stream or cache");
            continue;
        }

        let mut analyzed = analyze_atoms_gpu_with_topic(
            &new_atoms,
            vault_dir,
            &vault.model_id,
            no_whisper,
            &vault.topic,
        )?;
        if drop_cache {
            if let Some(ref p) = downloaded_tmp {
                for a in &mut analyzed {
                    a.uri.clear();
                }
                let _ = fs::remove_file(p);
            }
        }
        let clean_cnt = analyzed.iter().filter(|a| a.clean).count();
        if clean_cnt == 0 {
            eprintln!("Promote kept coarse atoms for {src_id}: analyzed yielded 0 clean shots");
            continue;
        }
        for a in &mut analyzed {
            a.scene_id.clear();
        }
        vault.atoms.retain(|a| &a.source_id != src_id);
        vault.atoms.extend(analyzed);
        promoted_sources += 1;
        total_clean_added += clean_cnt;
    }

    vault.save(vault_path)?;
    Ok((promoted_sources, total_clean_added))
}

pub fn build_deep_vault(
    manifest: &SourceManifest,
    vault_dir: &Path,
    model_id: &str,
    max_shots_per_source: usize,
    no_whisper: bool,
    force_rebuild: bool,
) -> Result<VaultStore> {
    fs::create_dir_all(vault_dir)?;
    let _ingest_lock = IngestLock::acquire(vault_dir, force_rebuild)?;
    let vault_json = vault_dir.join("vault.json");
    let mut cached_by_key: HashMap<(String, u64, u64), MediaAtom> = HashMap::new();
    let mut cached_by_uri: HashMap<String, Vec<MediaAtom>> = HashMap::new();
    let mut cached_by_remote_key: HashMap<String, Vec<MediaAtom>> = HashMap::new();
    if !force_rebuild && vault_json.is_file() {
        if let Ok(existing) = VaultStore::load(&vault_json) {
            for a in existing.atoms {
                let thumb_ok = !a.thumb_path.is_empty() && Path::new(&a.thumb_path).is_file();
                let outdated=a.clean && !a.visual_samples.is_empty() && (a.story_samples.is_empty() || a.story_samples.iter().any(|s|s.expression.is_empty())) && !a.uri.is_empty() && Path::new(&a.uri).is_file();
                if !outdated && !a.embedding.is_empty() && thumb_ok && a.crop_zoom >= 1.0 {
                    if let Some(ref vurl) = a.virtual_url {
                        cached_by_remote_key.entry(vurl.clone()).or_default().push(a.clone());
                    }
                    for tag in &a.tags {
                        if let Some(msrc) = tag.strip_prefix("manifest_src:") {
                            cached_by_remote_key
                                .entry(msrc.to_string())
                                .or_default()
                                .push(a.clone());
                        }
                    }
                    cached_by_remote_key
                        .entry(a.source_id.clone())
                        .or_default()
                        .push(a.clone());
                    if !a.uri.is_empty() {
                        cached_by_uri.entry(a.uri.clone()).or_default().push(a.clone());
                        cached_by_key.insert((a.uri.clone(), a.start_ms, a.end_ms), a);
                    }
                }
            }
        }
    }

    let mut cached_atoms: Vec<MediaAtom> = Vec::new();
    let mut new_atoms: Vec<MediaAtom> = Vec::new();
    let mut virtual_internet_new = 0usize;
    let sprite_dir = vault_dir.join("virtual_sprites");

    for src in &manifest.sources {
        let trimmed_path = src.path.trim();
        if is_remote_image_url(trimmed_path) {
            if let Some(prev) = cached_by_remote_key
                .get(trimmed_path)
                .or_else(|| cached_by_remote_key.get(&src.id))
                .and_then(|v| v.first())
                .cloned()
            {
                let mut c = prev;
                c.atom_id = format!("{}_p01", src.id);
                c.source_id = src.id.clone();
                c.source_title = src.title.clone();
                c.phase = src.phase.clone();
                c.tags = src.tags.clone();
                cached_atoms.push(c);
                continue;
            }
            let ext = trimmed_path
                .split('?')
                .next()
                .and_then(|u| Path::new(u).extension())
                .and_then(|e| e.to_str())
                .filter(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp"))
                .unwrap_or("jpg");
            let dest = vault_dir.join("remote_photos").join(format!("{}.{ext}", src.id));
            if !dest.is_file() {
                if let Err(e) = cinecore_hunter::net::http_download_file(trimmed_path, &dest, 15, Some(20_000_000)) {
                    eprintln!("Skip remote photo {} ({}): {e}", src.id, trimmed_path);
                    continue;
                }
            }
            let abs = fs::canonicalize(&dest)
                .unwrap_or_else(|_| dest.clone())
                .to_string_lossy()
                .replace("\\\\?\\", "");
            let info = probe_media(&dest).unwrap_or(MediaProbe { width: 1280, height: 720, duration_ms: 0, has_audio: false });
            let mut tags = src.tags.clone();
            let origin_tag = format!("manifest_src:{}", src.id);
            if !tags.contains(&origin_tag) {
                tags.push(origin_tag);
            }
            new_atoms.push(MediaAtom {
                atom_id: format!("{}_p01", src.id),
                source_id: src.id.clone(),
                source_title: src.title.clone(),
                uri: abs,
                kind: "photo".to_string(),
                phase: src.phase.clone(),
                start_ms: 0,
                end_ms: 0,
                width: info.width,
                height: info.height,
                luma: 0.5,
                motion_energy: 0.0,
                shot_size: ShotSize::Unknown,
                has_lip_flap: false,
                transcript: String::new(),
                action_caption: String::new(),
                phash: String::new(),
                clean: true,
                tags,
                embedding: Vec::new(),
                thumb_path: String::new(),
                crop_zoom: 1.0,
                has_corner_bug: false,
                letterbox_ratio: 0.0,
                origin_packs: src.origin_packs.clone(),
                scene_id: String::new(),
                characters: Vec::new(),
                dense_labels: Vec::new(),
                virtual_url: Some(trimmed_path.to_string()),
                scene_card: None,
                context_text: src.context_text.clone(),
                ..Default::default()
            });
            continue;
        }

        if is_remote_url(trimmed_path) {
            if let Some(prev_atoms) = cached_by_remote_key
                .get(&src.id)
                .or_else(|| cached_by_remote_key.get(trimmed_path))
            {
                for mut c in prev_atoms.iter().cloned() {
                    c.phase = src.phase.clone();
                    for t in &src.tags {
                        if !c.tags.contains(t) {
                            c.tags.push(t.clone());
                        }
                    }
                    cached_atoms.push(c);
                }
                continue;
            }
            let top_n = parse_ytsearch_top(trimmed_path);
            let primary_scope = src.tags.first().map(String::as_str).unwrap_or("");
            let origin_tag = format!("manifest_src:{}", src.id);
            match cinecore_hunter::build_virtual_internet_atoms(
                trimmed_path,
                top_n,
                primary_scope,
                &src.phase,
                &sprite_dir,
                6,
                3,
            ) {
                Ok(mut v_atoms) => {
                    for va in &mut v_atoms {
                        for t in &src.tags {
                            if !va.tags.contains(t) {
                                va.tags.push(t.clone());
                            }
                        }
                        if !va.tags.contains(&origin_tag) {
                            va.tags.push(origin_tag.clone());
                        }
                    }
                    virtual_internet_new += v_atoms.len();
                    new_atoms.extend(v_atoms);
                }
                Err(e) => {
                    eprintln!("Skip remote video source {} ({}): {e}", src.id, trimmed_path);
                }
            }
            continue;
        }

        let p = Path::new(&src.path);
        if !p.is_file() {
            bail!("Source file missing: {} ({})", src.id, src.path);
        }
        let filename = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        if filename.ends_with(".partial") || filename.ends_with(".part") || filename.ends_with(".tmp")
            || filename.contains(".partial.") || filename.contains(".part.") {
            bail!("Refusing incomplete source file: {} ({})", src.id, src.path);
        }
        let abs = fs::canonicalize(p)?.to_string_lossy().replace("\\\\?\\", "");
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp");

        if is_photo {
            if let Some(mut c) = cached_by_key.get(&(abs.clone(), 0, 0)).cloned() {
                c.atom_id = format!("{}_p01", src.id);
                c.source_id = src.id.clone();
                c.source_title = src.title.clone();
                c.phase = src.phase.clone();
                c.tags = src.tags.clone();
                cached_atoms.push(c);
                continue;
            }
            let info = probe_media(p).unwrap_or(MediaProbe { width: 1280, height: 720, duration_ms: 0, has_audio: false });
            new_atoms.push(MediaAtom {
                atom_id: format!("{}_p01", src.id),
                source_id: src.id.clone(),
                source_title: src.title.clone(),
                uri: abs,
                kind: "photo".to_string(),
                phase: src.phase.clone(),
                start_ms: 0,
                end_ms: 0,
                width: info.width,
                height: info.height,
                luma: 0.5,
                motion_energy: 0.0,
                shot_size: ShotSize::Unknown,
                has_lip_flap: false,
                transcript: String::new(),
                action_caption: String::new(),
                phash: String::new(),
                clean: true,
                tags: src.tags.clone(),
                embedding: Vec::new(),
                thumb_path: String::new(),
                crop_zoom: 1.0,
                has_corner_bug: false,
                letterbox_ratio: 0.0,
                origin_packs: src.origin_packs.clone(),
                scene_id: String::new(),
                characters: Vec::new(),
                dense_labels: Vec::new(),
                virtual_url: None,
                scene_card: None,
                context_text: src.context_text.clone(),
                ..Default::default()
            });
            continue;
        }

        if max_shots_per_source == 0 {
            if let Some(prev_atoms) = cached_by_uri.get(&abs) {
                for mut c in prev_atoms.iter().cloned() {
                    c.source_id = src.id.clone();
                    c.source_title = src.title.clone();
                    c.phase = src.phase.clone();
                    c.tags = src.tags.clone();
                    for p in &src.origin_packs {
                        if !c.origin_packs.contains(p) {
                            c.origin_packs.push(p.clone());
                        }
                    }
                    cached_atoms.push(c);
                }
                continue;
            }
        }

        let info = probe_media(p)?;
        ensure!(info.duration_ms > 0, "Source has no usable duration: {}", p.display());
        ensure!(info.width >= 240 && info.height >= 240,
            "Source resolution is too small for video evidence: {} ({}x{})",
            p.display(), info.width, info.height);
        validate_video_samples(p, info.duration_ms)?;
        let sidecar_srt = p.with_extension("srt");
        let srt_cues: Vec<SrtCue> = if sidecar_srt.is_file() {
            fs::read_to_string(&sidecar_srt)
                .ok()
                .and_then(|raw| parse_srt(&raw).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let windows = detect_shot_windows(p, info, max_shots_per_source);
        for (idx, (s_ms, e_ms)) in windows.into_iter().enumerate() {
            let aid = format!("{}_s{:03}", src.id, idx + 1);
            if let Some(mut c) = cached_by_key.get(&(abs.clone(), s_ms, e_ms)).cloned() {
                c.atom_id = aid;
                c.source_id = src.id.clone();
                c.source_title = src.title.clone();
                c.phase = src.phase.clone();
                c.tags = src.tags.clone();
                for p in &src.origin_packs {
                    if !c.origin_packs.contains(p) {
                        c.origin_packs.push(p.clone());
                    }
                }
                if !srt_cues.is_empty() {
                    let (tr, lf,spans) = map_srt_to_window(&srt_cues, s_ms, e_ms);
                    if c.transcript.is_empty(){c.has_lip_flap=lf;}
                    c.transcript=tr;
                    c.dialogue_spans=spans;
                }
                cached_atoms.push(c);
                continue;
            }
            let (transcript, has_lip_flap,dialogue_spans) = map_srt_to_window(&srt_cues, s_ms, e_ms);
            new_atoms.push(MediaAtom {
                dialogue_spans,
                atom_id: aid,
                source_id: src.id.clone(),
                source_title: src.title.clone(),
                uri: abs.clone(),
                kind: "video".to_string(),
                phase: src.phase.clone(),
                start_ms: s_ms,
                end_ms: e_ms,
                width: info.width,
                height: info.height,
                luma: 0.5,
                motion_energy: 0.0,
                shot_size: ShotSize::Unknown,
                has_lip_flap,
                transcript,
                action_caption: String::new(),
                phash: String::new(),
                clean: true,
                tags: src.tags.clone(),
                embedding: Vec::new(),
                thumb_path: String::new(),
                crop_zoom: 1.0,
                has_corner_bug: false,
                letterbox_ratio: 0.0,
                origin_packs: src.origin_packs.clone(),
                scene_id: String::new(),
                characters: Vec::new(),
                dense_labels: Vec::new(),
                virtual_url: None,
                scene_card: None,
                context_text: src.context_text.clone(),
                ..Default::default()
            });
        }
    }

    println!(
        "Incremental Vault Ingest: {} cached atom(s), {} new atom(s) to analyze (virtual_internet={}).",
        cached_atoms.len(),
        new_atoms.len(),
        virtual_internet_new
    );

    let mut all_atoms = cached_atoms;
    if !new_atoms.is_empty() {
        let analyzed = analyze_atoms_gpu_with_topic(&new_atoms, vault_dir, model_id, no_whisper, &manifest.topic)?;
        all_atoms.extend(analyzed);
    }
    if !all_atoms.iter().any(|a| a.thumb_path.contains("virtual_sprites")) {
        let _ = fs::remove_dir_all(&sprite_dir);
    }

    let mut dedup_seen = std::collections::HashSet::new();
    all_atoms.retain(|a| dedup_seen.insert(a.atom_id.clone()));

    let mut video_digests: HashMap<String, VideoDigest> = HashMap::new();
    for a in &all_atoms {
        let entry = video_digests
            .entry(a.source_id.clone())
            .or_insert_with(|| VideoDigest {
                source_id: a.source_id.clone(),
                title: a.source_title.clone(),
                channel: if a.virtual_url.is_some() {
                    "Internet".to_string()
                } else {
                    "Local Vault".to_string()
                },
                duration_s: 0.0,
                summary_transcript: String::new(),
                is_remote: a.virtual_url.is_some(),
                source_url: a.virtual_url.clone().unwrap_or_default(),
                ..Default::default()
            });
        let end_s = a.end_ms as f64 / 1000.0;
        if end_s > entry.duration_s {
            entry.duration_s = end_s;
        }
        let tr = a.transcript.trim();
        if !tr.is_empty() && entry.summary_transcript.len() < 360 {
            if !entry.summary_transcript.is_empty() {
                entry.summary_transcript.push_str(" | ");
            }
            let remaining = 360usize.saturating_sub(entry.summary_transcript.len());
            let slice: String = tr.chars().take(remaining).collect();
            entry.summary_transcript.push_str(&slice);
        }
    }

    let mut store = VaultStore {
        topic: manifest.topic.clone(),
        model_id: model_id.to_string(),
        atoms: all_atoms,
        video_digests,
    };
    store.bind_source_observations(manifest)?;
    let _ = graph::build_temporal_context_graph(&mut store);
    let _ = enrich_missing_scene_cards_gpu(&mut store.atoms, vault_dir, model_id, &manifest.topic);
    let skip_story = env::var("CINECORE_SKIP_STORY_EMB").as_deref() == Ok("1");
    let has_story_text = store.atoms.iter().any(|a| {
        a.clean
            && a.story_embedding.is_empty()
            && (!a.context_text.trim().is_empty() || !a.transcript.trim().is_empty())
    });
    if !skip_story && has_story_text && (model_id.contains('/') || model_id.contains("siglip")) {
        let _ = graph::populate_story_embeddings(&mut store, vault_dir);
    }
    store.save(&vault_json)?;
    Ok(store)
}

/// Only one visual analyzer may write a vault at a time. Without this guard,
/// two agents can load the same GPU model and leave an orphaned deep_analyze
/// worker after one parent is interrupted.
struct IngestLock(PathBuf);

impl IngestLock {
    fn acquire(dir: &Path, _force_rebuild: bool) -> Result<Self> {
        let path = dir.join(".ingest.lock");
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = writeln!(file, "pid={} started={:?}", std::process::id(), SystemTime::now());
                Ok(Self(path))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = fs::metadata(&path).and_then(|m| m.modified()).ok()
                    .and_then(|t| SystemTime::now().duration_since(t).ok())
                    .is_some_and(|age| age > Duration::from_secs(2 * 60 * 60));
                if stale {
                    let _ = fs::remove_file(&path);
                    return Self::acquire(dir, false);
                }
                bail!("Vault ingest already running for {}. Wait for it to finish or inspect {}.",
                    dir.display(), path.display());
            }
            Err(e) => Err(e.into()),
        }
    }
}

impl Drop for IngestLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Decode short windows at the start, middle and tail before visual analysis.
/// A partially transferred MP4 can pass ffprobe while failing only at its tail.
/// Rejecting it here prevents corrupted frames from entering the visual vault.
fn validate_video_samples(path: &Path, duration_ms: u64) -> Result<()> {
    let mut starts = vec![0_u64];
    if duration_ms > 4_000 {
        starts.push(duration_ms / 2);
        starts.push(duration_ms.saturating_sub(2_000));
    }
    starts.sort_unstable();
    starts.dedup();
    for start in starts {
        let output = Command::new("ffmpeg")
            .arg("-nostdin").arg("-hide_banner").arg("-loglevel").arg("error")
            .arg("-xerror").arg("-ss").arg((start as f64 / 1000.0).to_string())
            .arg("-i").arg(path).arg("-map").arg("0:v:0")
            .arg("-frames:v").arg("1").arg("-f").arg("null").arg("-")
            .output()
            .with_context(|| format!("Failed to validate video {}", path.display()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("Video decode failed at {:.3}s for {}: {}",
                start as f64 / 1000.0, path.display(), stderr.trim().chars().take(240).collect::<String>());
        }
    }
    Ok(())
}

pub fn transcribe_voice_to_srt(audio_path: &Path, out_srt: &Path) -> Result<()> {
    transcribe_voice_to_srt_with_words(audio_path, out_srt, None)
}

pub fn transcribe_voice_to_srt_with_words(
    audio_path: &Path,
    out_srt: &Path,
    words_out: Option<&Path>,
) -> Result<()> {
    let mut cmd = Command::new(python_gpu_exe());
    cmd.env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "transcribe-srt", "--input"])
        .arg(audio_path)
        .args(["--output"])
        .arg(out_srt);
    if let Some(wp) = words_out {
        cmd.arg("--words-out").arg(wp);
    }
    let status = cmd
        .status()
        .context("Failed to execute deep_analyze.py --mode transcribe-srt")?;
    if !status.success() {
        bail!("deep_analyze.py --mode transcribe-srt failed with status {}", status);
    }
    Ok(())
}

pub fn enrich_vault_deep(
    vault_path: &Path,
    vlm_backend: &str,
    vlm_model: Option<&str>,
    max_atoms: usize,
) -> Result<()> {
    let mut cmd = Command::new(python_gpu_exe());
    cmd.env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "enrich-deep", "--input"])
        .arg(vault_path)
        .args(["--output"])
        .arg(vault_path)
        .args(["--vlm-backend", vlm_backend]);
    if let Some(mdl) = vlm_model {
        if !mdl.trim().is_empty() {
            cmd.args(["--vlm-model", mdl.trim()]);
        }
    }
    if max_atoms > 0 {
        cmd.args(["--max-atoms", &max_atoms.to_string()]);
    }
    let status = cmd
        .status()
        .context("Failed to execute deep_analyze.py --mode enrich-deep")?;
    if !status.success() {
        bail!("deep_analyze.py --mode enrich-deep failed with status {}", status);
    }
    Ok(())
}

pub fn run_source_hunter(args: &[String]) -> Result<String> {
    let out = Command::new(python_gpu_exe())
        .env("PYTHONUTF8", "1")
        .env("HF_HOME", hf_home_dir())
        .arg(source_hunter_script_path())
        .args(args)
        .output()
        .context("Failed to execute source_hunter.py")?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        bail!("source_hunter.py failed ({}): {}\n{}", out.status, stdout, stderr);
    }
    Ok(stdout)
}

pub fn encode_text_queries(texts: &[String], work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    fs::create_dir_all(work_dir)?;
    let in_json = work_dir.join("query_texts.json");
    let out_json = work_dir.join("query_embeddings.json");
    fs::write(&in_json, serde_json::to_string(texts)?)?;
    let status = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "texts", "--model", model_id, "--input"])
        .arg(&in_json)
        .args(["--output"])
        .arg(&out_json)
        .status()
        .context("Failed to execute deep_analyze.py --mode texts")?;
    if !status.success() {
        bail!("deep_analyze.py --mode texts failed with status {}", status);
    }
    let vecs: Vec<Vec<f32>> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
    Ok(vecs)
}

pub fn encode_image_paths(paths: &[PathBuf], work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    fs::create_dir_all(work_dir)?;
    let strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let in_json = work_dir.join("image_paths.json");
    let out_json = work_dir.join("image_embeddings.json");
    fs::write(&in_json, serde_json::to_string(&strs)?)?;
    let status = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "images", "--model", model_id, "--input"])
        .arg(&in_json)
        .args(["--output"])
        .arg(&out_json)
        .status()
        .context("Failed to execute deep_analyze.py --mode images")?;
    if !status.success() {
        bail!("deep_analyze.py --mode images failed with status {}", status);
    }
    let vecs: Vec<Vec<f32>> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
    Ok(vecs)
}

pub fn encode_blueprint_cues(bp: &DirectorBlueprint, work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    let texts: Vec<String> = bp.nodes.iter().map(|n| n.effective_cue()).collect();
    encode_text_queries(&texts, work_dir, model_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_gap_subdivides_long_scenes_and_stride_samples() {
        // 97s uncut interval [207_000, 304_000] must subdivide into natural contiguous <=16s windows (0ms gaps)
        let cuts = vec![207_000u64, 304_000u64];
        let windows = build_shot_windows_from_cuts(&cuts, 320);
        assert!(windows.len() >= 8);
        assert_eq!(windows.first().unwrap().0, 207_000);
        for pair in windows.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        assert_eq!(windows.last().unwrap().1, 304_000);

        // Stride sampling preserves both start and tail of a long movie when raw windows > cap
        let mut many_cuts = vec![1_500u64];
        for k in 1..=200u64 {
            many_cuts.push(1_500 + k * 4_500);
        }
        let sampled = build_shot_windows_from_cuts(&many_cuts, 40);
        assert_eq!(sampled.len(), 40);
        assert_eq!(sampled.first().unwrap().0, 1_500);
        assert!(sampled.last().unwrap().1 >= many_cuts[199]);
    }

    #[test]
    fn incremental_reingest_reuses_cached_video_atoms_without_probing() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("cinecore_vault_fast_reingest_{uniq}"));
        let vault_dir = root.join("vault");
        fs::create_dir_all(&vault_dir).unwrap();

        let dummy_video = root.join("cached_movie.mp4");
        fs::write(&dummy_video, b"not_a_real_mp4_so_ffprobe_would_fail_if_called").unwrap();
        let abs_vid = fs::canonicalize(&dummy_video)
            .unwrap()
            .to_string_lossy()
            .replace("\\\\?\\", "");

        let dummy_thumb = vault_dir.join("thumb_01.jpg");
        fs::write(&dummy_thumb, b"thumb_ok").unwrap();

        let pre_atom = MediaAtom {
            atom_id: "old_src_s001".into(),
            source_id: "old_src".into(),
            source_title: "Old Title".into(),
            uri: abs_vid,
            kind: "video".into(),
            phase: "then".into(),
            start_ms: 1000,
            end_ms: 5000,
            width: 1920,
            height: 1080,
            luma: 0.5,
            motion_energy: 0.1,
            shot_size: ShotSize::MS,
            has_lip_flap: false,
            transcript: "".into(),
            action_caption: "cached caption".into(),
            phash: "0123456789abcdef".into(),
            clean: true,
            tags: vec!["old".into()],
            embedding: vec![0.25, 0.75],
            thumb_path: dummy_thumb.to_string_lossy().to_string(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: "scene_007".into(),
            characters: vec!["Pan Sheng".into()],
            dense_labels: vec![],
            virtual_url: None,
            scene_card: None,
            ..Default::default()
        };
        VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![pre_atom],
            ..Default::default()
        }
        .save(&vault_dir.join("vault.json"))
        .unwrap();

        let manifest = SourceManifest {
            topic: "t".into(),
            sources: vec![cinecore_ir::SourceEntry {
                id: "renamed_src".into(),
                title: "Updated Movie".into(),
                path: dummy_video.to_string_lossy().to_string(),
                phase: "now".into(),
                tags: vec!["char_01".into(), "now".into()],
                ..Default::default()
            }],
        };

        let store = build_deep_vault(&manifest, &vault_dir, "m", 0, true, false).unwrap();
        assert_eq!(store.atoms.len(), 1);
        assert_eq!(store.atoms[0].atom_id, "old_src_s001");
        assert_eq!(store.atoms[0].source_id, "renamed_src");
        assert_eq!(store.atoms[0].source_title, "Updated Movie");
        assert_eq!(store.atoms[0].phase, "now");
        assert_eq!(store.atoms[0].tags, vec!["char_01", "now"]);
        assert_eq!(store.atoms[0].scene_id, "scene_007");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_source_classification_and_ytsearch_parsing_work() {
        assert!(is_remote_url("https://www.youtube.com/watch?v=PZseKMxDSwo"));
        assert!(is_remote_url("ytsearch2:swiss alps cow helicopter"));
        assert!(!is_remote_url(r"C:\videos\movie.mp4"));

        assert!(is_remote_image_url("https://upload.wikimedia.org/commons/a/b/cow.JPG?width=800"));
        assert!(!is_remote_image_url("https://www.youtube.com/watch?v=abc.jpg"));
        assert!(!is_remote_image_url("https://www.youtube.com/watch?v=PZseKMxDSwo"));

        assert_eq!(parse_ytsearch_top("ytsearch3:flying cow"), 3);
        assert_eq!(parse_ytsearch_top("ytsearch99:cap test"), 5);
        assert_eq!(parse_ytsearch_top("https://www.youtube.com/watch?v=PZseKMxDSwo"), 1);
    }

    #[test]
    fn filter1_triage_selects_real_doc_and_rejects_cgi_or_bts_for_promotion() {
        let mk_v = |id: &str, src: &str, title: &str, clean: bool, ftype: &str, tr: &str| MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: title.into(),
            uri: String::new(),
            kind: "video".into(),
            phase: "now".into(),
            start_ms: 0,
            end_ms: 5000,
            clean,
            transcript: tr.into(),
            virtual_url: Some(format!("https://example.com/{src}.mp4")),
            scene_card: Some(cinecore_ir::SceneCard {
                footage_type: ftype.into(),
                aesthetic_score: 7.5,
                vlm_verified_clean: clean,
                ..Default::default()
            }),
            ..Default::default()
        };

        let vault = VaultStore {
            topic: "cyber scam".into(),
            model_id: "m".into(),
            atoms: vec![
                // Rejected by Filter 1: gameplay_or_cgi
                mk_v("j1", "vyt_cgi", "Deep Work Cyber UI", true, "gameplay_or_cgi", "scam"),
                mk_v("j2", "vyt_cgi", "Deep Work Cyber UI", true, "gameplay_or_cgi", "scam"),
                // Rejected by Filter 1: behind_the_scenes
                mk_v("b1", "vyt_bts", "Making Film Crew", true, "behind_the_scenes", "scam"),
                mk_v("b2", "vyt_bts", "Making Film Crew", true, "behind_the_scenes", "scam"),
                // Rejected by Filter 1: too few clean atoms (< 2)
                mk_v("l1", "vyt_low", "Compound Footage", true, "documentary_real", "scam"),
                mk_v("l2", "vyt_low", "Compound Footage", false, "documentary_real", ""),
                // Passing Winner: clean real documentary matching blueprint cue
                mk_v("w1", "vyt_doc", "Myanmar Scam Compound Investigation", true, "documentary_real", "workers trafficked in cyber compound"),
                mk_v("w2", "vyt_doc", "Myanmar Scam Compound Investigation", true, "documentary_real", "armed guards"),
            ],
            ..Default::default()
        };

        let mut bp = DirectorBlueprint::default();
        bp.nodes.push(cinecore_ir::StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 4000,
            narration: "Workers trafficked inside Myanmar scam compound".into(),
            ..Default::default()
        });

        let picked = select_top_internet_sources_for_promotion(&vault, Some(&bp), 3);
        assert_eq!(picked, vec!["vyt_doc".to_string()]);
    }

    #[test]
    fn test_global_vault_compounding_sync_and_offline_catalog_import_search() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("cinecore_gv_test_{uniq}"));
        let gdir = root.join("global_vault");
        fs::create_dir_all(&root).unwrap();
        let dummy_media = root.join("cockpit.mp4");
        fs::write(&dummy_media, b"FAKE_MP4").unwrap();

        let mut a1 = MediaAtom {
            atom_id: "atom_cockpit_1".into(),
            source_id: "src_doc_1".into(),
            source_title: "MH370 Cockpit Radar Analysis".into(),
            uri: dummy_media.to_string_lossy().into_owned(),
            kind: "video".into(),
            phase: "past".into(),
            start_ms: 1000,
            end_ms: 5000,
            clean: true,
            transcript: "military radar tracked aircraft turning west".into(),
            detected_objects: vec![cinecore_ir::DetectedObject {
                label: "cockpit radar".into(),
                score: 0.92,
                bbox: [0.2, 0.2, 0.5, 0.5],
            }],
            ..Default::default()
        };
        a1.tags = vec!["radar".into(), "aviation".into()];
        a1.origin_packs = vec!["pack_radar".into()];
        let mut a_dirty = a1.clone();
        a_dirty.atom_id = "atom_dirty".into();
        a_dirty.clean = false;

        let vs = VaultStore {
            topic: "MH370 mystery".into(),
            model_id: "siglip2".into(),
            atoms: vec![a1, a_dirty],
            ..Default::default()
        };

        let stats = sync_project_to_global_vault(&vs, &gdir).unwrap();
        assert_eq!(stats.added, 1, "Only clean atoms should sync to global vault");
        assert_eq!(stats.total_global_atoms, 1);

        let hits = query_global_vault(&gdir, "cockpit radar west", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].atom_id, "atom_cockpit_1");

        // Import Panda-70M TSV + Archive JSONL into Offline Catalog
        let tsv_path = root.join("panda_sample.tsv");
        fs::write(
            &tsv_path,
            "videoID\turl\ttimestamp\tcaption\nvid01\thttps://example.org/cockpit.mp4\t[12.5, 18.0]\t['pilot inside cockpit checking radar screen']\n",
        )
        .unwrap();
        let n_tsv = import_offline_catalog(&tsv_path, "panda70m", &gdir).unwrap();
        assert_eq!(n_tsv, 1);

        let jsonl_path = root.join("archive_sample.jsonl");
        fs::write(
            &jsonl_path,
            "{\"identifier\":\"ia_01\",\"title\":\"Boeing 777 Cockpit Footage\",\"description\":\"archival radar sweep\",\"url\":\"https://archive.org/download/ia_01/clip.mp4\"}\n",
        )
        .unwrap();
        let n_js = import_offline_catalog(&jsonl_path, "archive", &gdir).unwrap();
        assert_eq!(n_js, 1);

        let cat_hits = query_offline_catalog(&gdir, "cockpit radar", 5).unwrap();
        assert_eq!(cat_hits.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_global_vault_hybrid_semantic_recall_with_zero_lexical_overlap() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("cinecore_gv_hybrid_{uniq}"));
        let gdir = root.join("global_vault");
        fs::create_dir_all(&root).unwrap();
        let dummy_media = root.join("emergency.mp4");
        fs::write(&dummy_media, b"FAKE_MP4").unwrap();

        let atom_match = MediaAtom {
            atom_id: "atom_sem_match".into(),
            source_id: "src_1".into(),
            source_title: "Cockpit Emergency Procedures".into(),
            uri: dummy_media.to_string_lossy().into_owned(),
            kind: "video".into(),
            clean: true,
            embedding: vec![0.92, 0.39, 0.0, 0.0],
            story_embedding: vec![0.88, 0.47, 0.0, 0.0],
            ..Default::default()
        };
        let atom_other = MediaAtom {
            atom_id: "atom_sem_other".into(),
            source_id: "src_2".into(),
            source_title: "Calm Ocean Waves".into(),
            uri: dummy_media.to_string_lossy().into_owned(),
            kind: "video".into(),
            clean: true,
            embedding: vec![0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        };

        let vs = VaultStore {
            topic: "aviation".into(),
            model_id: "siglip2".into(),
            atoms: vec![atom_other, atom_match],
            ..Default::default()
        };
        sync_project_to_global_vault(&vs, &gdir).unwrap();

        // Cross-lingual Vietnamese query shares 0 English tokens -> lexical-only returns 0, hybrid recalls atom_sem_match
        let lex_only = query_global_vault(&gdir, "phi cong hoang loan", 5).unwrap();
        assert!(lex_only.is_empty());

        let q_emb = vec![1.0f32, 0.0, 0.0, 0.0];
        let hybrid = query_global_vault_with_embedding(&gdir, "phi cong hoang loan", Some(&q_emb), 5).unwrap();
        assert_eq!(hybrid.len(), 1);
        assert_eq!(hybrid[0].atom_id, "atom_sem_match");

        let _ = fs::remove_dir_all(&root);
    }
}

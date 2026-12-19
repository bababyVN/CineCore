use crate::{
    cosine_sim_f32, enrich_missing_scene_cards_gpu, infer_fallback_scene_card, map_srt_to_window,
    probe_media, python_gpu_exe, transcribe_voice_to_srt,
};
use anyhow::{bail, Context, Result};
use cinecore_ir::{
    parse_srt, FilmScene, FilmStoryBible, MediaAtom, QuoteHighlight, SceneCard, ShotSize, SrtCue,
    VaultStore, VideoDigest,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

fn format_mm_ss(ms: u64) -> String {
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

fn clean_file_stem(uri: &str) -> String {
    Path::new(uri)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("source")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

fn dominant_str<'a>(items: impl IntoIterator<Item = &'a str>, default: &str) -> String {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for it in items {
        let s = it.trim();
        if !s.is_empty() {
            *counts.entry(s).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(k, _)| k.to_string())
        .unwrap_or_else(|| default.to_string())
}

fn summarize_scene_5d(atoms: &[MediaAtom], indices: &[usize]) -> (String, String, String, String) {
    let emotion = dominant_str(
        indices
            .iter()
            .filter_map(|&i| atoms[i].scene_card.as_ref()?.vibes.first().map(String::as_str)),
        "neutral",
    );
    let color_mood = dominant_str(
        indices
            .iter()
            .filter_map(|&i| atoms[i].scene_card.as_ref().map(|c| c.color_mood.as_str())),
        "",
    );
    let footage_type = dominant_str(
        indices
            .iter()
            .filter_map(|&i| atoms[i].scene_card.as_ref().map(|c| c.footage_type.as_str())),
        "",
    );
    let comp = dominant_str(
        indices
            .iter()
            .filter_map(|&i| atoms[i].scene_card.as_ref().map(|c| c.composition.as_str())),
        "",
    );
    let cam = dominant_str(
        indices
            .iter()
            .filter_map(|&i| atoms[i].scene_card.as_ref().map(|c| c.camera_movement.as_str())),
        "",
    );
    let mut shots: Vec<&'static str> = Vec::new();
    let mut q_sum = 0.0f32;
    let mut q_n = 0usize;
    for &i in indices {
        let ss = match atoms[i].shot_size {
            ShotSize::CU => "CU",
            ShotSize::MS => "MS",
            ShotSize::WS => "WS",
            ShotSize::Unknown => "",
        };
        if !ss.is_empty() && !shots.contains(&ss) {
            shots.push(ss);
        }
        if let Some(ref sc) = atoms[i].scene_card {
            if sc.aesthetic_score > 0.0 {
                q_sum += sc.aesthetic_score;
                q_n += 1;
            }
        }
    }
    let mut parts: Vec<String> = Vec::new();
    if !shots.is_empty() {
        parts.push(shots.join("/"));
    }
    if !comp.is_empty() {
        parts.push(comp);
    }
    if !cam.is_empty() {
        parts.push(cam);
    }
    if q_n > 0 {
        parts.push(format!("Q={:.1}", q_sum / q_n as f32));
    }
    (emotion, color_mood, footage_type, parts.join(" | "))
}

fn trunc_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.replace('\r', " ").replace('\n', " ");
    let compact: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= max_chars {
        compact
    } else {
        let mut out: String = compact.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Resolve the best existing on-disk visual thumbnail for any local or 0-MB Internet MediaAtom.
pub fn atom_visual_thumb(a: &MediaAtom) -> Option<&str> {
    if !a.thumb_path.is_empty()
        && !a.thumb_path.starts_with("sprite:")
        && Path::new(&a.thumb_path).is_file()
    {
        return Some(a.thumb_path.as_str());
    }
    if !a.filmstrip_path.is_empty() && Path::new(&a.filmstrip_path).is_file() {
        return Some(a.filmstrip_path.as_str());
    }
    if a.is_photo() && !a.uri.is_empty() && Path::new(&a.uri).is_file() {
        return Some(a.uri.as_str());
    }
    None
}

/// Classify atom provenance badge for Universal Story Bible display & scene hints.
pub fn atom_source_badge(a: &MediaAtom) -> &'static str {
    if a.is_photo() {
        let is_web_photo = a.virtual_url.is_some()
            || a.tags.iter().any(|t| {
                matches!(
                    t.to_ascii_lowercase().as_str(),
                    "wikimedia" | "openverse" | "web" | "news" | "duckduckgo" | "cc" | "wikipedia"
                )
            });
        if is_web_photo {
            "WEB PHOTO"
        } else {
            "PHOTO"
        }
    } else if a.virtual_url.is_some() && a.uri.is_empty() {
        if a.source_id.starts_with("vyt_") {
            "YT 0-MB"
        } else {
            "WEB 0-MB"
        }
    } else if a.virtual_url.is_some() {
        "WEB CLIP"
    } else {
        "LOCAL"
    }
}

/// Pure Rust greedy cosine clustering over CU/MS visual embeddings across local videos,
/// 0-MB Internet video atoms, and portrait web photos to identify recurring characters/entities.
pub fn cluster_subjects(
    atoms: &mut [MediaAtom],
    sim_threshold: f32,
    min_cluster_size: usize,
    max_clusters: usize,
) -> HashMap<String, String> {
    // Idempotent re-cluster: drop prior auto-labels while keeping human-named characters.
    for a in atoms.iter_mut() {
        a.characters.retain(|c| !c.starts_with("CHAR_"));
    }

    let candidates: Vec<usize> = atoms
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.clean
                && !a.embedding.is_empty()
                && ((!a.is_photo() && matches!(a.shot_size, ShotSize::CU | ShotSize::MS))
                    || (!a.is_photo()
                        && a.virtual_url.is_some()
                        && matches!(a.shot_size, ShotSize::Unknown))
                    || (a.is_photo() && matches!(a.shot_size, ShotSize::CU | ShotSize::MS)))
        })
        .map(|(i, _)| i)
        .collect();

    struct Cluster {
        centroid: Vec<f32>,
        members: Vec<usize>,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for idx in candidates {
        let emb = &atoms[idx].embedding;
        let mut best_c = None;
        let mut best_sim = sim_threshold;
        for (c_i, cl) in clusters.iter().enumerate() {
            let s = cosine_sim_f32(emb, &cl.centroid);
            if s >= best_sim {
                best_sim = s;
                best_c = Some(c_i);
            }
        }
        if let Some(ci) = best_c {
            let cl = &mut clusters[ci];
            let n = cl.members.len() as f32;
            for (d, val) in cl.centroid.iter_mut().enumerate() {
                if d < emb.len() {
                    *val = (*val * n + emb[d]) / (n + 1.0);
                }
            }
            let norm: f32 = cl.centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for val in &mut cl.centroid {
                    *val /= norm;
                }
            }
            cl.members.push(idx);
        } else {
            clusters.push(Cluster {
                centroid: emb.clone(),
                members: vec![idx],
            });
        }
    }

    clusters.retain(|c| c.members.len() >= min_cluster_size);
    clusters.sort_by(|a, b| b.members.len().cmp(&a.members.len()));
    clusters.truncate(max_clusters);

    let mut char_map = HashMap::new();
    for (k, cl) in clusters.into_iter().enumerate() {
        let label = format!("CHAR_{:02}", k + 1);
        char_map.insert(label.clone(), format!("Unlabeled Character {:02}", k + 1));
        for a_idx in cl.members {
            if !atoms[a_idx].characters.contains(&label) {
                atoms[a_idx].characters.push(label.clone());
            }
        }
    }
    char_map
}

/// Pure Rust hierarchical scene segmentation across local videos, 0-MB Internet streams,
/// and web/local photo collections (`photo_scene_001..`).
pub fn segment_atoms_into_scenes(
    atoms: &mut [MediaAtom],
    srt_by_uri: &HashMap<String, Vec<SrtCue>>,
    max_scenes: usize,
) -> Vec<FilmScene> {
    let mut by_source: HashMap<String, Vec<usize>> = HashMap::new();
    let mut photo_indices: Vec<usize> = Vec::new();
    for (idx, a) in atoms.iter().enumerate() {
        if !a.clean {
            continue;
        }
        if a.is_photo() {
            photo_indices.push(idx);
        } else {
            by_source.entry(a.source_id.clone()).or_default().push(idx);
        }
    }

    let mut src_keys: Vec<String> = by_source.keys().cloned().collect();
    src_keys.sort();

    // Estimate target max atoms/scene if max_scenes is tight
    let total_vid_atoms: usize = by_source.values().map(Vec::len).sum();
    let max_atoms_per_scene = if max_scenes > 0 && total_vid_atoms > max_scenes * 8 {
        (total_vid_atoms / max_scenes).clamp(8, 22)
    } else {
        12
    };

    let mut raw_groups: Vec<(String, Vec<usize>)> = Vec::new();
    for src_id in src_keys {
        let mut idxs = by_source.remove(&src_id).unwrap_or_default();
        idxs.sort_by_key(|&i| atoms[i].start_ms);
        if idxs.is_empty() {
            continue;
        }
        let mut cur_group: Vec<usize> = vec![idxs[0]];
        for &a_idx in idxs.iter().skip(1) {
            let prev_idx = *cur_group.last().unwrap();
            let first_idx = cur_group[0];
            let gap_ms = atoms[a_idx].start_ms.saturating_sub(atoms[prev_idx].end_ms);
            let span_ms = atoms[a_idx].end_ms.saturating_sub(atoms[first_idx].start_ms);
            let vis_sim = cosine_sim_f32(&atoms[prev_idx].embedding, &atoms[a_idx].embedding);
            let visual_cut = !atoms[prev_idx].embedding.is_empty()
                && !atoms[a_idx].embedding.is_empty()
                && cur_group.len() >= 3
                && vis_sim < 0.62;

            if cur_group.len() >= max_atoms_per_scene || span_ms >= 75_000 || gap_ms > 12_000 || visual_cut {
                raw_groups.push((src_id.clone(), cur_group));
                cur_group = vec![a_idx];
            } else {
                cur_group.push(a_idx);
            }
        }
        if !cur_group.is_empty() {
            raw_groups.push((src_id, cur_group));
        }
    }

    // Pass A: Video scenes (local + 0-MB Internet streams) -> scene_001..scene_N
    let mut scenes = Vec::with_capacity(raw_groups.len() + 8);
    for (s_idx, (src_id, atom_indices)) in raw_groups.into_iter().enumerate() {
        let scene_id = format!("scene_{:03}", s_idx + 1);
        let start_ms = atom_indices.iter().map(|&i| atoms[i].start_ms).min().unwrap_or(0);
        let end_ms = atom_indices.iter().map(|&i| atoms[i].end_ms).max().unwrap_or(start_ms);
        let first_atom = &atoms[atom_indices[0]];
        let uri = first_atom.uri.clone();
        let badge = atom_source_badge(first_atom);
        let src_title = trunc_chars(
            if first_atom.source_title.trim().is_empty() {
                &src_id
            } else {
                &first_atom.source_title
            },
            72,
        );
        let location_hint = format!("[{badge}] {src_title}");

        let mut chars_seen: Vec<String> = Vec::new();
        let mut atom_ids: Vec<String> = Vec::new();
        for &i in &atom_indices {
            atoms[i].scene_id = scene_id.clone();
            atom_ids.push(atoms[i].atom_id.clone());
            for ch in &atoms[i].characters {
                if !chars_seen.contains(ch) {
                    chars_seen.push(ch.clone());
                }
            }
        }

        let mut dialogue_parts: Vec<String> = Vec::new();
        let mut quotes: Vec<QuoteHighlight> = Vec::new();
        if let Some(cues) = srt_by_uri.get(&uri) {
            for c in cues {
                if c.end_ms > start_ms && c.start_ms < end_ms {
                    let t = c.text.trim();
                    if !t.is_empty() {
                        dialogue_parts.push(t.to_string());
                        let cdur = c.end_ms.saturating_sub(c.start_ms);
                        if (1800..=5500).contains(&cdur) && quotes.len() < 3 && t.len() >= 8 {
                            quotes.push(QuoteHighlight {
                                start_ms: c.start_ms,
                                end_ms: c.end_ms,
                                text: t.to_string(),
                                speaker: chars_seen.first().cloned().unwrap_or_default(),
                            });
                        }
                    }
                }
            }
        } else {
            for &i in &atom_indices {
                let t = atoms[i].transcript.trim().to_string();
                if !t.is_empty() && !dialogue_parts.iter().any(|p| p == &t) {
                    dialogue_parts.push(t.clone());
                    let adur = atoms[i].duration_ms();
                    if (1500..=8000).contains(&adur) && quotes.len() < 3 && t.len() >= 12 {
                        quotes.push(QuoteHighlight {
                            start_ms: atoms[i].start_ms,
                            end_ms: atoms[i].end_ms,
                            text: t,
                            speaker: atoms[i]
                                .characters
                                .first()
                                .or_else(|| chars_seen.first())
                                .cloned()
                                .unwrap_or_default(),
                        });
                    }
                }
            }
        }

        let (emotional_tone, color_mood, footage_type, composition_summary) =
            summarize_scene_5d(atoms, &atom_indices);
        scenes.push(FilmScene {
            scene_id,
            source_id: src_id,
            start_ms,
            end_ms,
            location_hint,
            characters: chars_seen,
            srt_dialogue: dialogue_parts.join(" | "),
            summary: String::new(),
            emotional_tone,
            quote_highlights: quotes,
            atom_ids,
            keyframe_sheet_path: String::new(),
            color_mood,
            composition_summary,
            footage_type,
        });
    }

    // Pass B: Clean Web & Local Photos -> Thematic Visual Scenes `photo_scene_001..`
    if !photo_indices.is_empty() {
        struct PhotoCluster {
            centroid: Vec<f32>,
            members: Vec<usize>,
        }
        let mut p_clusters: Vec<PhotoCluster> = Vec::new();
        let mut fallback_buckets: HashMap<(String, String), Vec<usize>> = HashMap::new();

        for idx in photo_indices {
            let emb = &atoms[idx].embedding;
            if emb.is_empty() {
                let tag = atoms[idx]
                    .tags
                    .iter()
                    .find(|t| !matches!(t.as_str(), "wikimedia" | "openverse" | "photo" | "cc" | "web"))
                    .cloned()
                    .unwrap_or_else(|| "general".to_string());
                fallback_buckets
                    .entry((atoms[idx].phase.clone(), tag))
                    .or_default()
                    .push(idx);
                continue;
            }
            let mut best_c = None;
            let mut best_sim = 0.72f32;
            for (ci, cl) in p_clusters.iter().enumerate() {
                if cl.members.len() >= 8 {
                    continue;
                }
                let s = cosine_sim_f32(emb, &cl.centroid);
                if s >= best_sim {
                    best_sim = s;
                    best_c = Some(ci);
                }
            }
            if let Some(ci) = best_c {
                let cl = &mut p_clusters[ci];
                let n = cl.members.len() as f32;
                for (d, val) in cl.centroid.iter_mut().enumerate() {
                    if d < emb.len() {
                        *val = (*val * n + emb[d]) / (n + 1.0);
                    }
                }
                let norm: f32 = cl.centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
                if norm > 1e-6 {
                    for val in &mut cl.centroid {
                        *val /= norm;
                    }
                }
                cl.members.push(idx);
            } else {
                p_clusters.push(PhotoCluster {
                    centroid: emb.clone(),
                    members: vec![idx],
                });
            }
        }

        let mut photo_groups: Vec<Vec<usize>> = p_clusters.into_iter().map(|c| c.members).collect();
        let mut fb_keys: Vec<(String, String)> = fallback_buckets.keys().cloned().collect();
        fb_keys.sort();
        for k in fb_keys {
            if let Some(list) = fallback_buckets.remove(&k) {
                for chunk in list.chunks(8) {
                    photo_groups.push(chunk.to_vec());
                }
            }
        }

        for (p_idx, members) in photo_groups.into_iter().enumerate() {
            let scene_id = format!("photo_scene_{:03}", p_idx + 1);
            let has_web = members.iter().any(|&i| atom_source_badge(&atoms[i]) == "WEB PHOTO");
            let source_id = if has_web {
                "web_photos".to_string()
            } else {
                "local_photos".to_string()
            };
            let first_title = trunc_chars(&atoms[members[0]].source_title, 60);
            let badge_hdr = if has_web { "WEB PHOTOS" } else { "LOCAL PHOTOS" };
            let location_hint = format!("[{badge_hdr} x{}] {first_title}", members.len());

            let mut chars_seen: Vec<String> = Vec::new();
            let mut atom_ids: Vec<String> = Vec::new();
            let mut topic_parts: Vec<String> = Vec::new();

            for &i in &members {
                atoms[i].scene_id = scene_id.clone();
                atom_ids.push(atoms[i].atom_id.clone());
                for ch in &atoms[i].characters {
                    if !chars_seen.contains(ch) {
                        chars_seen.push(ch.clone());
                    }
                }
                let ttl = trunc_chars(&atoms[i].source_title, 48);
                if !ttl.is_empty() && !topic_parts.iter().any(|p| p == &ttl) && topic_parts.len() < 5 {
                    topic_parts.push(ttl);
                }
            }
            let preview = trunc_chars(&topic_parts.join(" | "), 240);

            let (emotional_tone, color_mood, mut footage_type, composition_summary) =
                summarize_scene_5d(atoms, &members);
            if footage_type.is_empty() {
                footage_type = "archival_photo".to_string();
            }
            scenes.push(FilmScene {
                scene_id,
                source_id,
                start_ms: 0,
                end_ms: 0,
                location_hint,
                characters: chars_seen,
                srt_dialogue: preview,
                summary: String::new(),
                emotional_tone,
                quote_highlights: Vec::new(),
                atom_ids,
                keyframe_sheet_path: String::new(),
                color_mood,
                composition_summary,
                footage_type,
            });
        }
    }

    scenes
}

/// Select up to `max_picks` maximally visually distinct atoms inside a scene via
/// Farthest-Point Sampling (Max-Min cosine distance) + speech/motion salience bonus,
/// then restore chronological order so mid-scene cuts and narrative twists are never missed.
pub fn pick_diverse_scene_atoms<'a>(
    atom_ids: &[String],
    atom_by_id: &HashMap<&str, &'a MediaAtom>,
    max_picks: usize,
) -> Vec<&'a MediaAtom> {
    let candidates: Vec<&'a MediaAtom> = atom_ids
        .iter()
        .filter_map(|aid| atom_by_id.get(aid.as_str()).copied())
        .filter(|a| atom_visual_thumb(a).is_some())
        .collect();
    let n = candidates.len();
    if n == 0 || max_picks == 0 {
        return Vec::new();
    }
    if n <= max_picks {
        return candidates;
    }

    let has_embs = candidates.iter().all(|a| !a.embedding.is_empty());
    let mut picked_positions: Vec<usize> = Vec::with_capacity(max_picks);

    if has_embs {
        picked_positions.push(0);
        let mut is_picked = vec![false; n];
        is_picked[0] = true;

        while picked_positions.len() < max_picks {
            let mut best_pos = None;
            let mut best_score = f32::NEG_INFINITY;
            for (pos, cand) in candidates.iter().enumerate() {
                if is_picked[pos] {
                    continue;
                }
                let max_sim = picked_positions
                    .iter()
                    .map(|&pi| cosine_sim_f32(&cand.embedding, &candidates[pi].embedding))
                    .fold(f32::NEG_INFINITY, f32::max);
                let mut novelty = 1.0 - max_sim;
                if !cand.transcript.trim().is_empty() {
                    novelty += 0.06;
                }
                if cand.motion_energy >= 0.08 {
                    novelty += 0.04;
                }
                if novelty > best_score {
                    best_score = novelty;
                    best_pos = Some(pos);
                }
            }
            if let Some(bp) = best_pos {
                is_picked[bp] = true;
                picked_positions.push(bp);
            } else {
                break;
            }
        }
        picked_positions.sort_unstable();
    } else {
        for i in 0..max_picks {
            let pos = (i * (n - 1)) / (max_picks - 1).max(1);
            if picked_positions.last().copied() != Some(pos) {
                picked_positions.push(pos);
            }
        }
    }

    picked_positions.into_iter().map(|p| candidates[p]).collect()
}

fn render_storyboard_sheets(
    bible: &mut FilmStoryBible,
    vault: &VaultStore,
    sheets_dir: &Path,
) -> Result<()> {
    fs::create_dir_all(sheets_dir)?;
    let atom_by_id: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();

    let mut scene_rows = Vec::new();
    for sc in &bible.scenes {
        let picked = pick_diverse_scene_atoms(&sc.atom_ids, &atom_by_id, 6);
        let mut thumbs: Vec<String> = Vec::new();
        for a in picked {
            if let Some(tp) = atom_visual_thumb(a) {
                if !thumbs.iter().any(|x| x == tp) {
                    thumbs.push(tp.to_string());
                }
            }
        }
        let time_range = if sc.scene_id.starts_with("photo_scene_") {
            format!("PHOTOS x{}", sc.atom_ids.len())
        } else {
            format!(
                "{} - {} ({} shots)",
                format_mm_ss(sc.start_ms),
                format_mm_ss(sc.end_ms),
                sc.atom_ids.len()
            )
        };
        let mut meta_parts: Vec<String> = Vec::new();
        if !sc.emotional_tone.is_empty() {
            meta_parts.push(sc.emotional_tone.clone());
        }
        if !sc.color_mood.is_empty() {
            meta_parts.push(sc.color_mood.clone());
        }
        if !sc.footage_type.is_empty() {
            meta_parts.push(sc.footage_type.clone());
        }
        scene_rows.push(serde_json::json!({
            "scene_id": sc.scene_id,
            "source_id": sc.source_id,
            "location": trunc_chars(&sc.location_hint, 52),
            "time_range": time_range,
            "chars": sc.characters.join(", "),
            "meta_5d": trunc_chars(&meta_parts.join(" | "), 54),
            "comp": trunc_chars(&sc.composition_summary, 54),
            "dialogue": sc.srt_dialogue.chars().take(130).collect::<String>(),
            "thumbs": thumbs,
        }));
    }

    let mut char_rows = Vec::new();
    let mut char_keys: Vec<String> = bible.character_map.keys().cloned().collect();
    char_keys.sort();
    for ck in char_keys {
        let mut thumbs = Vec::new();
        for a in &vault.atoms {
            if a.characters.contains(&ck) {
                if let Some(tp) = atom_visual_thumb(a) {
                    if !thumbs.iter().any(|x| x == tp) {
                        thumbs.push(tp.to_string());
                        if thumbs.len() >= 4 {
                            break;
                        }
                    }
                }
            }
        }
        if !thumbs.is_empty() {
            char_rows.push(serde_json::json!({
                "char_id": ck,
                "name": bible.character_map.get(&ck).cloned().unwrap_or_default(),
                "thumbs": thumbs,
            }));
        }
    }

    let spec = serde_json::json!({
        "film_title": bible.film_title,
        "scenes": scene_rows,
        "characters": char_rows,
        "sheets_dir": sheets_dir.to_string_lossy().to_string(),
    });
    let spec_path = sheets_dir.join("_render_spec.json");
    let map_out_path = sheets_dir.join("_sheet_map.json");
    fs::write(&spec_path, serde_json::to_string_pretty(&spec)?)?;

    // Minimal PIL sheet compositor
    let py_script = r#"
import json, math, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

spec = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
out_map = Path(sys.argv[2])
sdir = Path(spec['sheets_dir'])

def pick_font(candidates, size):
    for fp in candidates:
        if Path(fp).is_file():
            try:
                return ImageFont.truetype(fp, size)
            except Exception:
                pass
    return ImageFont.load_default()

font_b = pick_font([
    'C:/Windows/Fonts/msyhbd.ttc',
    'C:/Windows/Fonts/msyh.ttc',
    'C:/Windows/Fonts/simhei.ttf',
    'C:/Windows/Fonts/arialbd.ttf',
    'C:/Windows/Fonts/arial.ttf',
], 15)
font_s = pick_font([
    'C:/Windows/Fonts/msyh.ttc',
    'C:/Windows/Fonts/simhei.ttf',
    'C:/Windows/Fonts/arial.ttf',
], 13)

def safe_text(s):
    return (s or '').replace('\r', ' ').replace('\n', ' ').strip()

def open_clean_tile(tp):
    im = Image.open(tp).convert('RGB')
    w, h = im.size
    if w >= 300 and h > 0 and (w / float(h)) >= 3.2:
        im = im.crop((w // 3, 0, (2 * w) // 3, h))
    return im.resize((tw, th), Image.Resampling.LANCZOS)

scene_to_sheet = {}
scenes = spec.get('scenes', [])
per_sheet = 6
tw, th = 240, 135
row_h = max(th + 24, 162)
lw = 385
sheet_w = lw + 6 * (tw + 6) + 20
total_sheets = math.ceil(len(scenes) / per_sheet) if scenes else 0

for sh_i in range(total_sheets):
    batch = scenes[sh_i * per_sheet : (sh_i + 1) * per_sheet]
    if not batch:
        continue
    sh_h = 40 + len(batch) * row_h + 12
    canvas = Image.new('RGB', (sheet_w, sh_h), (18, 20, 26))
    draw = ImageDraw.Draw(canvas)
    draw.text((14, 10), safe_text(f"Universal 5D Story Bible {sh_i+1}/{total_sheets} | {spec.get('film_title','')}"), fill=(248, 196, 62), font=font_b)
    for r, sc in enumerate(batch):
        y = 40 + r * row_h
        draw.line([(10, y - 6), (sheet_w - 10, y - 6)], fill=(42, 46, 58), width=1)
        hdr = safe_text(f"{sc['scene_id']} [{sc['time_range']}] ({sc['source_id']})")
        draw.text((14, y + 2), hdr[:46], fill=(255, 220, 110), font=font_b)
        loc_txt = safe_text(sc.get('location', ''))
        y_off = y + 22
        if loc_txt:
            draw.text((14, y_off), loc_txt[:48], fill=(120, 235, 190), font=font_s)
            y_off += 17
        meta_5d = safe_text(sc.get('meta_5d', ''))
        if meta_5d:
            draw.text((14, y_off), meta_5d[:48], fill=(255, 175, 130), font=font_s)
            y_off += 17
        comp_txt = safe_text(sc.get('comp', ''))
        if comp_txt:
            draw.text((14, y_off), comp_txt[:48], fill=(175, 195, 255), font=font_s)
            y_off += 17
        draw.text((14, y_off), safe_text(f"Chars: {sc['chars'] or 'none'}")[:48], fill=(150, 220, 255), font=font_s)
        y_off += 18
        dlg = safe_text(sc.get('dialogue', ''))
        max_lines = max(1, (y + row_h - 8 - y_off) // 17)
        for li, chunk in enumerate([dlg[k:k+34] for k in range(0, min(len(dlg), max_lines * 34), 34)][:max_lines]):
            draw.text((14, y_off + li * 17), chunk, fill=(215, 220, 230), font=font_s)
        for ci, tp in enumerate(sc.get('thumbs', [])[:6]):
            x = lw + ci * (tw + 6)
            try:
                im = open_clean_tile(tp)
                canvas.paste(im, (x, y))
            except Exception:
                pass
            draw.rectangle([(x, y), (x + tw, y + th)], outline=(75, 82, 100), width=1)
        out_jpg = sdir / f"scene_sheet_{sh_i+1:02d}.jpg"
        scene_to_sheet[sc['scene_id']] = str(out_jpg)
    out_jpg = sdir / f"scene_sheet_{sh_i+1:02d}.jpg"
    canvas.save(out_jpg, quality=88)

chars = spec.get('characters', [])
if chars:
    ch_h = 40 + len(chars) * (th + 16) + 12
    c_canvas = Image.new('RGB', (220 + 4 * (tw + 8) + 20, ch_h), (18, 20, 26))
    c_draw = ImageDraw.Draw(c_canvas)
    c_draw.text((14, 10), safe_text(f"Subject / Character Cast ({len(chars)} clusters) | {spec.get('film_title','')}"), fill=(248, 196, 62), font=font_b)
    for r, ch in enumerate(chars):
        y = 40 + r * (th + 16)
        c_draw.text((14, y + 8), safe_text(ch['char_id']), fill=(255, 220, 110), font=font_b)
        c_draw.text((14, y + 32), safe_text(ch.get('name',''))[:28], fill=(200, 210, 220), font=font_s)
        for ci, tp in enumerate(ch.get('thumbs', [])[:4]):
            x = 220 + ci * (tw + 8)
            try:
                im = open_clean_tile(tp)
                c_canvas.paste(im, (x, y))
            except Exception:
                pass
    c_canvas.save(sdir / "character_cast_sheet.jpg", quality=88)

out_map.write_text(json.dumps(scene_to_sheet), encoding='utf-8')
"#;

    let out = Command::new(python_gpu_exe())
        .arg("-c")
        .arg(py_script)
        .arg(&spec_path)
        .arg(&map_out_path)
        .output()
        .context("Failed to render story bible sheets")?;
    if !out.status.success() {
        bail!("Storyboard sheet render failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    if map_out_path.is_file() {
        let map: HashMap<String, String> = serde_json::from_str(&fs::read_to_string(&map_out_path)?)?;
        for sc in &mut bible.scenes {
            if let Some(sp) = map.get(&sc.scene_id) {
                sc.keyframe_sheet_path = sp.clone();
            }
        }
    }
    let _ = fs::remove_file(&spec_path);
    let _ = fs::remove_file(&map_out_path);
    Ok(())
}

/// Build whole-source VideoDigests across every local video, 0-MB Internet stream, and photo collection.
pub fn build_universal_video_digests(
    atoms: &[MediaAtom],
    scenes: &[FilmScene],
) -> HashMap<String, VideoDigest> {
    let stopwords = [
        "that", "this", "with", "from", "have", "they", "were", "what", "when", "where",
        "which", "there", "their", "about", "into", "over", "after", "before", "because",
        "while", "could", "would", "should", "youtube", "video", "photo", "wikimedia",
        "virtual", "scene", "inside", "official", "full", "more", "just", "like", "been",
    ];
    let mut by_src: HashMap<String, Vec<&MediaAtom>> = HashMap::new();
    for a in atoms {
        if !a.clean {
            continue;
        }
        let key = if a.is_photo() {
            if atom_source_badge(a) == "WEB PHOTO" {
                "web_photos".to_string()
            } else {
                "local_photos".to_string()
            }
        } else {
            a.source_id.clone()
        };
        by_src.entry(key).or_default().push(a);
    }

    let mut scene_counts: HashMap<String, usize> = HashMap::new();
    for sc in scenes {
        *scene_counts.entry(sc.source_id.clone()).or_insert(0) += 1;
    }

    let mut digests = HashMap::new();
    for (src_id, mut list) in by_src {
        list.sort_by_key(|a| a.start_ms);
        let first = list[0];
        let is_remote = list.iter().any(|a| a.virtual_url.is_some());
        let duration_s = list.iter().map(|a| a.end_ms).max().unwrap_or(0) as f64 / 1000.0;
        let dom_emo = dominant_str(
            list.iter()
                .filter_map(|a| a.scene_card.as_ref()?.vibes.first().map(String::as_str)),
            "neutral",
        );
        let dom_color = dominant_str(
            list.iter()
                .filter_map(|a| a.scene_card.as_ref().map(|c| c.color_mood.as_str())),
            "vibrant_bright",
        );
        let f_type = dominant_str(
            list.iter()
                .filter_map(|a| a.scene_card.as_ref().map(|c| c.footage_type.as_str())),
            if first.is_photo() { "archival_photo" } else { "documentary_real" },
        );

        let mut snippets: Vec<String> = Vec::new();
        let text_atoms: Vec<&MediaAtom> = list
            .iter()
            .copied()
            .filter(|a| !a.transcript.trim().is_empty())
            .collect();
        if !text_atoms.is_empty() {
            let step = (text_atoms.len() / 8).max(1);
            for a in text_atoms.iter().step_by(step) {
                let s = trunc_chars(&a.transcript, 90);
                if !s.is_empty() && !snippets.iter().any(|p| p == &s) {
                    snippets.push(s);
                }
                if snippets.len() >= 8 {
                    break;
                }
            }
        } else {
            for a in &list {
                let s = trunc_chars(&a.source_title, 70);
                if !s.is_empty() && !snippets.iter().any(|p| p == &s) {
                    snippets.push(s);
                }
                if snippets.len() >= 6 {
                    break;
                }
            }
        }
        let summary_transcript = trunc_chars(&snippets.join(" | "), 600);

        let mut word_counts: HashMap<String, usize> = HashMap::new();
        for a in &list {
            let blob = format!("{} {} {}", a.source_title, a.transcript, a.tags.join(" "));
            for raw_w in blob.split(|c: char| !c.is_alphanumeric()) {
                let w = raw_w.to_ascii_lowercase();
                if w.len() >= 4 && !w.chars().all(|c| c.is_ascii_digit()) && !stopwords.contains(&w.as_str()) {
                    *word_counts.entry(w).or_insert(0) += 1;
                }
            }
        }
        let mut wc_vec: Vec<(String, usize)> = word_counts.into_iter().collect();
        wc_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let key_topics: Vec<String> = wc_vec.into_iter().take(8).map(|(w, _)| w).collect();

        let title = if src_id == "web_photos" {
            "Web Photo Collection".to_string()
        } else if src_id == "local_photos" {
            "Local Photo Collection".to_string()
        } else if !first.source_title.trim().is_empty() {
            first.source_title.clone()
        } else {
            src_id.clone()
        };

        let mut digest = VideoDigest {
            source_id: src_id.clone(),
            title,
            channel: if is_remote {
                "Internet".to_string()
            } else {
                "Local Vault".to_string()
            },
            duration_s,
            summary_transcript,
            is_remote,
            source_url: list.iter().find_map(|a| a.virtual_url.clone()).unwrap_or_default(),
            dominant_emotion: dom_emo,
            dominant_color_mood: dom_color,
            footage_type: f_type,
            scene_count: scene_counts.get(&src_id).copied().unwrap_or(0),
            atom_count: list.len(),
            key_topics,
        };
        // Register under both aggregated key and per-atom source_id for photos so Solver O(1) lookup hits both
        digests.insert(src_id.clone(), digest.clone());
        for a in &list {
            if a.source_id != src_id && !digests.contains_key(&a.source_id) {
                digest.source_id = a.source_id.clone();
                digests.insert(a.source_id.clone(), digest.clone());
            }
        }
    }
    digests
}

/// Write a compact human/LLM-readable Markdown World Brief alongside `story_bible.json`.
pub fn write_world_brief_markdown(bible: &FilmStoryBible, out_md: &Path) -> Result<()> {
    let mut md = String::new();
    md.push_str(&format!("# Universal World Brief — {}\n\n", bible.film_title));
    md.push_str(&format!(
        "- **Total Video Duration**: `{:.1}s` ({:.1} min)\n- **Total Scenes**: `{}`\n- **Recurring Subjects / Characters**: `{}`\n\n",
        bible.total_duration_ms as f64 / 1000.0,
        bible.total_duration_ms as f64 / 60_000.0,
        bible.scenes.len(),
        bible.character_map.len()
    ));

    // Unique primary digests (avoid repeating per-photo aliases)
    let mut shown_keys: Vec<String> = Vec::new();
    for (k, d) in &bible.video_digests {
        if d.source_id == *k || k == "web_photos" || k == "local_photos" {
            shown_keys.push(k.clone());
        }
    }
    shown_keys.sort();
    // Deduplicate alias copies keeping aggregate key
    let mut unique_digests: Vec<(&String, &VideoDigest)> = Vec::new();
    let mut seen_titles: HashSet<String> = HashSet::new();
    for k in &shown_keys {
        if let Some(d) = bible.video_digests.get(k) {
            if k == "web_photos" || k == "local_photos" || seen_titles.insert(format!("{}|{:.1}", d.title, d.duration_s)) {
                unique_digests.push((k, d));
            }
        }
    }

    md.push_str("## 1. All Media Sources (Whole-Video & Collection Digests)\n\n");
    md.push_str("| Source ID | Title | Type | Emotion | Color | Duration | Scenes / Atoms | Spoken / Topic Digest |\n");
    md.push_str("|---|---|---|---|---|---:|---:|---|\n");
    for (k, d) in unique_digests {
        md.push_str(&format!(
            "| `{}` | {} | `{}` | `{}` | `{}` | `{:.0}s` | `{}/{}` | {} |\n",
            k,
            trunc_chars(&d.title, 44).replace('|', "/"),
            d.footage_type,
            d.dominant_emotion,
            d.dominant_color_mood,
            d.duration_s,
            d.scene_count,
            d.atom_count,
            trunc_chars(&d.summary_transcript, 110).replace('|', ";"),
        ));
    }

    if !bible.character_map.is_empty() {
        md.push_str("\n## 2. Recurring Subject / Character Clusters\n\n");
        let mut ckeys: Vec<&String> = bible.character_map.keys().collect();
        ckeys.sort();
        for ck in ckeys {
            md.push_str(&format!("- **{}**: {}\n", ck, bible.character_map[ck]));
        }
    }

    md.push_str("\n## 3. Chronological & Thematic Scene Index (5D)\n\n");
    for sc in &bible.scenes {
        let time_s = if sc.scene_id.starts_with("photo_scene_") {
            format!("PHOTOS x{}", sc.atom_ids.len())
        } else {
            format!("{}..{}", format_mm_ss(sc.start_ms), format_mm_ss(sc.end_ms))
        };
        md.push_str(&format!(
            "- **{}** `[{}]` `{}` — Emotion: `{}` | Color: `{}` | Type: `{}` | `{}`\n  - Dialogue/Topics: {}\n",
            sc.scene_id,
            time_s,
            trunc_chars(&sc.location_hint, 60),
            sc.emotional_tone,
            sc.color_mood,
            sc.footage_type,
            sc.composition_summary,
            trunc_chars(&sc.srt_dialogue, 160),
        ));
    }
    fs::write(out_md, md)?;
    Ok(())
}

/// Build an interactive FilmStoryBible + Character Clusters + 5D Scene Sheets + World Brief from an ingested VaultStore.
pub fn index_film_to_story_bible(
    vault_path: &Path,
    out_bible: &Path,
    sheets_dir: &Path,
    explicit_srt: Option<&Path>,
    film_title: &str,
    whisper_cache_dir: &Path,
    max_scenes: usize,
) -> Result<FilmStoryBible> {
    let mut vault = VaultStore::load(vault_path)?;
    fs::create_dir_all(whisper_cache_dir)?;

    let mut unique_uris: Vec<String> = Vec::new();
    let mut seen_uris: HashSet<String> = HashSet::new();
    let mut virtual_max_by_src: HashMap<String, u64> = HashMap::new();
    let mut total_dur_ms = 0u64;
    let mut primary_source = String::new();

    for a in &vault.atoms {
        if !a.is_photo() && !a.uri.is_empty() && seen_uris.insert(a.uri.clone()) {
            if primary_source.is_empty() {
                primary_source = a.uri.clone();
            }
            unique_uris.push(a.uri.clone());
        } else if !a.is_photo() && a.uri.is_empty() {
            let entry = virtual_max_by_src.entry(a.source_id.clone()).or_insert(0);
            *entry = (*entry).max(a.end_ms);
            if primary_source.is_empty() {
                if let Some(ref vu) = a.virtual_url {
                    primary_source = vu.clone();
                }
            }
        }
    }
    for dur in virtual_max_by_src.values() {
        total_dur_ms = total_dur_ms.saturating_add(*dur);
    }
    if primary_source.is_empty() {
        primary_source = "internet_virtual_vault".to_string();
    }

    let mut srt_by_uri: HashMap<String, Vec<SrtCue>> = HashMap::new();
    let mut primary_srt = String::new();
    let explicit_cues = if let Some(sp) = explicit_srt {
        if sp.is_file() {
            primary_srt = sp.to_string_lossy().to_string();
            Some(parse_srt(&fs::read_to_string(sp)?)?)
        } else {
            None
        }
    } else {
        None
    };

    for uri in &unique_uris {
        let up = Path::new(uri);
        if let Ok(info) = probe_media(up) {
            total_dur_ms = total_dur_ms.saturating_add(info.duration_ms);
        }
        if let Some(ref ec) = explicit_cues {
            if unique_uris.len() == 1 {
                srt_by_uri.insert(uri.clone(), ec.clone());
                continue;
            }
        }
        let sidecar = up.with_extension("srt");
        let cached_srt = whisper_cache_dir.join(format!("{}.srt", clean_file_stem(uri)));
        let srt_file = if sidecar.is_file() {
            Some(sidecar)
        } else if cached_srt.is_file() {
            Some(cached_srt.clone())
        } else {
            let has_tr = vault.atoms.iter().any(|a| a.uri == *uri && !a.transcript.is_empty());
            if !has_tr {
                println!("Transcribing film audio once to cache -> {}", cached_srt.display());
                if let Err(err) = transcribe_voice_to_srt(up, &cached_srt) {
                    eprintln!("Whisper skip for {}: {}", uri, err);
                }
            }
            if cached_srt.is_file() { Some(cached_srt) } else { None }
        };

        if let Some(sf) = srt_file {
            if primary_srt.is_empty() {
                primary_srt = sf.to_string_lossy().to_string();
            }
            if let Ok(raw) = fs::read_to_string(&sf) {
                if let Ok(cues) = parse_srt(&raw) {
                    srt_by_uri.insert(uri.clone(), cues);
                }
            }
        }
    }

    // Stamp dialogue transcript + lip_flap onto vault atoms from resolved SRTs
    for a in &mut vault.atoms {
        if a.is_photo() || !a.dialogue_spans.is_empty() {
            continue;
        }
        if let Some(cues) = srt_by_uri.get(&a.uri) {
            let (tr,lf,spans)=map_srt_to_window(cues,a.start_ms,a.end_ms);
            if a.transcript.is_empty(){
                a.transcript=tr;
                a.has_lip_flap=lf;
            }
            a.dialogue_spans=spans;
        }
    }

    // Ensure every clean atom has 5D cinematography + emotion + footage_type metadata before scene grouping
    if enrich_missing_scene_cards_gpu(&mut vault.atoms, whisper_cache_dir, &vault.model_id, &vault.topic).is_err() {
        for a in &mut vault.atoms {
            if a.clean && a.scene_card.is_none() {
                a.scene_card = Some(infer_fallback_scene_card(a));
            }
        }
    }

    let clean_count = vault.atoms.iter().filter(|a| a.clean).count();
    let min_cl = if clean_count >= 40 { 3 } else { 2 };
    let char_map = cluster_subjects(&mut vault.atoms, 0.78, min_cl, 12);
    let scenes = segment_atoms_into_scenes(&mut vault.atoms, &srt_by_uri, max_scenes);
    let video_digests = build_universal_video_digests(&vault.atoms, &scenes);
    vault.video_digests = video_digests.clone();

    let title = if film_title.trim().is_empty() {
        vault.topic.clone()
    } else {
        film_title.to_string()
    };

    let mut bible = FilmStoryBible {
        film_title: title,
        source_path: primary_source,
        srt_path: primary_srt,
        total_duration_ms: total_dur_ms,
        character_map: char_map,
        scenes,
        video_digests,
    };

    render_storyboard_sheets(&mut bible, &vault, sheets_dir)?;
    let _ = crate::graph::build_temporal_context_graph(&mut vault);
    bible.save(out_bible)?;
    let _ = write_world_brief_markdown(&bible, &out_bible.with_file_name("world_brief.md"));
    vault.save(vault_path)?;
    Ok(bible)
}

/// Apply Antigravity LLM/VLM character names & scene summaries to StoryBible and VaultStore atoms.
pub fn enrich_story_bible(bible_path: &Path, vault_path: &Path, enrichment_path: &Path) -> Result<(usize, usize)> {
    let mut bible = FilmStoryBible::load(bible_path)?;
    let mut vault = VaultStore::load(vault_path)?;
    let raw = fs::read_to_string(enrichment_path)
        .with_context(|| format!("Failed to read enrichment JSON: {}", enrichment_path.display()))?;
    let val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;

    let mut char_updates = 0usize;
    if let Some(cnames) = val.get("character_names").and_then(|v| v.as_object()) {
        for (cid, name_v) in cnames {
            if let Some(real_name) = name_v.as_str() {
                bible.character_map.insert(cid.clone(), real_name.to_string());
                char_updates += 1;
            }
        }
        // Propagate real character names into scenes & atoms
        for sc in &mut bible.scenes {
            for c in &mut sc.characters {
                if let Some(rn) = bible.character_map.get(c) {
                    *c = rn.clone();
                }
            }
        }
        for a in &mut vault.atoms {
            for c in &mut a.characters {
                if let Some(rn) = bible.character_map.get(c) {
                    *c = rn.clone();
                }
            }
        }
    }

    struct EnrichSceneMeta {
        caption: String,
        chars: Vec<String>,
        emotion: String,
        color_mood: String,
        footage_type: String,
        vibes: Vec<String>,
    }
    let mut scene_updates = 0usize;
    let mut scene_captions: HashMap<String, EnrichSceneMeta> = HashMap::new();
    if let Some(ssums) = val.get("scene_summaries").and_then(|v| v.as_object()) {
        for sc in &mut bible.scenes {
            if let Some(info) = ssums.get(&sc.scene_id).and_then(|v| v.as_object()) {
                if let Some(loc) = info.get("location").and_then(|v| v.as_str()) {
                    sc.location_hint = loc.to_string();
                }
                if let Some(sum) = info.get("summary").and_then(|v| v.as_str()) {
                    sc.summary = sum.to_string();
                }
                if let Some(emo) = info.get("emotion").and_then(|v| v.as_str()) {
                    sc.emotional_tone = emo.to_string();
                }
                if let Some(cm) = info.get("color_mood").and_then(|v| v.as_str()) {
                    sc.color_mood = cm.to_string();
                }
                if let Some(ft) = info.get("footage_type").and_then(|v| v.as_str()) {
                    sc.footage_type = ft.to_string();
                }
                if let Some(carr) = info.get("characters").and_then(|v| v.as_array()) {
                    let mut named: Vec<String> = Vec::new();
                    for item in carr {
                        if let Some(s) = item.as_str() {
                            let resolved = bible.character_map.get(s).cloned().unwrap_or_else(|| s.to_string());
                            if !named.contains(&resolved) {
                                named.push(resolved);
                            }
                        }
                    }
                    if !named.is_empty() {
                        sc.characters = named;
                    }
                }
                let mut vibes: Vec<String> = info
                    .get("vibes")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                    .unwrap_or_default();
                if vibes.is_empty() && !sc.emotional_tone.is_empty() && sc.emotional_tone != "neutral" {
                    vibes.push(sc.emotional_tone.clone());
                }
                let caption = format!(
                    "{} {} {}",
                    sc.location_hint, sc.summary, sc.emotional_tone
                )
                .trim()
                .to_string();
                scene_captions.insert(
                    sc.scene_id.clone(),
                    EnrichSceneMeta {
                        caption,
                        chars: sc.characters.clone(),
                        emotion: sc.emotional_tone.clone(),
                        color_mood: sc.color_mood.clone(),
                        footage_type: sc.footage_type.clone(),
                        vibes,
                    },
                );
                scene_updates += 1;
            }
        }
    }

    for a in &mut vault.atoms {
        if let Some(meta) = scene_captions.get(&a.scene_id) {
            // Whole-scene annotations are search hints. Preserve a reviewed
            // shot's action, framing, quality checks and cast on re-enrichment.
            if a.scene_card.as_ref().is_some_and(|c| c.vlm_verified_clean
                || (!c.auto_inferred && !c.literal_action.trim().is_empty())) {
                continue;
            }
            if !meta.caption.is_empty() && a.action_caption.trim().is_empty() {
                a.action_caption = meta.caption.clone();
            }
            for ch in &meta.chars {
                if !a.characters.contains(ch) {
                    a.characters.push(ch.clone());
                }
            }
            let card = a.scene_card.get_or_insert_with(SceneCard::default);
            if !meta.caption.is_empty() {
                card.literal_action = meta.caption.clone();
            }
            if !meta.vibes.is_empty() {
                card.vibes = meta.vibes.clone();
            } else if !meta.emotion.is_empty() && card.vibes.is_empty() {
                card.vibes.push(meta.emotion.clone());
            }
            if !meta.color_mood.is_empty() {
                card.color_mood = meta.color_mood.clone();
            }
            if !meta.footage_type.is_empty() {
                card.footage_type = meta.footage_type.clone();
            }
            // A scene-level summary does not verify every sub-shot.
            card.vlm_verified_clean = false;
            card.auto_inferred = true;
        }
    }

    let ban_sources: HashSet<String> = val
        .get("ban_sources")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
        .unwrap_or_default();
    let ban_scenes: HashSet<String> = val
        .get("ban_scenes")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
        .unwrap_or_default();

    if !ban_sources.is_empty() || !ban_scenes.is_empty() {
        for a in &mut vault.atoms {
            if ban_sources.contains(&a.source_id) || ban_scenes.contains(&a.scene_id) {
                a.clean = false;
                if !a.tags.iter().any(|t| t == "director_banned") {
                    a.tags.push("director_banned".to_string());
                }
            }
        }
        bible
            .scenes
            .retain(|sc| !ban_sources.contains(&sc.source_id) && !ban_scenes.contains(&sc.scene_id));
        for bs in &ban_sources {
            bible.video_digests.remove(bs);
            vault.video_digests.remove(bs);
        }
    }

    let _ = crate::graph::build_temporal_context_graph(&mut vault);
    bible.save(bible_path)?;
    let _ = write_world_brief_markdown(&bible, &bible_path.with_file_name("world_brief.md"));
    vault.save(vault_path)?;
    Ok((char_updates, scene_updates))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn mk_atom(id: &str, src: &str, s_ms: u64, e_ms: u64, emb: Vec<f32>, shot: ShotSize) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: src.into(),
            uri: format!("{src}.mp4"),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: s_ms,
            end_ms: e_ms,
            width: 1920,
            height: 1080,
            luma: 0.5,
            motion_energy: 0.2,
            shot_size: shot,
            has_lip_flap: false,
            transcript: String::new(),
            action_caption: String::new(),
            phash: String::new(),
            clean: true,
            tags: vec!["film_nmb".into()],
            embedding: emb,
            thumb_path: String::new(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: String::new(),
            characters: vec![],
            dense_labels: vec![],
            virtual_url: None,
            scene_card: None,
            ..Default::default()
        }
    }

    #[test]
    fn clusters_subjects_and_segments_scenes_on_visual_jump() {
        let e1 = vec![1.0, 0.0, 0.0];
        let e2 = vec![0.0, 1.0, 0.0];
        let mut atoms = vec![
            mk_atom("a1", "p1", 0, 3000, e1.clone(), ShotSize::CU),
            mk_atom("a2", "p1", 3100, 6000, e1.clone(), ShotSize::MS),
            mk_atom("a3", "p1", 6100, 9000, e1.clone(), ShotSize::CU),
            mk_atom("a4", "p1", 9500, 13000, e2.clone(), ShotSize::CU),
            mk_atom("a5", "p1", 13200, 16500, e2.clone(), ShotSize::MS),
            mk_atom("a6", "p1", 16800, 20000, e2.clone(), ShotSize::CU),
        ];

        let cmap = cluster_subjects(&mut atoms, 0.78, 3, 12);
        assert_eq!(cmap.len(), 2);
        assert_eq!(atoms[0].characters, vec!["CHAR_01".to_string()]);
        assert_eq!(atoms[3].characters, vec!["CHAR_02".to_string()]);

        let mut srt_map = HashMap::new();
        srt_map.insert(
            "p1.mp4".to_string(),
            vec![SrtCue {
                index: 1,
                start_ms: 1000,
                end_ms: 4000,
                text: "Who is calling?".into(),
            }],
        );
        let scenes = segment_atoms_into_scenes(&mut atoms, &srt_map, 20);
        assert_eq!(scenes.len(), 2);
        assert_eq!(atoms[0].scene_id, "scene_001");
        assert_eq!(atoms[3].scene_id, "scene_002");
        assert_eq!(scenes[0].quote_highlights.len(), 1);
    }

    #[test]
    fn enrich_bible_propagates_character_names_and_captions() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_bible_test_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let bpath = dir.join("story_bible.json");
        let vpath = dir.join("vault.json");
        let epath = dir.join("enrich.json");

        let mut atom = mk_atom("a1", "p1", 0, 3000, vec![1.0, 0.0], ShotSize::CU);
        atom.scene_id = "scene_001".into();
        atom.characters = vec!["CHAR_01".into()];
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![atom], ..Default::default() };
        vault.save(&vpath).unwrap();

        let mut cm = HashMap::new();
        cm.insert("CHAR_01".into(), "Unlabeled Character 01".into());
        let bible = FilmStoryBible {
            film_title: "No More Bets".into(),
            source_path: "p1.mp4".into(),
            srt_path: String::new(),
            total_duration_ms: 10_000,
            character_map: cm,
            scenes: vec![FilmScene {
                scene_id: "scene_001".into(),
                source_id: "p1".into(),
                start_ms: 0,
                end_ms: 3000,
                location_hint: String::new(),
                characters: vec!["CHAR_01".into()],
                srt_dialogue: String::new(),
                summary: String::new(),
                emotional_tone: String::new(),
                quote_highlights: vec![],
                atom_ids: vec!["a1".into()],
                keyframe_sheet_path: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        bible.save(&bpath).unwrap();

        fs::write(
            &epath,
            r#"{
  "character_names": { "CHAR_01": "Pan Sheng" },
  "scene_summaries": {
    "scene_001": { "location": "Tech Office", "summary": "Pan Sheng quits job", "emotion": "tense", "characters": ["Pan Sheng"] }
  }
}"#,
        )
        .unwrap();

        let (cu, su) = enrich_story_bible(&bpath, &vpath, &epath).unwrap();
        assert_eq!((cu, su), (1, 1));
        let v2 = VaultStore::load(&vpath).unwrap();
        assert_eq!(v2.atoms[0].characters, vec!["Pan Sheng".to_string()]);
        assert!(v2.atoms[0].action_caption.contains("Pan Sheng quits job"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn universal_bible_handles_virtual_internet_videos_and_web_photos() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_univ_bible_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let e_char = vec![1.0, 0.0, 0.0];
        let e_compound = vec![0.0, 1.0, 0.0];

        let mut v1 = mk_atom("vyt_abc_m001", "vyt_abc", 0, 5000, e_char.clone(), ShotSize::Unknown);
        v1.uri.clear();
        v1.virtual_url = Some("https://www.youtube.com/watch?v=abc".into());
        v1.source_title = "Inside Myanmar Scam Compounds".into();
        v1.transcript = "Victims are trafficked into armed scam complexes.".into();

        let mut v2 = mk_atom("vyt_abc_m002", "vyt_abc", 5100, 10000, e_char.clone(), ShotSize::Unknown);
        v2.uri.clear();
        v2.virtual_url = Some("https://www.youtube.com/watch?v=abc".into());
        v2.source_title = "Inside Myanmar Scam Compounds".into();
        v2.transcript = "Passports are confiscated on day one.".into();
        v2.scene_card = Some(SceneCard {
            literal_action: "A passport is taken".into(),
            vlm_verified_clean: true,
            ..Default::default()
        });

        let mut p1 = mk_atom("web_p1", "web_p1", 0, 0, e_compound.clone(), ShotSize::WS);
        p1.kind = "photo".into();
        p1.tags = vec!["wikimedia".into(), "photo".into()];
        p1.source_title = "Shwe Kokko compound aerial view".into();

        let mut p2 = mk_atom("web_p2", "web_p2", 0, 0, e_compound.clone(), ShotSize::WS);
        p2.kind = "photo".into();
        p2.tags = vec!["wikimedia".into(), "photo".into()];
        p2.source_title = "KK Park border fence".into();

        let mut atoms = vec![v1, v2, p1, p2];
        let cmap = cluster_subjects(&mut atoms, 0.78, 2, 12);
        assert_eq!(cmap.len(), 1);
        assert_eq!(atoms[0].characters, vec!["CHAR_01".to_string()]);

        let scenes = segment_atoms_into_scenes(&mut atoms, &HashMap::new(), 48);
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].scene_id, "scene_001");
        assert!(scenes[0].location_hint.starts_with("[YT 0-MB]"));
        assert!(scenes[0].srt_dialogue.contains("trafficked"));
        assert_eq!(scenes[0].quote_highlights.len(), 2);

        assert_eq!(scenes[1].scene_id, "photo_scene_001");
        assert_eq!(scenes[1].source_id, "web_photos");
        assert!(scenes[1].location_hint.starts_with("[WEB PHOTOS x2]"));
        assert_eq!(atoms[2].scene_id, "photo_scene_001");
        assert_eq!(atoms[3].scene_id, "photo_scene_001");

        let bpath = dir.join("story_bible.json");
        let vpath = dir.join("vault.json");
        let epath = dir.join("enrich.json");
        VaultStore { topic: "Scam".into(), model_id: "m".into(), atoms, ..Default::default() }
            .save(&vpath)
            .unwrap();
        FilmStoryBible {
            film_title: "Scam Internet".into(),
            source_path: "internet_virtual_vault".into(),
            srt_path: String::new(),
            total_duration_ms: 10_000,
            character_map: cmap,
            scenes,
            ..Default::default()
        }
        .save(&bpath)
        .unwrap();
        fs::write(
            &epath,
            r#"{
  "character_names": { "CHAR_01": "Investigative Reporter" },
  "scene_summaries": {
    "scene_001": { "location": "[YT 0-MB] Myanmar Border", "summary": "Reporter explains trafficking", "emotion": "tense", "characters": ["CHAR_01"] },
    "photo_scene_001": { "location": "[WEB PHOTOS] Compound Aerials", "summary": "Satellite and border photos", "emotion": "ominous", "characters": [] }
  }
}"#,
        )
        .unwrap();
        let (cu, su) = enrich_story_bible(&bpath, &vpath, &epath).unwrap();
        assert_eq!((cu, su), (1, 2));
        let v_after = VaultStore::load(&vpath).unwrap();
        assert_eq!(v_after.atoms[0].characters, vec!["Investigative Reporter".to_string()]);
        assert!(v_after.atoms[2].action_caption.contains("Satellite and border photos"));
        let inferred = v_after.atoms[0].scene_card.as_ref().unwrap();
        assert!(inferred.auto_inferred && !inferred.vlm_verified_clean);
        assert!(inferred.literal_action.contains("Reporter explains trafficking"));
        let verified = v_after.atoms[1].scene_card.as_ref().unwrap();
        assert!(!verified.auto_inferred && verified.vlm_verified_clean);
        assert_eq!(verified.literal_action, "A passport is taken");
        assert!(dir.join("world_brief.md").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn universal_5d_digests_and_world_brief_work() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_5d_digest_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let mut v1 = mk_atom("v1_m01", "v1", 0, 5000, vec![1.0, 0.0], ShotSize::CU);
        v1.uri.clear();
        v1.virtual_url = Some("https://www.youtube.com/watch?v=v1".into());
        v1.source_title = "Myanmar Scam Compound Investigation".into();
        v1.transcript = "Cyber fraud syndicates lock workers behind razor wire.".into();
        v1.scene_card = Some(SceneCard {
            vibes: vec!["tense_suspense".into()],
            color_mood: "moody_dark".into(),
            footage_type: "documentary_real".into(),
            composition: "portrait_closeup".into(),
            camera_movement: "slow_cinematic".into(),
            aesthetic_score: 7.8,
            ..Default::default()
        });

        let mut atoms = vec![v1];
        let scenes = segment_atoms_into_scenes(&mut atoms, &HashMap::new(), 24);
        assert_eq!(scenes[0].emotional_tone, "tense_suspense");
        assert_eq!(scenes[0].color_mood, "moody_dark");
        assert_eq!(scenes[0].footage_type, "documentary_real");
        assert!(scenes[0].composition_summary.contains("portrait_closeup"));

        let digests = build_universal_video_digests(&atoms, &scenes);
        let dg = digests.get("v1").unwrap();
        assert_eq!(dg.dominant_emotion, "tense_suspense");
        assert_eq!(dg.footage_type, "documentary_real");
        assert!(dg.summary_transcript.contains("Cyber fraud syndicates"));
        assert!(dg.key_topics.contains(&"myanmar".to_string()));

        let bible = FilmStoryBible {
            film_title: "5D Demo".into(),
            total_duration_ms: 5000,
            scenes,
            video_digests: digests,
            ..Default::default()
        };
        let brief_p = dir.join("world_brief.md");
        write_world_brief_markdown(&bible, &brief_p).unwrap();
        let txt = fs::read_to_string(&brief_p).unwrap();
        assert!(txt.contains("Myanmar Scam Compound Investigation"));
        assert!(txt.contains("tense_suspense"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn diverse_scene_picker_captures_hidden_mid_scene_cut() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_fps_picker_{uniq}"));
        fs::create_dir_all(&dir).unwrap();
        let dummy_jpg = dir.join("frame.jpg");
        fs::write(&dummy_jpg, b"fakejpg").unwrap();
        let tp = dummy_jpg.to_string_lossy().to_string();

        let mut atoms = Vec::new();
        let mut atom_ids = Vec::new();
        for i in 0..10usize {
            let aid = format!("a_{i:02}");
            let emb = if i == 5 { vec![0.0, 1.0, 0.0] } else { vec![1.0, 0.0, 0.0] };
            let mut a = mk_atom(&aid, "s1", (i as u64) * 3000, ((i + 1) as u64) * 3000, emb, ShotSize::MS);
            a.thumb_path = tp.clone();
            atom_ids.push(aid);
            atoms.push(a);
        }
        let map: HashMap<&str, &MediaAtom> = atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
        let picked = pick_diverse_scene_atoms(&atom_ids, &map, 4);
        assert_eq!(picked.len(), 4);
        assert!(picked.iter().any(|a| a.atom_id == "a_05"));
        // Chronological order preserved
        for w in picked.windows(2) {
            assert!(w[0].start_ms <= w[1].start_ms);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enrich_story_bible_bans_sources_and_scenes_cleanly() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_ban_test_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let bpath = dir.join("story_bible.json");
        let vpath = dir.join("vault.json");
        let epath = dir.join("enrich.json");

        let mut a_bad = mk_atom("bad1", "yt_music", 0, 4000, vec![1.0, 0.0], ShotSize::MS);
        a_bad.scene_id = "scene_001".into();
        let mut a_bad2 = mk_atom("bad2", "yt_good", 0, 4000, vec![0.0, 1.0], ShotSize::MS);
        a_bad2.scene_id = "scene_002".into();
        let mut a_ok = mk_atom("ok1", "yt_good", 4000, 8000, vec![0.0, 1.0], ShotSize::MS);
        a_ok.scene_id = "scene_003".into();

        VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![a_bad, a_bad2, a_ok],
            ..Default::default()
        }
        .save(&vpath)
        .unwrap();

        FilmStoryBible {
            film_title: "BanTest".into(),
            scenes: vec![
                FilmScene { scene_id: "scene_001".into(), source_id: "yt_music".into(), ..Default::default() },
                FilmScene { scene_id: "scene_002".into(), source_id: "yt_good".into(), ..Default::default() },
                FilmScene { scene_id: "scene_003".into(), source_id: "yt_good".into(), ..Default::default() },
            ],
            ..Default::default()
        }
        .save(&bpath)
        .unwrap();

        fs::write(
            &epath,
            r#"{ "ban_sources": ["yt_music"], "ban_scenes": ["scene_002"] }"#,
        )
        .unwrap();

        enrich_story_bible(&bpath, &vpath, &epath).unwrap();
        let v2 = VaultStore::load(&vpath).unwrap();
        assert!(!v2.atoms[0].clean && v2.atoms[0].tags.contains(&"director_banned".to_string()));
        assert!(!v2.atoms[1].clean && v2.atoms[1].tags.contains(&"director_banned".to_string()));
        assert!(v2.atoms[2].clean);
        let b2 = FilmStoryBible::load(&bpath).unwrap();
        assert_eq!(b2.scenes.len(), 1);
        assert_eq!(b2.scenes[0].scene_id, "scene_003");
        let _ = fs::remove_dir_all(&dir);
    }
}

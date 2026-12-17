use crate::{cosine_sim_f32, encode_image_paths, encode_text_queries, probe_media};
use anyhow::{bail, Context, Result};
use cinecore_ir::{FilmStoryBible, MediaAtom, ShotSize, VaultStore};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Pure Rust non-overlapping window selector over 2fps (500ms step) score curves.
pub fn select_top_non_overlapping_windows(
    times_ms: &[u64],
    scores: &[f32],
    window_ms: u64,
    max_clips: usize,
) -> Vec<(usize, f32, u64, u64)> {
    if times_ms.is_empty() || times_ms.len() != scores.len() || max_clips == 0 {
        return Vec::new();
    }
    let mut ranked: Vec<(usize, f32)> = scores.iter().copied().enumerate().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let half_w = window_ms / 2;
    let scene_lo = *times_ms.first().unwrap();
    let scene_hi = times_ms.last().unwrap().saturating_add(500);
    let mut chosen: Vec<(usize, f32, u64, u64)> = Vec::new();

    for (idx, sc) in ranked {
        let center = times_ms[idx];
        let s_ms = center.saturating_sub(half_w).max(scene_lo);
        let e_ms = (s_ms + window_ms).min(scene_hi);
        if e_ms.saturating_sub(s_ms) < 2000 {
            continue;
        }
        let overlaps = chosen.iter().any(|&(_, _, cs, ce)| s_ms < ce && e_ms > cs);
        if !overlaps {
            chosen.push((idx, sc, s_ms, e_ms));
            if chosen.len() >= max_clips {
                break;
            }
        }
    }
    chosen.sort_by_key(|x| x.2);
    chosen
}

/// On-Demand 2fps Dense Action Slicing inside a single FilmScene (Pure Rust orchestration + CUDA SigLIP2 leaf).
pub fn dense_slice_scene_2fps(
    bible_path: &Path,
    vault_path: &Path,
    scene_id: &str,
    cue: &str,
    max_clips: usize,
) -> Result<Vec<MediaAtom>> {
    let mut bible = FilmStoryBible::load(bible_path)?;
    let mut vault = VaultStore::load(vault_path)?;

    let sc_idx = bible
        .scenes
        .iter()
        .position(|s| s.scene_id == scene_id)
        .with_context(|| format!("Scene '{}' not found in {}", scene_id, bible_path.display()))?;

    let (source_id, sc_start, sc_end, sc_chars) = {
        let sc = &bible.scenes[sc_idx];
        (sc.source_id.clone(), sc.start_ms, sc.end_ms, sc.characters.clone())
    };
    let sample_atom = vault
        .atoms
        .iter()
        .find(|a| a.source_id == source_id && !a.uri.is_empty())
        .cloned()
        .with_context(|| format!("No source atom found for source_id '{}'", source_id))?;

    let vault_dir = vault_path.parent().unwrap_or_else(|| Path::new("."));
    let thumbs_dir = vault_dir.join("thumbs");
    fs::create_dir_all(&thumbs_dir)?;

    let work_dir = vault_dir.join(format!("_2fps_{}", scene_id));
    if work_dir.exists() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    fs::create_dir_all(&work_dir)?;

    let ss_sec = format!("{:.3}", sc_start as f64 / 1000.0);
    let dur_sec = format!("{:.3}", ((sc_end.saturating_sub(sc_start)).max(2500)) as f64 / 1000.0);
    let frame_pat = work_dir.join("f_%04d.jpg");

    let st = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &ss_sec, "-t", &dur_sec, "-i", &sample_atom.uri, "-vf", "fps=2,scale=384:-1"])
        .arg(&frame_pat)
        .status()
        .context("Failed to execute ffmpeg for 2fps extraction")?;
    if !st.success() {
        bail!("ffmpeg 2fps extraction failed for {}", scene_id);
    }

    let mut frame_paths: Vec<PathBuf> = fs::read_dir(&work_dir)?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jpg"))
        .collect();
    frame_paths.sort();
    if frame_paths.is_empty() {
        bail!("No 2fps frames extracted for {}", scene_id);
    }

    let frame_embs = encode_image_paths(&frame_paths, &work_dir, &vault.model_id)?;
    let query_embs = encode_text_queries(&[cue.to_string()], &work_dir, &vault.model_id)?;
    let q_emb = query_embs.first().cloned().unwrap_or_default();

    let mut times_ms = Vec::with_capacity(frame_embs.len());
    let mut scores = Vec::with_capacity(frame_embs.len());
    let mut tick_labels = Vec::with_capacity(frame_embs.len());

    for i in 0..frame_embs.len() {
        let t_ms = sc_start + (i as u64) * 500;
        let sim = cosine_sim_f32(&q_emb, &frame_embs[i]);
        let mot = if i > 0 {
            (1.0 - cosine_sim_f32(&frame_embs[i], &frame_embs[i - 1])).max(0.0)
        } else {
            0.05
        };
        let combined = sim + 0.15 * mot;
        times_ms.push(t_ms);
        scores.push(combined);
        tick_labels.push(format!("{:.1}s:sim={:.3}:mot={:.3}", i as f32 * 0.5, sim, mot));
    }

    let picked = select_top_non_overlapping_windows(&times_ms, &scores, 3200, max_clips);
    let mut created_atoms = Vec::new();
    let probe = probe_media(Path::new(&sample_atom.uri)).ok();

    for (k, (center_idx, best_sc, s_ms, e_ms)) in picked.into_iter().enumerate() {
        let aid = format!("{}_2fps_{:02}", scene_id, k + 1);
        let thumb_dest = thumbs_dir.join(format!("{aid}.jpg"));
        fs::copy(&frame_paths[center_idx], &thumb_dest)?;

        // Mean-pool L2-normalized embedding over frames inside [s_ms..e_ms]
        let mut avg_emb = vec![0.0f32; frame_embs[center_idx].len()];
        let mut cnt = 0usize;
        let mut win_labels = Vec::new();
        for (fi, &ft) in times_ms.iter().enumerate() {
            if ft >= s_ms && ft <= e_ms {
                for (d, val) in frame_embs[fi].iter().enumerate() {
                    avg_emb[d] += *val;
                }
                win_labels.push(tick_labels[fi].clone());
                cnt += 1;
            }
        }
        if cnt > 0 {
            let norm: f32 = avg_emb.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for x in &mut avg_emb {
                    *x = ((*x / norm) * 1_000_000.0).round() / 1_000_000.0;
                }
            }
        }

        let mut labels_with_cue = vec![cue.to_string(), format!("peak={:.3}", best_sc)];
        labels_with_cue.extend(win_labels.into_iter().take(4));

        let atom = MediaAtom {
            atom_id: aid.clone(),
            source_id: source_id.clone(),
            source_title: sample_atom.source_title.clone(),
            uri: sample_atom.uri.clone(),
            kind: "video".to_string(),
            phase: sample_atom.phase.clone(),
            start_ms: s_ms,
            end_ms: e_ms,
            width: probe.map(|p| p.width).unwrap_or(sample_atom.width),
            height: probe.map(|p| p.height).unwrap_or(sample_atom.height),
            luma: 0.45,
            motion_energy: 0.25,
            shot_size: ShotSize::MS,
            has_lip_flap: false,
            transcript: String::new(),
            action_caption: cue.to_string(),
            phash: String::new(),
            clean: true,
            tags: sample_atom.tags.clone(),
            embedding: avg_emb,
            thumb_path: thumb_dest.to_string_lossy().to_string(),
            crop_zoom: sample_atom.crop_zoom.max(1.0),
            crop_offset_x: sample_atom.crop_offset_x,
            crop_offset_y: sample_atom.crop_offset_y,
            overlay_cropped_out: sample_atom.overlay_cropped_out,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: scene_id.to_string(),
            characters: sc_chars.clone(),
            dense_labels: labels_with_cue,
            virtual_url: None,
            scene_card: None,
            ..Default::default()
        };

        vault.atoms.retain(|x| x.atom_id != aid);
        vault.atoms.push(atom.clone());
        if !bible.scenes[sc_idx].atom_ids.contains(&aid) {
            bible.scenes[sc_idx].atom_ids.push(aid);
        }
        created_atoms.push(atom);
    }

    vault.save(vault_path)?;
    bible.save(bible_path)?;
    let _ = fs::remove_dir_all(&work_dir);
    Ok(created_atoms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_overlapping_2fps_picks_clean_peaks_chronologically() {
        let times: Vec<u64> = (0..32).map(|i| 10_000 + i * 500).collect(); // 10.0s .. 25.5s
        let mut scores = vec![0.02f32; 32];
        scores[4] = 0.25;  // 12.0s
        scores[5] = 0.24;  // 12.5s (overlaps 12.0s window -> skipped)
        scores[14] = 0.21; // 17.0s
        scores[24] = 0.19; // 22.0s
        let picked = select_top_non_overlapping_windows(&times, &scores, 3000, 3);
        assert_eq!(picked.len(), 3);
        assert!(picked[0].3 <= picked[1].2);
        assert!(picked[1].3 <= picked[2].2);
        assert!(picked.iter().any(|p| p.0 == 4));
        assert!(picked.iter().any(|p| p.0 == 14));
        assert!(picked.iter().any(|p| p.0 == 24));
        assert!(!picked.iter().any(|p| p.0 == 5));
    }
}

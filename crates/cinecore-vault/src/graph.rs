use anyhow::Result;
use cinecore_ir::{MediaAtom, VaultStore, VideoDigest};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct GraphBuildStats {
    pub total_clean: usize,
    pub event_arcs: usize,
    pub linked_edges: usize,
    pub temporal_vecs_built: usize,
    pub context_texts_built: usize,
}

fn l2_normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

fn dot_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn trunc_clean(s: &str, max_chars: usize) -> String {
    let norm: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if norm.chars().count() <= max_chars {
        norm
    } else {
        norm.chars().take(max_chars).collect()
    }
}

fn push_unique_part(parts: &mut Vec<String>, s: &str, cap: usize) {
    let t = trunc_clean(s, cap);
    if t.chars().count() < 4 {
        return;
    }
    let t_low = t.to_lowercase();
    if !parts.iter().any(|p| p.to_lowercase().contains(&t_low)) {
        parts.push(t);
    }
}

fn build_context_text_for_atom(
    atom: &MediaAtom,
    siblings: &[&MediaAtom],
    digest: Option<&VideoDigest>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let existing = trunc_clean(&atom.context_text, 160);
    if !existing.is_empty() {
        parts.push(existing);
    }

    if !atom.source_title.trim().is_empty() {
        push_unique_part(&mut parts, &atom.source_title, 70);
    }

    if !atom.is_photo() {
        let mut prev_tr = Vec::new();
        let mut next_tr = Vec::new();
        for sib in siblings {
            if sib.atom_id == atom.atom_id || sib.transcript.trim().is_empty() {
                continue;
            }
            if sib.end_ms <= atom.start_ms.saturating_add(500)
                && atom.start_ms.saturating_sub(sib.start_ms) <= 15_000
            {
                prev_tr.push(sib.transcript.trim().to_string());
            } else if sib.start_ms >= atom.end_ms.saturating_sub(500)
                && sib.start_ms.saturating_sub(atom.end_ms) <= 15_000
            {
                next_tr.push(sib.transcript.trim().to_string());
            }
        }
        if !prev_tr.is_empty() {
            push_unique_part(&mut parts, &prev_tr.join(" "), 70);
        }
        if !atom.transcript.trim().is_empty() {
            push_unique_part(&mut parts, &atom.transcript, 90);
        }
        if !next_tr.is_empty() {
            push_unique_part(&mut parts, &next_tr.join(" "), 70);
        }
    }

    if !atom.action_caption.trim().is_empty() {
        push_unique_part(&mut parts, &atom.action_caption, 95);
    }
    if !atom.ocr_text.trim().is_empty() {
        push_unique_part(&mut parts, &format!("OCR: {}", atom.ocr_text.trim()), 80);
    }
    if !atom.audio_tags.is_empty() {
        let tag_str = atom
            .audio_tags
            .iter()
            .map(|t| format!("[{}]", t.trim()))
            .collect::<Vec<_>>()
            .join(" ");
        push_unique_part(&mut parts, &tag_str, 65);
    }
    if !atom.detected_objects.is_empty() {
        let mut obj_labels: Vec<String> = Vec::new();
        for o in &atom.detected_objects {
            if o.score >= 0.30 && !o.label.trim().is_empty() {
                let lbl = o.label.trim().to_string();
                if !obj_labels.iter().any(|x| x == &lbl) {
                    obj_labels.push(lbl);
                }
            }
        }
        if !obj_labels.is_empty() {
            push_unique_part(&mut parts, &format!("OBJ: {}", obj_labels.join(", ")), 70);
        }
    }

    if parts.len() <= 2 {
        if let Some(dg) = digest {
            if !dg.summary_transcript.trim().is_empty() {
                push_unique_part(&mut parts, &dg.summary_transcript, 90);
            } else if !dg.key_topics.is_empty() {
                push_unique_part(&mut parts, &dg.key_topics.iter().take(6).cloned().collect::<Vec<_>>().join(" "), 70);
            }
        }
    }

    trunc_clean(&parts.join(" | "), 260)
}

/// Pure-Rust builder (<5ms for 2,000 atoms) for EventArc clustering, intra-arc prev/next linkage,
/// universal SRT/article context envelopes, and neighbor-aware temporal embeddings.
pub fn build_temporal_context_graph(store: &mut VaultStore) -> GraphBuildStats {
    let mut stats = GraphBuildStats::default();
    if store.atoms.is_empty() {
        return stats;
    }

    // Reset graph pointers cleanly before rebuilding
    for a in &mut store.atoms {
        a.prev_atom_id = None;
        a.next_atom_id = None;
        if !a.clean {
            a.event_arc_id.clear();
        }
    }

    let mut clean_by_source: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, a) in store.atoms.iter().enumerate() {
        if a.clean {
            stats.total_clean += 1;
            clean_by_source
                .entry(a.source_id.clone())
                .or_default()
                .push(idx);
        }
    }

    // Step 1: Assign coherent EventArc IDs per source without crossing scene cuts
    for (src_id, idxs) in &mut clean_by_source {
        idxs.sort_by(|&ia, &ib| {
            store.atoms[ia]
                .start_ms
                .cmp(&store.atoms[ib].start_ms)
                .then_with(|| store.atoms[ia].atom_id.cmp(&store.atoms[ib].atom_id))
        });

        let mut arc_counter = 1usize;
        for pos in 0..idxs.len() {
            let cur_idx = idxs[pos];
            if !store.atoms[cur_idx].scene_id.trim().is_empty() {
                let sc = store.atoms[cur_idx].scene_id.clone();
                store.atoms[cur_idx].event_arc_id = sc;
                continue;
            }
            if store.atoms[cur_idx].is_photo() {
                store.atoms[cur_idx].event_arc_id = format!("photo_arc_{src_id}");
                continue;
            }
            if pos > 0 {
                let prev_idx = idxs[pos - 1];
                let prev = &store.atoms[prev_idx];
                let cur = &store.atoms[cur_idx];
                let gap = cur.start_ms.saturating_sub(prev.end_ms);
                let sim = if !prev.embedding.is_empty() && !cur.embedding.is_empty() {
                    dot_sim(&prev.embedding, &cur.embedding)
                } else {
                    1.0
                };
                if prev.is_photo() || gap > 12_000 || sim < 0.45 {
                    arc_counter += 1;
                }
            }
            store.atoms[cur_idx].event_arc_id = format!("arc_{src_id}_{arc_counter:03}");
        }
    }

    // Step 2: Populate universal context_text (SRT +-15s or Web Article caption/digest)
    let snapshot = store.atoms.clone();
    let mut snap_by_source: HashMap<&str, Vec<&MediaAtom>> = HashMap::new();
    for a in &snapshot {
        if a.clean {
            snap_by_source.entry(a.source_id.as_str()).or_default().push(a);
        }
    }
    for (idx, atom) in store.atoms.iter_mut().enumerate() {
        if !atom.clean {
            continue;
        }
        let siblings = snap_by_source
            .get(atom.source_id.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let dg = store.video_digests.get(&atom.source_id);
        let ctx = build_context_text_for_atom(&snapshot[idx], siblings, dg);
        if !ctx.is_empty() {
            atom.context_text = ctx;
            stats.context_texts_built += 1;
        }
    }

    // Step 3: Link prev_atom_id/next_atom_id & compute temporal_embedding strictly inside each (source_id, event_arc_id)
    let mut arc_groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut unique_arcs: HashSet<String> = HashSet::new();
    for (idx, a) in store.atoms.iter().enumerate() {
        if a.clean && !a.event_arc_id.is_empty() {
            unique_arcs.insert(format!("{}::{}", a.source_id, a.event_arc_id));
            arc_groups
                .entry((a.source_id.clone(), a.event_arc_id.clone()))
                .or_default()
                .push(idx);
        }
    }
    stats.event_arcs = unique_arcs.len();

    for (_, mut idxs) in arc_groups {
        idxs.sort_by(|&ia, &ib| {
            store.atoms[ia]
                .start_ms
                .cmp(&store.atoms[ib].start_ms)
                .then_with(|| store.atoms[ia].atom_id.cmp(&store.atoms[ib].atom_id))
        });

        let all_photos = idxs.iter().all(|&i| store.atoms[i].is_photo());
        for pos in 0..idxs.len() {
            let cur_i = idxs[pos];
            if pos > 0 {
                let prev_id = store.atoms[idxs[pos - 1]].atom_id.clone();
                store.atoms[cur_i].prev_atom_id = Some(prev_id);
                stats.linked_edges += 1;
            }
            if pos + 1 < idxs.len() {
                let next_id = store.atoms[idxs[pos + 1]].atom_id.clone();
                store.atoms[cur_i].next_atom_id = Some(next_id);
            }
        }

        if all_photos {
            let dim = store.atoms[idxs[0]].embedding.len();
            if dim > 0 {
                let mut arc_mean = vec![0.0f32; dim];
                let mut valid_cnt = 0usize;
                for &i in &idxs {
                    if store.atoms[i].embedding.len() == dim {
                        for (d, val) in store.atoms[i].embedding.iter().enumerate() {
                            arc_mean[d] += *val;
                        }
                        valid_cnt += 1;
                    }
                }
                if valid_cnt > 0 {
                    for x in &mut arc_mean {
                        *x /= valid_cnt as f32;
                    }
                    l2_normalize(&mut arc_mean);
                }
                for &i in &idxs {
                    if store.atoms[i].embedding.len() == dim {
                        let mut temp = vec![0.0f32; dim];
                        if valid_cnt >= 2 {
                            for d in 0..dim {
                                temp[d] = 0.75 * store.atoms[i].embedding[d] + 0.25 * arc_mean[d];
                            }
                        } else {
                            temp.copy_from_slice(&store.atoms[i].embedding);
                        }
                        l2_normalize(&mut temp);
                        store.atoms[i].temporal_embedding = temp;
                        stats.temporal_vecs_built += 1;
                    }
                }
            }
            continue;
        }

        // Video EventArc: window blend (-2: 0.045, -1: 0.18, 0: 0.55, +1: 0.18, +2: 0.045)
        let embs_snapshot: Vec<Vec<f32>> =
            idxs.iter().map(|&i| store.atoms[i].embedding.clone()).collect();
        for pos in 0..idxs.len() {
            let dim = embs_snapshot[pos].len();
            if dim == 0 {
                continue;
            }
            let mut blended = vec![0.0f32; dim];
            let offsets: [(isize, f32); 5] = [(-2, 0.045), (-1, 0.18), (0, 0.55), (1, 0.18), (2, 0.045)];
            for (off, w) in offsets {
                let npos = pos as isize + off;
                if npos >= 0 && (npos as usize) < embs_snapshot.len() {
                    let neighbor = &embs_snapshot[npos as usize];
                    if neighbor.len() == dim {
                        for d in 0..dim {
                            blended[d] += w * neighbor[d];
                        }
                    }
                }
            }
            l2_normalize(&mut blended);
            store.atoms[idxs[pos]].temporal_embedding = blended;
            stats.temporal_vecs_built += 1;
        }
    }

    stats
}

/// Encode story_embedding once on GPU for clean atoms that have context_text and lack story_embedding.
pub fn populate_story_embeddings(store: &mut VaultStore, work_dir: &Path) -> Result<usize> {
    let mut target_indices: Vec<usize> = Vec::new();
    let mut texts: Vec<String> = Vec::new();

    for (idx, a) in store.atoms.iter().enumerate() {
        if a.clean && a.story_embedding.is_empty() && !a.context_text.trim().is_empty() {
            target_indices.push(idx);
            texts.push(a.context_text.clone());
        }
    }
    if target_indices.is_empty() {
        return Ok(0);
    }

    let vecs = crate::encode_text_queries(&texts, work_dir, &store.model_id)?;
    let mut updated = 0usize;
    for (idx, v) in target_indices.into_iter().zip(vecs.into_iter()) {
        if !v.is_empty() {
            store.atoms[idx].story_embedding = v;
            updated += 1;
        }
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::ShotSize;

    fn mk_vid_atom(id: &str, src: &str, scene: &str, s_ms: u64, e_ms: u64, emb: Vec<f32>, tr: &str) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: "Movie Title".into(),
            uri: format!("{src}.mp4"),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: s_ms,
            end_ms: e_ms,
            width: 1920,
            height: 1080,
            shot_size: ShotSize::MS,
            transcript: tr.into(),
            clean: true,
            scene_id: scene.into(),
            embedding: emb,
            ..Default::default()
        }
    }

    #[test]
    fn temporal_graph_links_intra_arc_neighbors_without_crossing_scene_cuts() {
        let mut store = VaultStore {
            topic: "scam".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_vid_atom("a1", "film", "sc_01", 0, 4000, vec![1.0, 0.0], "Boarding flight at airport"),
                mk_vid_atom("a2", "film", "sc_01", 4000, 8000, vec![0.0, 1.0], ""),
                mk_vid_atom("b1", "film", "sc_02", 8500, 12500, vec![0.0, 1.0], "Compound gate slammed shut"),
            ],
            ..Default::default()
        };

        let stats = build_temporal_context_graph(&mut store);
        assert_eq!(stats.event_arcs, 2);
        assert_eq!(stats.linked_edges, 1);
        assert_eq!(stats.temporal_vecs_built, 3);

        // a1 <-> a2 linked inside sc_01; b1 in sc_02 MUST NOT link across cut to a2
        assert_eq!(store.atoms[0].prev_atom_id, None);
        assert_eq!(store.atoms[0].next_atom_id.as_deref(), Some("a2"));
        assert_eq!(store.atoms[1].prev_atom_id.as_deref(), Some("a1"));
        assert_eq!(store.atoms[1].next_atom_id, None);
        assert_eq!(store.atoms[2].prev_atom_id, None);

        // Silent a2 absorbs airport context & neighbor vector from a1!
        assert!(store.atoms[1].context_text.contains("Boarding flight"));
        assert!(store.atoms[1].temporal_embedding[0] > 0.20);
        assert!(store.atoms[2].temporal_embedding[0].abs() < 1e-5);
    }

    #[test]
    fn temporal_graph_preserves_web_photo_context_and_builds_srt_envelope() {
        let mut web_photo = MediaAtom {
            atom_id: "web_p1".into(),
            source_id: "news_01".into(),
            source_title: "Phnom Penh Raid Report".into(),
            uri: "raid.jpg".into(),
            kind: "photo".into(),
            phase: "now".into(),
            clean: true,
            context_text: "Armed officers inspect scam desks in Phnom Penh".into(),
            embedding: vec![1.0, 0.0],
            ..Default::default()
        };
        web_photo.action_caption = "police raid office".into();

        let mut store = VaultStore {
            topic: "raid".into(),
            model_id: "m".into(),
            atoms: vec![web_photo],
            ..Default::default()
        };

        let stats = build_temporal_context_graph(&mut store);
        assert_eq!(stats.context_texts_built, 1);
        assert_eq!(store.atoms[0].event_arc_id, "photo_arc_news_01");
        assert!(store.atoms[0].context_text.contains("Armed officers inspect scam desks"));
        assert!(store.atoms[0].context_text.contains("Phnom Penh Raid Report"));
    }
}

use anyhow::Result;
use cinecore_ir::{
    BeatTier, CandidatePick, CartridgeSpec, DirectorBlueprint, MediaAtom, MediaMode, Mood,
    ShotSize, SolvedNode, SolvedTimeline, StoryNode, VaultStore,
};
use std::collections::HashSet;

pub fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn phash_hamming(a: &str, b: &str) -> u32 {
    if a.is_empty() || b.is_empty() {
        return 64;
    }
    match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
        (Ok(va), Ok(vb)) => (va ^ vb).count_ones(),
        _ => 64,
    }
}

fn word_set(s: &str) -> HashSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect()
}

fn motion_mood_score(mood: Mood, motion: f32) -> f64 {
    match mood {
        Mood::Reflective | Mood::Nostalgic | Mood::Warm => (1.0 - (motion as f64 * 4.5).min(1.0)).max(0.0),
        Mood::Tense | Mood::Action => (motion as f64 * 5.0).min(1.0),
        Mood::Neutral => 0.4,
    }
}

/// Score one StoryNode against one MediaAtom using CartridgeSpec rules.
pub fn score_unary(
    node: &StoryNode,
    node_emb: Option<&[f32]>,
    atom: &MediaAtom,
    cartridge: &CartridgeSpec,
) -> Option<(f64, String)> {
    if !atom.clean {
        return None;
    }
    if !atom.is_photo() && atom.width > 0 && atom.width < cartridge.min_width {
        return None;
    }

    // Strict Hero source isolation when Editor pinned a required_source_id
    if node.tier == BeatTier::Hero {
        if let Some(req_id) = &node.required_source_id {
            if &atom.source_id != req_id {
                return None;
            }
        }
    }

    // Strict Entity Scope isolation (prevents mixing different actors in multi-star docs)
    if let Some(req_scope) = &node.required_scope {
        if !atom.tags.iter().any(|t| t == req_scope) {
            return None;
        }
    }

    // Strict MediaMode matching
    match node.media_mode {
        MediaMode::Photo if !atom.is_photo() => return None,
        MediaMode::Film if atom.is_photo() => return None,
        MediaMode::Interview if atom.phase != "interview" => return None,
        _ => {}
    }

    // Hard Scene Lock (CineCore 2.0 Narrative Engine)
    if let Some(req_scene) = &node.required_scene_id {
        if &atom.scene_id != req_scene {
            return None;
        }
    }

    let mut score = 0.0f64;

    // 1. SigLIP2-So400m temporal mean-pooled cosine similarity
    let sim = node_emb.map(|ne| cosine_sim(ne, &atom.embedding) as f64).unwrap_or(0.0);
    score += sim * cartridge.semantic_weight;

    // 1b. Soft Scene & Character affinity (CineCore 2.0)
    if !node.preferred_scene_ids.is_empty() {
        if !atom.scene_id.is_empty() && node.preferred_scene_ids.iter().any(|s| s == &atom.scene_id) {
            score += 14.0;
        } else {
            score -= 6.0;
        }
    }
    if !node.required_characters.is_empty() {
        let cap_low = atom.action_caption.to_ascii_lowercase();
        let ch_hits = node
            .required_characters
            .iter()
            .filter(|rc| {
                let r_low = rc.to_ascii_lowercase();
                atom.characters.iter().any(|c| c.eq_ignore_ascii_case(rc)) || cap_low.contains(&r_low)
            })
            .count();
        if ch_hits > 0 {
            score += (ch_hits as f64 * 8.0).min(16.0);
        } else {
            score -= 4.0;
        }
    }

    // 2. Whisper/SRT transcript + LLM action caption + 2fps dense labels
    let cue_words = word_set(&format!("{} {}", node.effective_cue(), node.quote_keywords.join(" ")));
    let transcript_words = word_set(&format!(
        "{} {} {}",
        atom.transcript,
        atom.action_caption,
        atom.dense_labels.join(" ")
    ));
    let transcript_overlap = cue_words.intersection(&transcript_words).count() as f64;
    score += transcript_overlap * cartridge.transcript_weight;

    let meta_words = word_set(&format!("{} {}", atom.source_title, atom.tags.join(" ")));
    let meta_overlap = (cue_words.intersection(&meta_words).count() as f64).min(2.0);
    score += meta_overlap * (cartridge.transcript_weight * 0.25);

    // 3. Motion energy vs Mood alignment
    let m_fit = motion_mood_score(node.mood, atom.motion_energy);
    score += m_fit * cartridge.motion_match_weight;

    // 4. Lip-flap rule: forbid talking-head lip-flap on BROLL, reward it on QUOTE
    match node.tier {
        BeatTier::Broll if cartridge.forbid_lip_flap_on_broll && atom.has_lip_flap => {
            score -= 8.0;
        }
        BeatTier::Quote if atom.has_lip_flap => {
            score += 5.0;
        }
        _ => {}
    }

    // 5. Phase affinity (explicit THEN vs NOW phase lock + Photo bonus)
    if let Some(req_phase) = &node.required_phase {
        if &atom.phase == req_phase {
            score += 8.0;
        } else {
            score -= 12.0;
        }
    } else if node.media_mode == MediaMode::Photo && atom.phase == "now" {
        score += 2.0;
    }

    // 6. Clean frame preference: gently break ties against clips with corner TV/channel bugs
    if atom.has_corner_bug {
        score -= 0.35;
    }

    let scene_tag = if atom.scene_id.is_empty() {
        String::new()
    } else {
        format!(" | {}", atom.scene_id)
    };
    let reason = format!(
        "SigLIP={:.3} | {:?} | motion={:.3}{} | {}{}",
        sim,
        atom.shot_size,
        atom.motion_energy,
        if atom.has_lip_flap { " | speech" } else { " | no-speech" },
        atom.source_id,
        scene_tag
    );
    Some((score, reason))
}

fn transition_penalty(
    prev_node: Option<&StoryNode>,
    cur_node: &StoryNode,
    prev: &MediaAtom,
    cur: &MediaAtom,
    cartridge: &CartridgeSpec,
) -> f64 {
    let mut pen = 0.0f64;
    // Penalize consecutive same shot size (especially CU -> CU)
    if prev.shot_size != ShotSize::Unknown && prev.shot_size == cur.shot_size {
        pen += if cur.shot_size == ShotSize::CU {
            cartridge.shot_variety_penalty * 1.4
        } else {
            cartridge.shot_variety_penalty * 0.8
        };
    }

    let same_scene = !prev.scene_id.is_empty() && prev.scene_id == cur.scene_id;
    let same_arc = match (
        prev_node.and_then(|n| n.narrative_arc.as_deref()),
        cur_node.narrative_arc.as_deref(),
    ) {
        (Some(a), Some(b)) if !a.is_empty() && a == b => true,
        _ => false,
    };

    if same_scene {
        // Inside a locked narrative scene: reward chronological progression & WS->MS->CU cinema grammar
        if cur.start_ms >= prev.start_ms {
            pen -= 5.5;
        } else {
            pen += 10.0;
        }
        match (prev.shot_size, cur.shot_size) {
            (ShotSize::WS, ShotSize::MS) | (ShotSize::MS, ShotSize::CU) => pen -= 1.5,
            _ => {}
        }
    } else {
        if same_arc && cur_node.required_scene_id.is_none() {
            // Opt-in sequential storytelling arc: prefer forward movement, penalize jumping backward in plot time
            if cur.source_id == prev.source_id {
                if cur.start_ms >= prev.start_ms {
                    pen -= 4.0;
                } else {
                    pen += 14.0;
                }
            } else if cur.source_id > prev.source_id {
                pen -= 2.0;
            } else {
                pen += 16.0;
            }
        }
        if prev.source_id == cur.source_id {
            // Outside locked scenes, penalize consecutive shots from the same source video within 15s
            if !same_arc {
                if prev.is_photo() || prev.start_ms.abs_diff(cur.start_ms) < 15_000 {
                    pen += cartridge.same_source_penalty;
                } else {
                    pen += cartridge.same_source_penalty * 0.35;
                }
            }
            if cartridge.chronological_weight > 0.0 && !same_arc {
                if cur.start_ms >= prev.start_ms {
                    pen -= cartridge.chronological_weight;
                } else {
                    pen += cartridge.chronological_weight * 1.5;
                }
            }
        }
    }

    // Penalize jarring brightness jump
    if (prev.luma - cur.luma).abs() > 0.35 {
        pen += cartridge.luma_jump_penalty;
    }
    pen
}

#[derive(Clone)]
struct BeamState {
    score: f64,
    picks: Vec<Option<usize>>,
    used_atoms: HashSet<usize>,
    used_phashes: Vec<String>,
}

/// Global Beam Search Sequence Solver over StoryNodes (enforces ZeroRepeat, Hero strictness, and smooth continuity).
pub fn solve_sequence(
    bp: &DirectorBlueprint,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    node_embeddings: Option<&[Vec<f32>]>,
    beam_width: usize,
) -> Result<SolvedTimeline> {
    let k_beam = beam_width.max(1);
    let mut node_cands: Vec<Vec<(usize, f64, String)>> = Vec::with_capacity(bp.nodes.len());

    for (n_idx, node) in bp.nodes.iter().enumerate() {
        let emb = node_embeddings.and_then(|v| v.get(n_idx)).map(Vec::as_slice);
        let mut cands: Vec<(usize, f64, String)> = vault
            .atoms
            .iter()
            .enumerate()
            .filter_map(|(a_idx, atom)| {
                score_unary(node, emb, atom, cartridge).map(|(sc, r)| (a_idx, sc, r))
            })
            .collect();
        cands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        cands.truncate(40);
        node_cands.push(cands);
    }

    let mut beam = vec![BeamState {
        score: 0.0,
        picks: Vec::with_capacity(bp.nodes.len()),
        used_atoms: HashSet::new(),
        used_phashes: Vec::new(),
    }];

    for (n_idx, cands) in node_cands.iter().enumerate() {
        let prev_node = n_idx.checked_sub(1).and_then(|pi| bp.nodes.get(pi));
        let cur_node = &bp.nodes[n_idx];
        let mut next_beam: Vec<BeamState> = Vec::new();
        for state in &beam {
            let prev_atom = state.picks.last().and_then(|o| o.map(|i| &vault.atoms[i]));
            let mut extended = false;

            for &(a_idx, u_score, _) in cands {
                if state.used_atoms.contains(&a_idx) {
                    continue;
                }
                let atom = &vault.atoms[a_idx];
                // Hard pHash near-duplicate guard (except distinct HERO overrides if vault is tiny)
                if !atom.phash.is_empty() && state.used_phashes.iter().any(|ph| phash_hamming(ph, &atom.phash) <= 3) {
                    continue;
                }
                let pen = prev_atom
                    .map(|pa| transition_penalty(prev_node, cur_node, pa, atom, cartridge))
                    .unwrap_or(0.0);
                let mut ns = state.clone();
                ns.score += u_score - pen;
                ns.picks.push(Some(a_idx));
                ns.used_atoms.insert(a_idx);
                if !atom.phash.is_empty() {
                    ns.used_phashes.push(atom.phash.clone());
                }
                next_beam.push(ns);
                extended = true;
            }

            if !extended {
                // Retry without pHash strictness if candidate pool is very tight, still enforcing unique atom_id
                for &(a_idx, u_score, _) in cands {
                    if state.used_atoms.contains(&a_idx) {
                        continue;
                    }
                    let atom = &vault.atoms[a_idx];
                    let pen = prev_atom
                        .map(|pa| transition_penalty(prev_node, cur_node, pa, atom, cartridge))
                        .unwrap_or(0.0);
                    let mut ns = state.clone();
                    ns.score += u_score - pen;
                    ns.picks.push(Some(a_idx));
                    ns.used_atoms.insert(a_idx);
                    next_beam.push(ns);
                    extended = true;
                    break;
                }
            }

            if !extended {
                let mut ns = state.clone();
                ns.score -= 100.0;
                ns.picks.push(None);
                next_beam.push(ns);
            }
        }

        next_beam.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        next_beam.truncate(k_beam);
        beam = next_beam;
    }

    let best = beam.into_iter().next().unwrap();
    let mut solved_nodes = Vec::with_capacity(bp.nodes.len());

    for (idx, node) in bp.nodes.iter().enumerate() {
        let chosen_idx = best.picks[idx];
        let chosen_id = chosen_idx.map(|i| vault.atoms[i].atom_id.clone());

        let mut top3: Vec<CandidatePick> = Vec::new();
        if let Some(ci) = chosen_idx {
            let ca = &vault.atoms[ci];
            let (_, reason) = score_unary(
                node,
                node_embeddings.and_then(|v| v.get(idx)).map(Vec::as_slice),
                ca,
                cartridge,
            )
            .unwrap_or((0.0, "selected".into()));
            let sc = node_cands[idx].iter().find(|x| x.0 == ci).map(|x| x.1).unwrap_or(0.0);
            top3.push(CandidatePick {
                atom_id: ca.atom_id.clone(),
                score: sc,
                reason,
            });
        }
        for &(a_idx, sc, ref reason) in &node_cands[idx] {
            if top3.len() >= 5 {
                break;
            }
            if Some(a_idx) != chosen_idx {
                top3.push(CandidatePick {
                    atom_id: vault.atoms[a_idx].atom_id.clone(),
                    score: sc,
                    reason: reason.clone(),
                });
            }
        }

        solved_nodes.push(SolvedNode {
            node: node.clone(),
            chosen_atom_id: chosen_id,
            top_candidates: top3,
        });
    }

    Ok(SolvedTimeline {
        project_name: bp.project_name.clone(),
        video_title: bp.video_title.clone(),
        cartridge_name: cartridge.name.clone(),
        voice_path: bp.voice_path.clone(),
        srt_path: bp.srt_path.clone(),
        bgm_path: bp.bgm_path.clone(),
        watermark_label: bp.watermark_label.clone(),
        nodes: solved_nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_atom(id: &str, src: &str, scene: &str, start: u64, end: u64, shot: ShotSize, chars: &[&str]) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: src.into(),
            uri: format!("{id}.mp4"),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: start,
            end_ms: end,
            width: 1920,
            height: 1080,
            luma: 0.45,
            motion_energy: 0.15,
            shot_size: shot,
            has_lip_flap: false,
            transcript: String::new(),
            action_caption: String::new(),
            phash: String::new(),
            clean: true,
            tags: vec!["film_nmb".into()],
            embedding: vec![1.0, 0.0],
            thumb_path: String::new(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: scene.into(),
            characters: chars.iter().map(|s| s.to_string()).collect(),
            dense_labels: vec![],
            virtual_url: None,
        }
    }

    fn mk_cartridge() -> CartridgeSpec {
        CartridgeSpec {
            name: "test".into(),
            description: String::new(),
            min_width: 640,
            min_clip_ms: 1800,
            max_clip_ms: 4500,
            hero_max_clip_ms: 6500,
            forbid_lip_flap_on_broll: true,
            chronological_weight: 0.0,
            semantic_weight: 30.0,
            transcript_weight: 1.5,
            motion_match_weight: 4.0,
            shot_variety_penalty: 2.5,
            luma_jump_penalty: 2.0,
            same_source_penalty: 2.2,
            dissolve_on_section: true,
            dissolve_on_photo_shift: true,
            dissolve_all: false,
            dissolve_ms: 450,
            show_section_titles: true,
            show_lower_thirds: true,
            grain_opacity: 0.25,
            vignette_opacity: 0.85,
            bgm_volume: 0.14,
            quote_volume: 0.92,
            watermark_opacity: 0.35,
        }
    }

    fn mk_node(id: usize, req_scene: Option<&str>, req_chars: &[&str]) -> StoryNode {
        StoryNode {
            id,
            start_ms: (id as u64 - 1) * 3000,
            end_ms: id as u64 * 3000,
            narration: "test narration".into(),
            visual_cue: "test cue".into(),
            tier: BeatTier::Broll,
            media_mode: MediaMode::Film,
            mood: Mood::Tense,
            section_number: None,
            section_title: String::new(),
            is_hook: false,
            is_title_card: false,
            is_section_start: false,
            lower_third_label: String::new(),
            required_source_id: None,
            required_scope: None,
            required_phase: None,
            quote_keywords: vec![],
            required_scene_id: req_scene.map(str::to_string),
            preferred_scene_ids: vec![],
            required_characters: req_chars.iter().map(|s| s.to_string()).collect(),
            dense_2fps_action: false,
            narrative_arc: None,
        }
    }

    #[test]
    fn scene_lock_and_intra_scene_chronology_work() {
        let cart = mk_cartridge();
        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_atom("s1_b", "p1", "scene_001", 10_000, 13_000, ShotSize::MS, &["Pan Sheng"]),
                mk_atom("s1_a", "p1", "scene_001", 2_000, 5_000, ShotSize::WS, &["Pan Sheng"]),
                mk_atom("s2_other", "p2", "scene_002", 20_000, 23_000, ShotSize::WS, &["Anna"]),
            ],
        };
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            video_title: "v".into(),
            watermark_label: String::new(),
            voice_path: String::new(),
            srt_path: String::new(),
            bgm_path: String::new(),
            nodes: vec![
                mk_node(1, Some("scene_001"), &["Pan Sheng"]),
                mk_node(2, Some("scene_001"), &["Pan Sheng"]),
            ],
        };
        let solved = solve_sequence(&bp, &vault, &cart, None, 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("s1_a"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("s1_b"));
        // Verify scene_002 was strictly excluded by required_scene_id
        for sn in &solved.nodes {
            assert!(sn.top_candidates.iter().all(|c| c.atom_id != "s2_other"));
        }
    }

    #[test]
    fn required_character_affinity_boosts_matching_atom() {
        let cart = mk_cartridge();
        let node = mk_node(1, None, &["Anna"]);
        let anna = mk_atom("a1", "p1", "scene_005", 1000, 4000, ShotSize::CU, &["Anna"]);
        let pan = mk_atom("p1", "p1", "scene_005", 1000, 4000, ShotSize::CU, &["Pan Sheng"]);
        let (sa, _) = score_unary(&node, None, &anna, &cart).unwrap();
        let (sp, _) = score_unary(&node, None, &pan, &cart).unwrap();
        assert!(sa > sp + 10.0);
    }

    #[test]
    fn opt_in_narrative_arc_enforces_order_only_when_enabled() {
        let cart = mk_cartridge();
        let early = mk_atom("early", "nmb_part01", "scene_010", 20_000, 24_000, ShotSize::MS, &["Pan Sheng"]);
        let late_same = mk_atom("late_same", "nmb_part01", "scene_020", 80_000, 84_000, ShotSize::WS, &["Pan Sheng"]);
        let earlier_jump = mk_atom("earlier_jump", "nmb_part01", "scene_005", 5_000, 9_000, ShotSize::WS, &["Pan Sheng"]);
        let prev_part_back = mk_atom("prev_part", "nmb_part01", "scene_005", 5_000, 9_000, ShotSize::WS, &["Pan Sheng"]);
        let later_part = mk_atom("later_part", "nmb_part02", "scene_030", 10_000, 14_000, ShotSize::MS, &["Anna"]);

        let mut arc_n1 = mk_node(1, None, &[]);
        arc_n1.narrative_arc = Some("pan_sheng_arc".into());
        let mut arc_n2 = mk_node(2, None, &[]);
        arc_n2.narrative_arc = Some("pan_sheng_arc".into());

        // Forward inside same part beats backward inside same part
        let fwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &early, &late_same, &cart);
        let bwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &early, &earlier_jump, &cart);
        assert!(fwd_pen < 0.0);
        assert!(bwd_pen > 10.0);

        // Moving backward across parts (part02 -> part01) penalized strongly when arc active
        let cross_bwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &later_part, &prev_part_back, &cart);
        assert!(cross_bwd_pen >= 16.0);

        // When narrative_arc is None (creative freedom mode), jumping backward across parts carries zero arc penalty
        let free_n1 = mk_node(1, None, &[]);
        let free_n2 = mk_node(2, None, &[]);
        let free_pen = transition_penalty(Some(&free_n1), &free_n2, &later_part, &prev_part_back, &cart);
        assert_eq!(free_pen, 0.0);
    }
}

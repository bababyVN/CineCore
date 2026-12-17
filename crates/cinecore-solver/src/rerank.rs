use crate::score_unary_with_digest;
use cinecore_ir::{CandidatePick, MediaAtom, Mood, StoryNode, VaultStore, VisualStrategy};
use std::collections::HashSet;

/// Enforce No See-Say & Visual Subtext alignment: when `visual_subtext` or non-Literal strategy is set,
/// score visual mood / card vibes explicitly without leaking abstract narration text.
pub fn compute_visual_subtext_bonus(node: &StoryNode, atom: &MediaAtom) -> f64 {
    let non_literal = node.visual_strategy != VisualStrategy::Literal && !node.explicit_evidence();
    if !non_literal {
        return 0.0;
    }
    let Some(card) = &atom.scene_card else {
        return 0.0;
    };
    let mut bonus = 0.0;
    let target_mood = node.visual_mood.unwrap_or(node.mood);
    let vibes_low: Vec<String> = card.vibes.iter().map(|v| v.to_ascii_lowercase()).collect();
    let has_vibe = |keys: &[&str]| vibes_low.iter().any(|v| keys.iter().any(|k| v.contains(k)));
    match target_mood {
        Mood::Sad | Mood::Reflective | Mood::Nostalgic => {
            if has_vibe(&["sad", "melancholic", "calm", "reflective"]) {
                bonus += 2.2;
            }
        }
        Mood::Tense | Mood::Curious => {
            if has_vibe(&["tense", "suspense", "curious", "mysterious", "shock"]) {
                bonus += 2.2;
            }
        }
        Mood::Action => {
            if has_vibe(&["epic", "dramatic", "tense"]) {
                bonus += 2.0;
            }
        }
        Mood::Funny => {
            if has_vibe(&["funny", "absurd", "joyful"]) {
                bonus += 2.0;
            }
        }
        _ => {}
    }
    if node.visual_strategy == VisualStrategy::IronicContrast && !atom.has_lip_flap {
        bonus += 0.6;
    }
    bonus
}

/// Collect up to `max_k` clean candidates starting with `chosen_idx`, prioritizing distinct `source_id`
/// variety first so Top-5 reranking never wastes slots on duplicate frames from one source clip.
pub fn collect_diverse_top_candidates(
    node: &StoryNode,
    node_emb: Option<&[f32]>,
    chosen_idx: Option<usize>,
    cands: &[(usize, f64, String)],
    vault: &VaultStore,
    cartridge: &cinecore_ir::CartridgeSpec,
    max_k: usize,
) -> Vec<CandidatePick> {
    let mut out = Vec::with_capacity(max_k);
    let mut seen_atoms: HashSet<usize> = HashSet::new();
    let mut seen_sources: HashSet<String> = HashSet::new();

    let evidence=|a:&MediaAtom|crate::coverage::measure(node,node_emb,a);
    if let Some(ci) = chosen_idx {
        let ca = &vault.atoms[ci];
        let (_, reason) = score_unary_with_digest(
            node,
            node_emb,
            ca,
            vault.video_digests.get(&ca.source_id),
            cartridge,
        )
        .unwrap_or((0.0, "selected".into()));
        let sc = cands.iter().find(|x| x.0 == ci).map(|x| x.1).unwrap_or(0.0);
        let matched=evidence(ca);
        out.push(CandidatePick {
            visual_similarity: matched.similarity,
            window: matched.window,
            atom_id: ca.atom_id.clone(),
            score: sc,
            reason,
        });
        seen_atoms.insert(ci);
        seen_sources.insert(ca.source_id.clone());
    }

    // Pass 1: distinct source_id diversity first
    for &(a_idx, sc, ref reason) in cands {
        if out.len() >= max_k {
            break;
        }
        if seen_atoms.contains(&a_idx) {
            continue;
        }
        let sid = &vault.atoms[a_idx].source_id;
        if seen_sources.insert(sid.clone()) {
            let matched=evidence(&vault.atoms[a_idx]);
            out.push(CandidatePick {
                visual_similarity: matched.similarity,
                window: matched.window,
                atom_id: vault.atoms[a_idx].atom_id.clone(),
                score: sc,
                reason: reason.clone(),
            });
            seen_atoms.insert(a_idx);
        }
    }

    // Pass 2: fill remaining slots up to max_k if fewer than max_k unique sources exist
    for &(a_idx, sc, ref reason) in cands {
        if out.len() >= max_k {
            break;
        }
        if seen_atoms.insert(a_idx) {
            let matched=evidence(&vault.atoms[a_idx]);
            out.push(CandidatePick {
                visual_similarity: matched.similarity,
                window: matched.window,
                atom_id: vault.atoms[a_idx].atom_id.clone(),
                score: sc,
                reason: reason.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{BeatTier, CartridgeSpec, MediaMode, SceneCard};

    #[test]
    fn diverse_top_candidates_prefers_distinct_sources() {
        let mk = |id: &str, sid: &str| MediaAtom {
            atom_id: id.into(),
            source_id: sid.into(),
            clean: true,
            ..Default::default()
        };
        let vault = VaultStore {
            atoms: vec![
                mk("a1", "srcA"),
                mk("a2", "srcA"),
                mk("a3", "srcA"),
                mk("b1", "srcB"),
                mk("c1", "srcC"),
            ],
            ..Default::default()
        };
        let node = StoryNode {
            id: 1,
            tier: BeatTier::Broll,
            media_mode: MediaMode::Film,
            ..Default::default()
        };
        let cart: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
        let cands = vec![
            (0, 10.0, "a1".into()),
            (1, 9.8, "a2".into()),
            (2, 9.5, "a3".into()),
            (3, 8.9, "b1".into()),
            (4, 8.5, "c1".into()),
        ];
        let picks = collect_diverse_top_candidates(&node, None, Some(0), &cands, &vault, &cart, 5);
        assert_eq!(picks.len(), 5);
        // srcB and srcC must rank right after chosen srcA (#0), ahead of duplicate srcA #1/#2
        assert_eq!(picks[1].atom_id, "b1");
        assert_eq!(picks[2].atom_id, "c1");
    }

    #[test]
    fn subtext_bonus_rewards_matching_card_vibe() {
        let mut node = StoryNode {
            visual_subtext: "Lonely corridor silhouette".into(),
            visual_strategy: VisualStrategy::IronicContrast,
            visual_mood: Some(Mood::Reflective),
            ..Default::default()
        };
        node.narration = "He celebrated his massive success".into();
        let atom = MediaAtom {
            scene_card: Some(SceneCard {
                vibes: vec!["calm_reflective".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(compute_visual_subtext_bonus(&node, &atom) >= 2.0);
    }
}

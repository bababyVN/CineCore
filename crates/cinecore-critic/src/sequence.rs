//! Sequence pass over the final choices, including returns to an earlier storyline.
use crate::editorial::EditorialPlan;
use cinecore_ir::{Continuity, MediaAtom, SolvedTimeline, VisualStrategy};
use std::collections::HashMap;

pub(super) fn links(
    tl: &SolvedTimeline,
    atoms: &HashMap<&str, &MediaAtom>,
    plan: &mut EditorialPlan,
    selected: bool,
) {
    let nodes: Vec<_> = tl.nodes.iter().map(|s| &s.node).collect();
    let take = |i: usize| {
        tl.nodes[i]
            .chosen_atom_id
            .as_deref()
            .and_then(|id| atoms.get(id).copied())
    };
    for (i, n) in nodes.iter().enumerate() {
        let j = match cinecore_ir::cause_index(&nodes, i) {
            Ok(Some(j)) => j,
            Ok(None) => continue,
            Err(reason) => {
                let b = &mut plan.beats[i];
                if b.blockers.is_empty() {
                    plan.blocked_beats.push(n.id);
                }
                b.blockers.push(reason);
                continue;
            }
        };
        let end = plan.beats[j].source_out_us;
        let b = &mut plan.beats[i];
        b.cause_id = Some(nodes[j].id);
        b.inferred_cause = n.direction.cause_beat.is_none();
        if !selected || n.visual_strategy != VisualStrategy::Literal {
            continue;
        }
        let (Some(a), Some(c), Some(end), Some(start)) = (take(j), take(i), end, b.source_in_us)
        else {
            continue;
        };
        let status = cinecore_ir::continuity(
            a,
            end.saturating_add(a.source_origin_ms.saturating_mul(1000)),
            c,
            start.saturating_add(c.source_origin_ms.saturating_mul(1000)),
        );
        b.continuity = Some(status);
        if status == Continuity::Reversed && !b.inferred_cause {
            if b.blockers.is_empty() {
                plan.blocked_beats.push(n.id);
            }
            b.blockers.push(format!("reversed_cause_{}", nodes[j].id));
        } else if status != Continuity::SameEvent {
            if b.review.is_empty() {
                plan.review_beats.push(n.id);
            }
            b.review.push(format!("verify_reaction_to_{}", nodes[j].id));
        }
    }
}

pub(super) fn audit(
    tl: &SolvedTimeline,
    atoms: &HashMap<&str, &MediaAtom>,
    plan: &mut EditorialPlan,
) {
    let mut last = HashMap::new();

    let mut images = HashMap::new();
    let mut streak = 0;
    let mut last_tone = None;
    let mut shifts = Vec::new();
    for (i, s) in tl.nodes.iter().enumerate() {
        let n = &s.node;
        let b = &mut plan.beats[i];
        let Some(a) = s
            .chosen_atom_id
            .as_deref()
            .and_then(|id| atoms.get(id).copied())
        else {
            last_tone = None;
            streak = 0;
            continue;
        };
        let mut issues = Vec::new();
        let literal = n.visual_strategy == VisualStrategy::Literal;
        let arc = n.narrative_arc.as_deref().filter(|v| !v.trim().is_empty());
        if let Some(key) = arc.filter(|_| literal) {
            let start = b
                .source_in_us
                .unwrap_or(0)
                .saturating_add(a.source_origin_ms.saturating_mul(1000));
            if !a.is_photo() && !a.source_id.is_empty() {
                if let Some((old, at)) = last.insert((key, a.source_id.as_str()), (n.id, start)) {
                    if start < at {
                        issues.push(format!("check_story_order_after_{old}"));
                    }
                }
            }
        }
        if a.phash.len() >= 12 && !a.phash.chars().all(|c| c == '0') {
            if let Some((old, at)) = images.insert(a.phash.as_str(), (n.id, n.start_ms)) {
                if n.start_ms.saturating_sub(at) < 30000 && n.pinned_atom_id.is_none() {
                    issues.push(format!("check_repeated_image_{old}"));
                }
            }
        }
        if n.is_section_start || !literal {
            streak = 0;
            last_tone = None;
            shifts.clear();
        }
        let tone = b.reading.as_ref().and_then(|r| r.tone.clone());
        if literal && tone.is_some() && last_tone.is_some() && tone != last_tone {
            shifts.push(n.start_ms);
            shifts.retain(|&at| n.start_ms.saturating_sub(at) < 8000);
            if shifts.len() == 3 {
                issues.push("three_visual_tone_changes_in_8s".into());
            }
        }
        last_tone = if literal { tone } else { None };
        if b.reading.as_ref().is_some_and(|r| r.tone_conflict) {
            streak += 1;
        } else {
            streak = 0;
        }
        if streak == 3 {
            issues.push("sustained_mood_mismatch".into());
        }
        if let Some(map) = tl
            .music_structure
            .as_ref()
            .filter(|_| !tl.premixed && tl.bgm_by_mood.is_empty() && !tl.bgm_path.is_empty())
        {
            if map.path == tl.bgm_path
                && n.important_audio()
                && map
                    .drop_ms
                    .is_some_and(|at| at >= n.start_ms.saturating_sub(n.j_cut_ms) && at < n.end_ms)
            {
                issues.push("music_drop_over_protected_audio".into());
            }
        }
        if !issues.is_empty() {
            if b.review.is_empty() {
                plan.review_beats.push(n.id);
            }
            b.review.extend(issues);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{SolvedNode, StoryNode, VaultStore};
    #[test]
    fn editorial_detects_out_of_order_return_across_storylines() {
        let mut tl = SolvedTimeline::default();
        let mut vault = VaultStore::default();
        for (i, start) in [8000, 12000, 1000].into_iter().enumerate() {
            let id = format!("a{i}");
            vault.atoms.push(MediaAtom {
                atom_id: id.clone(),
                kind: "video".into(),
                source_id: "s".into(),
                start_ms: start,
                end_ms: start + 2000,
                clean: true,
                ..Default::default()
            });
            tl.nodes.push(SolvedNode {
                node: StoryNode {
                    id: i + 1,
                    start_ms: i as u64 * 2000,
                    end_ms: i as u64 * 2000 + 2000,
                    narrative_arc: Some(if i == 1 { "other" } else { "main" }.into()),
                    ..Default::default()
                },
                chosen_atom_id: Some(id),
                ..Default::default()
            });
        }
        let p = EditorialPlan::selected(&tl, &vault, None);
        assert!(p.beats[2]
            .review
            .iter()
            .any(|s| s == "check_story_order_after_1"));
    }
}

//! Local chapter anchors for narration. These are research and edit metadata,
//! never a directive to change genre, insert a title, or move a word.
use crate::{BeatTier, ShotRole, StoryNode};
use std::collections::{BTreeMap, BTreeSet};

const MIN_LONG_MS: u64 = 600_000;
const TARGET_MS: u64 = 300_000;
const MIN_PART_MS: u64 = 150_000;

fn words(nodes: &[StoryNode]) -> BTreeSet<String> {
    nodes
        .iter()
        .flat_map(|n| n.narration.split(|ch: char| !ch.is_alphanumeric()))
        .filter(|word| word.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

fn boundary(nodes: &[StoryNode], index: usize, pause: u64) -> Option<i64> {
    let left = &nodes[index - 1];
    let right = &nodes[index];
    let end = left
        .narration
        .trim_end()
        .trim_end_matches(['"', '”', '’', '»', '」', ')']);
    if right.narration.trim().is_empty()
        || end.ends_with(['?', '？', ':', '：', ',', '，', '…', '—'])
        || right.direction.cause_beat.is_some()
        || right.shot_role() == ShotRole::Reaction
        || left.tier == BeatTier::Quote && right.tier == BeatTier::Quote
        || left
            .narrative_arc
            .as_ref()
            .is_some_and(|a| !a.trim().is_empty() && Some(a) == right.narrative_arc.as_ref())
    {
        return None;
    }
    let line = right.narration.trim_start().to_lowercase();
    let transition = [
        "nhiều năm sau",
        "trong khi đó",
        "tuy nhiên",
        "mặt khác",
        "cùng lúc đó",
        "quay trở lại",
        "chuyển sang",
        "đến năm ",
        "meanwhile",
        "years later",
        "however",
        "back in ",
        "on the other hand",
        "by contrast",
        "next,",
        "the next day",
        "finally,",
        "その後",
        "一方",
        "与此同时",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix));
    let sentence = end.ends_with(['.', '!', '。', '！']);
    let before = words(&nodes[index.saturating_sub(3)..index]);
    let after = words(&nodes[index..(index + 3).min(nodes.len())]);
    let shared = before.intersection(&after).count();
    let changed = before.len().min(after.len()) >= 4 && 5 * shared < before.len().min(after.len());
    let block = left.visual_block_id.is_some() && left.visual_block_id == right.visual_block_id;
    Some(
        26 * i64::from(sentence)
            + 44 * i64::from(transition)
            + 16 * i64::from(changed)
            + (pause.min(2_000) / 65) as i64
            - 18 * i64::from(block),
    )
}

/// Preserve numbered headings (including non-monotonic labels), propagate
/// membership to their following beats and leave any introduction unnumbered.
/// Without headings, find nearby editorial boundaries on the actual beat
/// clock. Original cue gaps are optional and aligned by beat position.
/// An inferred number does not enable the title/overlay flags.
pub fn assign_chapters(nodes: &mut [StoryNode], original_gaps: &[u64]) {
    if nodes
        .iter()
        .any(|n| n.section_number.is_some() || n.is_section_start)
    {
        let mut active = None;
        let mut active_title = String::new();
        let mut reserved: BTreeSet<_> = nodes.iter().filter_map(|n| n.section_number).collect();
        let mut free = 1;
        for node in nodes {
            let previous = active;
            if node.is_section_start && node.section_number.is_none() {
                while reserved.contains(&free) {
                    free += 1;
                }
                reserved.insert(free);
                node.section_number = Some(free);
            }
            if node.section_number.is_some() {
                active = node.section_number;
            }
            if previous != active || node.is_section_start {
                active_title = node.section_title.clone();
            } else if active.is_some() && node.section_title.trim().is_empty() {
                node.section_title = active_title.clone();
            }
            node.section_number = active;
        }
        return;
    }
    let Some(first) = nodes.first() else { return };
    let start = first.start_ms;
    let end = nodes.last().unwrap().end_ms;
    let duration = end.saturating_sub(start);
    if duration < MIN_LONG_MS {
        return;
    }
    // Do not divide the span between a stated cause and its reaction even
    // when the script uses sparse, non-sequential beat IDs.
    let positions: BTreeMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let mut protected_until = vec![0; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if let Some(&from) = node.direction.cause_beat.and_then(|id| positions.get(&id)) {
            if from < i {
                protected_until[from] = protected_until[from].max(i);
            }
        }
    }
    let count = ((duration + TARGET_MS / 2) / TARGET_MS).min(nodes.len() as u64);
    let mut last = start;
    let mut next = 1;
    let mut protected = 0;
    let mut starts = vec![0];
    for part in 1..count {
        let target = start + duration * part / count;
        let window_end = (target + 100_000).min(end - MIN_PART_MS);
        let mut best = None;
        while next < nodes.len() && nodes[next].start_ms <= window_end {
            let i = next;
            next += 1;
            protected = protected.max(protected_until[i - 1]);
            let time = nodes[i].start_ms;
            if i <= protected || time < last + MIN_PART_MS || time + 100_000 < target {
                continue;
            }
            let pause = original_gaps
                .get(i)
                .copied()
                .unwrap_or_else(|| time.saturating_sub(nodes[i - 1].end_ms));
            if let Some(quality) = boundary(nodes, i, pause) {
                let distance = time.abs_diff(target);
                let score = quality - (distance / 2_000) as i64;
                if best.is_none_or(|(s, _, _)| score > s) {
                    best = Some((score, i, time));
                }
            }
        }
        if let Some((_, i, time)) = best {
            starts.push(i);
            last = time;
        }
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        node.section_number = Some(starts.partition_point(|&at| at <= i) as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script() -> Vec<StoryNode> {
        (0..20)
            .map(|i| StoryNode {
                id: 79 - i * 2,
                start_ms: i as u64 * 30_000,
                end_ms: (i + 1) as u64 * 30_000,
                narration: "Chúng tôi đang chờ tín hiệu.".into(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn authored_sections_take_precedence_and_keep_preamble() {
        let mut nodes = script();
        nodes[2].section_number = Some(12);
        nodes[2].section_title = "Mở đường".into();
        nodes[2].is_section_start = true;
        nodes[7].section_number = Some(3);
        nodes[12].is_section_start = true;
        assign_chapters(&mut nodes, &[]);
        assert_eq!(nodes[1].section_number, None);
        assert_eq!(nodes[2].section_title, "Mở đường");
        assert_eq!(nodes[6].section_number, Some(12));
        assert_eq!(nodes[6].section_title, "Mở đường");
        assert_eq!(nodes[11].section_number, Some(3));
        assert!(nodes[11].section_title.is_empty());
        assert_eq!(nodes[19].section_number, Some(1));
        assert!(!nodes[3].is_section_start);
    }

    #[test]
    fn prefers_a_turn_after_an_answer_and_protects_declared_cause() {
        let mut nodes = script();
        nodes[9].narration = "Vì sao?".into();
        nodes[10].narration = "Vì trời mưa.".into();
        nodes[11].narration = "Tuy nhiên, nước đã rút.".into();
        let mut gaps = vec![0; 20];
        gaps[10] = 2000;
        let before = nodes.clone();
        assign_chapters(&mut nodes, &gaps);
        assert_eq!(nodes[10].section_number, Some(1));
        assert_eq!(nodes[11].section_number, Some(2));
        assert!(nodes
            .iter()
            .zip(&before)
            .all(|(a, b)| (a.id, a.start_ms, a.end_ms, &a.narration)
                == (b.id, b.start_ms, b.end_ms, &b.narration)
                && !a.is_section_start
                && a.lower_third_label.is_empty()));
        let mut causal = before;
        causal[12].direction.cause_beat = Some(causal[8].id);
        assign_chapters(&mut causal, &gaps);
        assert_eq!(causal[8].section_number, causal[12].section_number);
        assert_eq!(causal[19].section_number, Some(2));
    }

    #[test]
    fn short_narration_stays_untouched_and_gaps_influence_long_form() {
        let mut nodes = script();
        assign_chapters(&mut nodes[..10], &[]);
        assert!(nodes.iter().all(|n| n.section_number.is_none()));
        let mut gaps = vec![0; 20];
        gaps[9] = 1800;
        assign_chapters(&mut nodes, &gaps);
        assert_eq!(nodes[8].section_number, Some(1));
        assert_eq!(nodes[9].section_number, Some(2));
        let once = serde_json::to_value(&nodes).unwrap();
        assign_chapters(&mut nodes, &[]);
        assert_eq!(serde_json::to_value(&nodes).unwrap(), once);
    }
}

//! Opt-in timing changes preserve total narration duration and author locks.
use crate::{BeatTier, DirectorBlueprint, Energy, StoryNode, TimelineMode};
use anyhow::{ensure, Result};

fn flexible(n: &StoryNode) -> bool {
    n.tier == BeatTier::Broll
        && n.pinned_atom_id.is_none()
        && !n.is_breather
        && n.required_source_id.is_none()
        && n.required_scene_id.is_none()
        && !n.is_title_card
        && n.channel != "gfx"
        && n.gfx_html_path.is_empty()
        && n.pre_pause_ms == 0
        && n.post_pause_ms == 0
        && n.j_cut_ms == 0
}

/// Materialize declared VO gaps as picture holds with room for room tone.
/// Never accept an undeclared gap or overlap as a breather.
pub fn arrange(bp: &mut DirectorBlueprint) -> Result<()> {
    if let Some(map) = &bp.music_structure {
        map.validate()?;
    }
    let mut previous = 0;
    for b in &bp.breather_blocks {
        ensure!(
            b.start_ms >= previous && (1000..=7500).contains(&b.end_ms.saturating_sub(b.start_ms)),
            "Breathers must be sorted, disjoint and 1000..7500 ms"
        );
        previous = b.end_ms;
        if bp.timeline_mode == TimelineMode::DialogueMontage {
            ensure!(
                bp.nodes
                    .iter()
                    .any(|n| n.is_breather && n.start_ms == b.start_ms && n.end_ms == b.end_ms),
                "Unmatched montage breather"
            );
            continue;
        }
        let i = bp
            .nodes
            .windows(2)
            .position(|p| p[0].end_ms == b.start_ms && p[1].start_ms == b.end_ms)
            .ok_or_else(|| {
                anyhow::anyhow!("Breather must match a gap between adjacent VO nodes")
            })?;
        bp.nodes[i].end_ms = b.end_ms;
        bp.nodes[i].post_pause_ms += b.end_ms - b.start_ms;
    }
    let Some(map) = &bp.music_structure else {
        return Ok(());
    };
    if bp.timeline_mode == TimelineMode::DialogueMontage {
        return Ok(());
    }
    let mut next_id = bp.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    let total = bp.nodes.last().map(|n| n.end_ms).unwrap_or_default();
    let mut chapter = 1u32;
    let mut result: Vec<StoryNode> = Vec::new();
    for mut n in bp.nodes.drain(..) {
        if total >= 1_200_000
            && n.start_ms >= chapter as u64 * 360_000
            && n.section_number.is_none()
        {
            chapter += 1;
            n.is_section_start = true;
            n.section_number = Some(chapter);
            n.section_title = format!("Chapter {chapter}");
        }
        if flexible(&n) && !n.is_section_start {
            if let Some(p) = result.last_mut() {
                let same_idea =
                    p.visual_block_id.is_some() && p.visual_block_id == n.visual_block_id;
                if flexible(p)
                    && same_idea
                    && p.end_ms == n.start_ms
                    && p.media_mode == n.media_mode
                    && p.required_scope == n.required_scope
                    && p.required_phase == n.required_phase
                    && p.required_characters == n.required_characters
                    && p.search_queries.is_empty()
                    && n.search_queries.is_empty()
                    && p.visual_subtext.is_empty()
                    && n.visual_subtext.is_empty()
                    && map.at(p.start_ms).is_some_and(|phase| {
                        phase.level == Energy::Low
                            && n.end_ms <= phase.end_ms
                            && n.end_ms - p.start_ms <= phase.target_shot_ms[1]
                    })
                {
                    p.end_ms = n.end_ms;
                    p.narration.push(' ');
                    p.narration.push_str(&n.narration);
                    continue;
                }
            }
        }
        if !flexible(&n) {
            result.push(n);
            continue;
        }
        let original_end = n.end_ms;
        let mut cursor = n.start_ms;
        while cursor < original_end {
            let mut end = original_end;
            if let Some(phase) = map.at(cursor) {
                let [min, max] = phase.target_shot_ms;
                let limit = original_end.min(phase.end_ms);
                if matches!(phase.level, Energy::Climax | Energy::Rolling) && limit - cursor > max {
                    let count = (limit - cursor).div_ceil(max.max(700));
                    let target = cursor + (limit - cursor) / count;
                    end = map
                        .beats_ms
                        .iter()
                        .copied()
                        .filter(|b| {
                            *b >= cursor + min.max(700)
                                && *b <= cursor + max
                                && *b + min.max(700) <= limit
                        })
                        .min_by_key(|b| b.abs_diff(target))
                        .unwrap_or(target);
                } else {
                    end = limit;
                }
            }
            if end - cursor < 500 || original_end - end < 500 {
                end = original_end;
            }
            let mut shot = n.clone();
            shot.start_ms = cursor;
            shot.end_ms = end;
            if cursor != n.start_ms {
                next_id = next_id
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("Beat ID overflow"))?;
                shot.id = next_id;
                shot.is_section_start = false;
                shot.is_hook = false;
                shot.lower_third_label.clear();
                shot.visual_cue = n.effective_cue();
                shot.narration.clear();
            }
            result.push(shot);
            cursor = end;
        }
    }
    bp.nodes = result;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BreatherBlock, MusicStructureMap};
    #[test]
    fn explicit_silence_extends_only_picture() {
        let mut bp = DirectorBlueprint {
            nodes: vec![
                StoryNode {
                    id: 1,
                    end_ms: 2000,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    start_ms: 3500,
                    end_ms: 4800,
                    ..Default::default()
                },
            ],
            breather_blocks: vec![BreatherBlock {
                start_ms: 2000,
                end_ms: 3500,
                reason: "turn".into(),
            }],
            ..Default::default()
        };
        arrange(&mut bp).unwrap();
        assert_eq!(bp.nodes[0].post_pause_ms, 1500);
        assert_eq!(bp.nodes[0].end_ms, bp.nodes[1].start_ms);
        bp.breather_blocks[0].end_ms = 2950;
        assert!(arrange(&mut bp).is_err());
    }
    #[test]
    fn splits_climax_and_preserves_quote_and_duration() {
        let map: MusicStructureMap = serde_json::from_str(
            r#"{"duration_ms":9000,"energy_phases":[
            {"start_ms":0,"end_ms":9000,"level":"climax","target_shot_ms":[700,1400]}]}"#,
        )
        .unwrap();
        let mut bp = DirectorBlueprint {
            music_structure: Some(map),
            nodes: vec![
                StoryNode {
                    id: 1,
                    end_ms: 4200,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    tier: BeatTier::Quote,
                    start_ms: 4200,
                    end_ms: 9000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        arrange(&mut bp).unwrap();
        assert_eq!(bp.nodes.len(), 4);
        assert_eq!(bp.nodes[0].duration_ms(), 1400);
        assert_eq!(bp.nodes[3].duration_ms(), 4800);
    }
}

//! Separate author-declared dependencies from contextual suggestions.
use crate::{MediaAtom, ShotRole, StoryNode, VisualStrategy};
use serde::Serialize;

pub fn cause_index(nodes: &[&StoryNode], i: usize) -> Result<Option<usize>, String> {
    let n = nodes[i];
    if let Some(id) = n.direction.cause_beat {
        return nodes[..i]
            .iter()
            .position(|p| p.id == id)
            .map(Some)
            .ok_or_else(|| format!("beat_{}_requires_previous_beat_{id}", n.id));
    }
    if n.shot_role() != ShotRole::Reaction
        || n.visual_strategy != VisualStrategy::Literal
        || n.is_section_start
    {
        return Ok(None);
    }
    for j in (0..i).rev() {
        let p = nodes[j];
        if p.section_number != n.section_number || n.start_ms.saturating_sub(p.end_ms) > 15000 {
            break;
        }
        let same = if let Some(arc) = n.narrative_arc.as_deref().filter(|a| !a.trim().is_empty()) {
            p.narrative_arc.as_deref() == Some(arc)
        } else if let Some(block) = n
            .visual_block_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            p.visual_block_id.as_deref() == Some(block)
        } else {
            j + 1 == i && p.narrative_arc.is_none()
        };
        if same
            && p.visual_strategy == VisualStrategy::Literal
            && matches!(p.shot_role(), ShotRole::Action | ShotRole::Dialogue)
        {
            return Ok(Some(j));
        }
        if p.is_section_start {
            break;
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Continuity {
    SameEvent,
    SameSource,
    Reversed,
    OtherScene,
    Unknown,
}
pub fn continuity(a: &MediaAtom, a_end: u64, b: &MediaAtom, b_start: u64) -> Continuity {
    if a.is_photo() || b.is_photo() || !a.same_source(b) {
        return Continuity::Unknown;
    }
    if b_start < a_end {
        return Continuity::Reversed;
    }
    if !a.scene_id.is_empty() && !b.scene_id.is_empty() {
        if a.scene_id != b.scene_id {
            return Continuity::OtherScene;
        }
        return Continuity::SameEvent;
    }
    if !a.event_arc_id.is_empty() && a.event_arc_id == b.event_arc_id {
        return Continuity::SameEvent;
    }
    Continuity::SameSource
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editorial_cause_follows_arc_and_rejects_forward_links() {
        let mut a = StoryNode {
            id: 4,
            narrative_arc: Some("phone".into()),
            ..Default::default()
        };
        a.direction.role = ShotRole::Action;
        let mut b = a.clone();
        b.id = 8;
        b.narrative_arc = Some("boat".into());
        let mut r = a.clone();
        r.id = 9;
        r.direction.role = ShotRole::Reaction;
        assert_eq!(cause_index(&[&a, &b, &r], 2), Ok(Some(0)));
        r.direction.cause_beat = Some(8);
        assert_eq!(cause_index(&[&a, &b, &r], 2), Ok(Some(1)));
        r.direction.cause_beat = Some(9);
        assert!(cause_index(&[&a, &b, &r], 2).is_err());
        let atom = MediaAtom {
            scene_id: "same".into(),
            source_id: "source".into(),
            ..Default::default()
        };
        assert_eq!(continuity(&atom, 2000, &atom, 1999), Continuity::Reversed);
        assert_eq!(continuity(&atom, 2000, &atom, 2000), Continuity::SameEvent);
    }
}

//! One deterministic decision per incoming edit, based on the selected pictures.
use crate::{
    CartridgeSpec, DirectorIntent, MediaAtom, Mood, ShotRole, SolvedTimeline, StoryNode, VaultStore,
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Serialize)]
pub struct EditDecision {
    pub beat_id: usize,
    pub at_ms: u64,
    pub transition: &'static str,
    pub reason: &'static str,
    pub dissolve_ms: u64,
    pub protect_picture: bool,
    pub allow_accent: bool,
    pub music_ceiling: Option<f64>,
    pub action_ms: Option<u64>,
}

fn quiet(n: &StoryNode) -> bool {
    matches!(n.mood, Mood::Sad | Mood::Reflective | Mood::Nostalgic)
        || n.intent == DirectorIntent::EmotionalBreathe
}

fn moving(a: &MediaAtom) -> bool {
    !a.is_photo() && a.motion_energy >= 0.18
}

fn edge_room(n: &StoryNode, incoming: bool, recorded: bool) -> u64 {
    if !recorded || n.narration.trim().is_empty() {
        return n.duration_ms();
    }
    if !n.word_clock_current() {
        return 0;
    }
    if incoming {
        n.words[0].start_ms
    } else {
        n.duration_ms()
            .saturating_sub(n.words.last().unwrap().end_ms)
    }
}

pub fn edit_decisions(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    style: &CartridgeSpec,
) -> Vec<EditDecision> {
    let atoms: HashMap<_, _> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();
    let take = |i: usize| {
        tl.nodes[i]
            .chosen_atom_id
            .as_deref()
            .and_then(|id| atoms.get(id).copied())
    };
    let recorded = !tl.voice_path.trim().is_empty() || tl.premixed;
    let script_only = tl.nodes.iter().all(|sn| sn.chosen_atom_id.is_none());
    let mut last_blend: Option<u64> = None;
    let mut hold_until = 0u64;
    tl.nodes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let n = &s.node;
            let a = take(i);
            let missing = s.needs_refill || a.is_none();
            let protect = missing || n.reserves_picture() || n.shot_role() == ShotRole::Evidence;
            let mut d = EditDecision {
                beat_id: n.id,
                at_ms: n.start_ms,
                transition: if i == 0 { "open" } else { "cut" },
                reason: if i == 0 {
                    "first_picture"
                } else {
                    "continuity"
                },
                dissolve_ms: 0,
                protect_picture: protect,
                allow_accent: !tl.premixed
                    && !s.needs_refill
                    && (script_only || a.is_some())
                    && !quiet(n)
                    && (!n.important_audio()
                        || (n.intent == DirectorIntent::ComedyPunchline
                            && n.direction.role == ShotRole::Auto
                            && n.shot_role() == ShotRole::Reaction))
                    && n.direction.sync.is_none(),
                music_ceiling: if tl.premixed {
                    None
                } else if n.shot_role() == ShotRole::Dialogue {
                    Some(0.40)
                } else if n.shot_role() == ShotRole::Pause {
                    Some(0.32)
                } else if n.shot_role() == ShotRole::Reaction || quiet(n) {
                    Some(0.68)
                } else {
                    None
                },
                action_ms: n.action_ms().ok().flatten().map(|t| n.start_ms + t),
            };
            // Give a measured change in expression room to settle, even across a cut.
            if !tl.premixed && !missing {
                if n.is_section_start {
                    hold_until = 0;
                }
                if n.shot_role() == ShotRole::Reaction && quiet(n) {
                    if let Some(atom) = a {
                        if let Ok(p) = s.playback(atom, None) {
                            let start = (p.start_us / 1000).saturating_sub(atom.start_ms);
                            let r = n.read_range(
                                atom,
                                start,
                                start.saturating_add(p.duration_us.div_ceil(1000)),
                            );
                            if let Some(change) = r
                                .performance
                                .filter(|c| !c.speech_overlap && c.to != "speaking")
                            {
                                let tail = (change.tail_ms as f64 / p.speed as f64) as u64;
                                hold_until = n.end_ms.saturating_sub(tail).saturating_add(650);
                                d.music_ceiling = Some(0.45);
                                d.allow_accent = false;
                            }
                        }
                    }
                }
                if n.start_ms < hold_until {
                    d.allow_accent = false;
                }
            }
            if i == 0 {
                return d;
            }
            let p = &tl.nodes[i - 1].node;
            let (Some(a), Some(b)) = (a, take(i - 1)) else {
                d.reason = "missing_picture";
                return d;
            };
            if p.end_ms != n.start_ms || tl.nodes[i - 1].needs_refill || missing {
                d.reason = "unresolved_boundary";
            } else if n.j_cut_ms > 0 || n.important_audio() || p.important_audio() {
                d.reason = "protect_dialogue_or_pause";
            } else if protect || p.reserves_picture() || p.shot_role() == ShotRole::Evidence {
                d.reason = "protect_action_or_text";
            } else if moving(a)
                || moving(b)
                || matches!(n.mood, Mood::Action | Mood::Tense)
                || n.intent == DirectorIntent::DramaticAction
            {
                d.reason = "preserve_motion";
            } else {
                let shift = a.is_photo() != b.is_photo();
                let chapter = n.is_section_start
                    || (n.section_number.is_some() && n.section_number != p.section_number);
                let change = quiet(n) && !quiet(p) && !a.same_source(b);
                let eligible = style.dissolve_all
                    || (style.dissolve_on_section && (chapter || change))
                    || (style.dissolve_on_photo_shift && shift);
                if eligible
                    && p.duration_ms().min(n.duration_ms()) >= 1200
                    && (style.dissolve_all
                        || last_blend.is_none_or(|t| n.start_ms.saturating_sub(t) >= 6000))
                {
                    let room = edge_room(p, false, recorded).min(edge_room(n, true, recorded));
                    let length = style
                        .dissolve_ms
                        .min(600)
                        .min(p.duration_ms().min(n.duration_ms()) / 4)
                        .min(room);
                    if length >= 120 {
                        d.transition = "dissolve";
                        d.dissolve_ms = length;
                        d.reason = if chapter {
                            "chapter"
                        } else if change {
                            "reflective_shift"
                        } else if shift {
                            "photo_shift"
                        } else {
                            "style"
                        };
                        d.allow_accent = false;
                        last_blend = Some(n.start_ms);
                    } else {
                        d.reason = "insufficient_room";
                    }
                }
            }
            d
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SolvedNode, WordTiming};
    #[test]
    fn editorial_cuts_respect_motion_speech_and_locks() {
        let style: CartridgeSpec =
            serde_json::from_str(r#"{"name":"fixture","dissolve_all":true,"dissolve_ms":900}"#)
                .unwrap();
        let mut vault = VaultStore::default();
        let mut tl = SolvedTimeline {
            voice_path: "voice".into(),
            ..Default::default()
        };
        for i in 0..2 {
            let id = format!("a{i}");
            vault.atoms.push(MediaAtom {
                atom_id: id.clone(),
                kind: "video".into(),
                ..Default::default()
            });
            tl.nodes.push(SolvedNode {
                chosen_atom_id: Some(id),
                node: StoryNode {
                    id: i,
                    start_ms: i as u64 * 2000,
                    end_ms: i as u64 * 2000 + 2000,
                    narration: "Lan".into(),
                    words: vec![WordTiming {
                        word: "Lan".into(),
                        start_ms: 350,
                        end_ms: 1750,
                    }],
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        assert_eq!(edit_decisions(&tl, &vault, &style)[1].dissolve_ms, 250);
        vault.atoms[0].motion_energy = 0.5;
        assert_eq!(edit_decisions(&tl, &vault, &style)[1].transition, "cut");
        vault.atoms[0].motion_energy = 0.;
        tl.nodes[1].node.words.clear();
        assert_eq!(edit_decisions(&tl, &vault, &style)[1].dissolve_ms, 0);
        tl.nodes[1].node.j_cut_ms = 500;
        assert_eq!(
            edit_decisions(&tl, &vault, &style)[1].reason,
            "protect_dialogue_or_pause"
        );
    }
}

//! Measured emotional timing. This pass may create a small voice gap so a
//! reaction or reflective image can register. It never invents a gap from
//! character count and never moves a hard editorial lock.

use cinecore_ir::{
    BeatTier, DirectorIntent, MediaAtom, Mood, ShotRole, SolvedTimeline, StoryNode, VaultStore,
};
use serde::Serialize;

use crate::ModePolicy;

#[derive(Debug, Clone, Serialize, Default)]
pub struct TimingAdjustment {
    pub beat: usize,
    pub before_post_pause_ms: u64,
    pub after_post_pause_ms: u64,
    pub j_cut_ms: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TimingReport {
    pub adjusted_beats: Vec<TimingAdjustment>,
    pub locked_beats: Vec<usize>,
    pub hard_sync_preserved: usize,
    pub emotional_holds: usize,
    pub reaction_tails: usize,
    pub intentional_j_cuts: usize,
}

fn hard_lock(n: &StoryNode) -> bool {
    n.tier == BeatTier::Quote
        || n.direction.sync.is_some()
        || n.explicit_evidence()
        || n.pinned_atom_id.is_some()
        || n.required_source_id.is_some()
        || n.required_scope.is_some()
        || n.required_phase.is_some()
        || n.required_scene_id.is_some()
        || n.is_title_card
        || n.is_section_start
        || n.channel.eq_ignore_ascii_case("gfx")
}

fn emotional_candidate(n: &StoryNode) -> bool {
    matches!(n.shot_role(), ShotRole::Reaction | ShotRole::Pause)
        || matches!(n.mood, Mood::Sad | Mood::Reflective | Mood::Nostalgic)
        || n.intent == DirectorIntent::EmotionalBreathe
}

fn atom<'a>(tl: &SolvedTimeline, vault: &'a VaultStore, index: usize) -> Option<&'a MediaAtom> {
    let id = tl.nodes.get(index)?.chosen_atom_id.as_deref()?;
    vault.atoms.iter().find(|a| a.atom_id == id)
}

/// Apply a conservative, measured timing correction after source selection.
///
/// `post_pause_ms` is safe only when the voice clock has trailing silence. The
/// pass therefore requires a valid word clock and never truncates a word. J
/// cuts are reported but not invented here because an audio preroll needs an
/// authored source window or a verified montage contract.
pub fn apply(tl: &mut SolvedTimeline, vault: &VaultStore, policy: ModePolicy) -> TimingReport {
    let mut report = TimingReport::default();
    if tl.premixed {
        report.locked_beats = tl.nodes.iter().map(|n| n.node.id).collect();
        report.hard_sync_preserved = report.locked_beats.len();
        return report;
    }

    let max_hold = match policy.mode {
        crate::ProductionMode::Max => policy.intentional_lead_lag_ms,
        crate::ProductionMode::XHigh => policy.intentional_lead_lag_ms,
        crate::ProductionMode::High => policy.intentional_lead_lag_ms,
        crate::ProductionMode::Medium => policy.intentional_lead_lag_ms.min(900),
        crate::ProductionMode::Low => policy.intentional_lead_lag_ms.min(300),
    };

    for index in 0..tl.nodes.len() {
        let snapshot = tl.nodes[index].node.clone();
        if hard_lock(&snapshot) || !emotional_candidate(&snapshot) {
            if hard_lock(&snapshot) {
                report.locked_beats.push(snapshot.id);
                report.hard_sync_preserved += 1;
            }
            continue;
        }
        if !snapshot.word_clock_current() || max_hold == 0 {
            continue;
        }
        let trailing_slack = snapshot
            .duration_ms()
            .saturating_sub(snapshot.words.last().map_or(0, |w| w.end_ms));
        if trailing_slack == 0 {
            continue;
        }

        let Some(selected) = atom(tl, vault, index) else {
            continue;
        };
        let performance = tl.nodes[index].playback(selected, None).ok().and_then(|p| {
            let start = (p.start_us / 1000).saturating_sub(selected.start_ms);
            let end = start.saturating_add((p.duration_us / 1000).max(1));
            snapshot.read_range(selected, start, end).performance
        });

        let (reason, requested) = if let Some(perf) = performance {
            if perf.speech_overlap {
                continue;
            }
            if perf.short_hold {
                ("reaction_tail", max_hold)
            } else if matches!(snapshot.shot_role(), ShotRole::Pause)
                || matches!(
                    snapshot.mood,
                    Mood::Sad | Mood::Reflective | Mood::Nostalgic
                )
            {
                ("emotion_hold", max_hold / 2)
            } else {
                continue;
            }
        } else if matches!(snapshot.shot_role(), ShotRole::Pause)
            || matches!(
                snapshot.mood,
                Mood::Sad | Mood::Reflective | Mood::Nostalgic
            )
        {
            ("emotion_hold", max_hold / 2)
        } else {
            continue;
        };

        let before = snapshot.post_pause_ms;
        let available = trailing_slack.saturating_sub(before);
        let added = requested.min(available);
        if added == 0 {
            continue;
        }
        let node = &mut tl.nodes[index].node;
        node.post_pause_ms = before + added;
        report.adjusted_beats.push(TimingAdjustment {
            beat: snapshot.id,
            before_post_pause_ms: before,
            after_post_pause_ms: node.post_pause_ms,
            j_cut_ms: node.j_cut_ms,
            reason: reason.into(),
        });
        if reason == "reaction_tail" {
            report.reaction_tails += 1;
        } else {
            report.emotional_holds += 1;
        }
    }
    report.intentional_j_cuts = report
        .adjusted_beats
        .iter()
        .filter(|a| a.j_cut_ms > 0)
        .count();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{SolvedNode, WordTiming};

    fn policy() -> ModePolicy {
        crate::ProductionMode::Medium.policy()
    }

    #[test]
    fn adds_hold_only_from_measured_voice_slack() {
        let mut tl = SolvedTimeline {
            voice_path: "voice".into(),
            ..Default::default()
        };
        tl.nodes.push(SolvedNode {
            chosen_atom_id: Some("reaction".into()),
            node: StoryNode {
                id: 7,
                start_ms: 0,
                end_ms: 2400,
                narration: "Một".into(),
                mood: Mood::Reflective,
                words: vec![WordTiming {
                    word: "Một".into(),
                    start_ms: 200,
                    end_ms: 900,
                }],
                ..Default::default()
            },
            ..Default::default()
        });
        let mut vault = VaultStore::default();
        vault.atoms.push(MediaAtom {
            atom_id: "reaction".into(),
            kind: "video".into(),
            start_ms: 0,
            end_ms: 3000,
            ..Default::default()
        });
        let report = apply(&mut tl, &vault, policy());
        assert_eq!(report.emotional_holds, 1);
        assert!(tl.nodes[0].node.post_pause_ms > 0);
    }

    #[test]
    fn action_lock_never_moves() {
        let mut tl = SolvedTimeline {
            voice_path: "voice".into(),
            ..Default::default()
        };
        tl.nodes.push(SolvedNode {
            chosen_atom_id: Some("action".into()),
            node: StoryNode {
                id: 8,
                end_ms: 2400,
                narration: "Một hành động".into(),
                mood: Mood::Tense,
                direction: cinecore_ir::ShotDirection {
                    sync: Some(cinecore_ir::ActionSync {
                        phrase: "hành động".into(),
                        event: "rơi".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                words: vec![WordTiming {
                    word: "Một".into(),
                    start_ms: 200,
                    end_ms: 900,
                }],
                ..Default::default()
            },
            ..Default::default()
        });
        let mut vault = VaultStore::default();
        vault.atoms.push(MediaAtom {
            atom_id: "action".into(),
            kind: "video".into(),
            start_ms: 0,
            end_ms: 3000,
            ..Default::default()
        });
        let report = apply(&mut tl, &vault, policy());
        assert_eq!(report.adjusted_beats.len(), 0);
        assert_eq!(report.hard_sync_preserved, 1);
        assert_eq!(tl.nodes[0].node.post_pause_ms, 0);
    }
}

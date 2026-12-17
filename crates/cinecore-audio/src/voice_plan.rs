//! Resolve the one recording clock used by every exporter.
use crate::prosody::VoiceSlice;
use anyhow::{ensure, Result};
use cinecore_ir::{BeatTier, SolvedTimeline};
use serde::Serialize;

// AAC padding, WAV rounding and a single editor frame are not a creative pause.
const TOLERANCE_MS: u64 = 50;

#[derive(Debug, Clone, Serialize)]
pub struct VoicePlan {
    pub source_ms: u64,
    pub timeline_ms: u64,
    pub speech_budget_ms: u64,
    pub inserted_gaps: bool,
    pub slices: Vec<VoiceSlice>,
}

impl VoicePlan {
    /// A full-length mix already contains its pauses. A compact narration can
    /// only be split if its measured duration accounts for the declared gaps.
    /// Never shorten a recording by the sum of unmaterialized pause hints.
    pub fn resolve(tl: &SolvedTimeline, source_ms: u64) -> Result<Self> {
        let mut timeline_ms = 0;
        let mut budget = 0u64;
        for sn in &tl.nodes {
            let n = &sn.node;
            ensure!(n.start_ms == timeline_ms && n.end_ms > n.start_ms,
                "Non-contiguous picture at beat {} (expected {}ms, got {}..{})",
                n.id, timeline_ms, n.start_ms, n.end_ms);
            timeline_ms = n.end_ms;
            if !n.is_breather && n.tier != BeatTier::Quote {
                let pause = n.pre_pause_ms.saturating_add(n.post_pause_ms);
                ensure!(pause <= n.duration_ms(), "Pauses exceed duration of beat {}", n.id);
                budget += n.duration_ms() - pause;
            }
        }
        ensure!(source_ms > 0 && timeline_ms > 0, "Empty recording or timeline");
        let compact_delta = source_ms.abs_diff(budget);
        let full_delta = source_ms.abs_diff(timeline_ms);
        let inserted_gaps = budget != timeline_ms && compact_delta < full_delta
            && compact_delta <= TOLERANCE_MS;
        ensure!(source_ms <= timeline_ms.saturating_add(TOLERANCE_MS)
            && (budget == timeline_ms || inserted_gaps || full_delta <= TOLERANCE_MS),
            "Ambiguous VO clock: recording {}ms, timeline {}ms, narration slots {}ms. Align the recording or correct the declared gaps before export.",
            source_ms, timeline_ms, budget);
        ensure!(!tl.premixed || (!inserted_gaps && full_delta<=TOLERANCE_MS),
            "A premixed recording must cover the complete edit ({}ms audio, {}ms picture)",source_ms,timeline_ms);
        let mut slices: Vec<VoiceSlice> = Vec::new();
        let mut cursor = 0;
        for sn in &tl.nodes {
            let n = &sn.node;
            // One speaker at a time. In a continuous mix the source clock
            // advances across quotes. In a compact VO the next word waits.
            if n.tier == BeatTier::Quote || (inserted_gaps && n.is_breather) {
                continue;
            }
            let (start, end) = if inserted_gaps {
                (n.start_ms + n.pre_pause_ms, n.end_ms - n.post_pause_ms)
            } else {
                (n.start_ms, n.end_ms)
            };
            let source = if inserted_gaps { cursor } else { start };
            let len = (end - start).min(source_ms.saturating_sub(source));
            if len == 0 { continue; }
            cursor = source + len;
            if let Some(prev) = slices.last_mut() {
                if prev.timeline_start_ms + prev.duration_ms == start
                    && prev.source_start_ms + prev.duration_ms == source {
                    prev.duration_ms += len;
                    continue;
                }
            }
            slices.push(VoiceSlice {
                timeline_start_ms: start,
                source_start_ms: source,
                duration_ms: len,
            });
        }
        Ok(Self { source_ms, timeline_ms, speech_budget_ms: budget, inserted_gaps, slices })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{SolvedNode, StoryNode};

    fn two_beats() -> SolvedTimeline {
        SolvedTimeline { nodes: vec![
            SolvedNode { node: StoryNode { id: 1, end_ms: 4920, post_pause_ms: 800,
                ..Default::default() }, ..Default::default() },
            SolvedNode { node: StoryNode { id: 2, start_ms: 4920, end_ms: 62939,
                ..Default::default() }, ..Default::default() },
        ], ..Default::default() }
    }

    #[test]
    fn full_recording_keeps_final_word_even_with_old_hook_metadata() {
        let v = VoicePlan::resolve(&two_beats(), 62939).unwrap();
        assert!(!v.inserted_gaps);
        assert_eq!(v.slices, vec![VoiceSlice {
            timeline_start_ms: 0, source_start_ms: 0, duration_ms: 62939,
        }]);
        assert!(VoicePlan::resolve(&two_beats(), 62500).is_err());
    }

    #[test]
    fn explicit_pause_only_splices_a_compact_recording() {
        let v = VoicePlan::resolve(&two_beats(), 62139).unwrap();
        assert!(v.inserted_gaps);
        assert_eq!(v.slices[1], VoiceSlice {
            timeline_start_ms: 4920, source_start_ms: 4120, duration_ms: 58019,
        });
    }

    #[test]
    fn compact_and_full_dialogue_have_different_source_clocks() {
        let mut tl = two_beats();
        tl.nodes[0].node.tier = BeatTier::Quote;
        let compact = VoicePlan::resolve(&tl, 58019).unwrap();
        let full = VoicePlan::resolve(&tl, 62939).unwrap();
        assert_eq!(compact.slices[0].source_start_ms, 0);
        assert_eq!(full.slices[0].source_start_ms, 4920);
        assert_eq!(compact.slices[0].timeline_start_ms, 4920);
        assert_eq!(full.slices[0].timeline_start_ms, 4920);
        tl.nodes[0].node.is_breather = true;
        tl.nodes[0].node.tier = BeatTier::Broll;
        assert_eq!(VoicePlan::resolve(&tl, 58019).unwrap().slices, compact.slices);
    }
}

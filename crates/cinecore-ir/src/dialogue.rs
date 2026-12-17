//! Dialogue stays at normal speed. A face or a transcript somewhere in a
//! source cannot locate a particular sentence in the chosen interval.
use crate::{BeatTier, MediaAtom, ShotRole, StoryNode};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogueSpan {
    pub text: String,
    /// Relative to the beginning of the atom. The end is exclusive.
    pub start_ms: u64,
    pub end_ms: u64,
    /// The original subtitle extends outside this atom. It can warn about
    /// speech, but cannot establish that the whole line fits in the shot.
    #[serde(default)]
    pub partial: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogueEvidence {
    TimedLine,
    AuthoredSource,
    WholeTake,
    Unverified,
}

fn excerpt(text: &str) -> Option<&str> {
    for (open, close) in [
        ('"', '"'),
        ('“', '”'),
        ('«', '»'),
        ('「', '」'),
        ('『', '』'),
    ] {
        if let Some((_, rest)) = text.split_once(open) {
            if let Some((line, _)) = rest.split_once(close) {
                if !line.trim().is_empty() {
                    return Some(line.trim());
                }
            }
        }
    }
    None
}

impl StoryNode {
    pub fn has_requested_dialogue(&self) -> bool {
        self.tier == BeatTier::Quote
            && (self.requested_line().is_some() || self.quote_source_ms.is_some())
    }
    pub fn requested_line(&self) -> Option<&str> {
        if self.tier != BeatTier::Quote {
            return None;
        }
        let text = self.narration.trim();
        excerpt(text).or_else(|| {
            (self.direction.role == ShotRole::Dialogue && !text.is_empty()).then_some(text)
        })
    }

    pub fn dialogue_window(
        &self,
        a: &MediaAtom,
        preferred: u64,
    ) -> Result<(u64, DialogueEvidence)> {
        let id = self.id;
        let length = self.duration_ms();
        ensure!(
            self.tier == BeatTier::Quote
                && !a.is_photo()
                && length > 0
                && a.duration_ms() >= length,
            "Dialogue beat {id} needs a moving picture and enough time at 1x"
        );
        let last = a.duration_ms() - length;
        if let Some(start) = self.quote_source_ms {
            ensure!(
                self.pinned_atom_id.as_deref() == Some(&a.atom_id),
                "Beat {id}: quote_source_ms requires its source lock"
            );
            let offset = start
                .saturating_add(self.j_cut_ms)
                .checked_sub(a.start_ms)
                .with_context(|| {
                    format!("Beat {id}: dialogue starts before the selected source")
                })?;
            ensure!(
                offset <= last
                    && self
                        .quote_duration_ms
                        .is_none_or(|t| t > 0 && t <= length.saturating_add(self.j_cut_ms)),
                "Beat {id}: authored dialogue does not fit the selected range"
            );
            return Ok((offset, DialogueEvidence::AuthoredSource));
        }
        let Some(line) = self.requested_line() else {
            ensure!(
                preferred <= last,
                "Beat {id}: quote starts outside the source"
            );
            return Ok((preferred, DialogueEvidence::Unverified));
        };
        if a.dialogue_spans.is_empty() {
            ensure!(
                last == 0 && crate::same_label(line, &a.transcript),
                "Beat {id}: provide a timed transcript for the requested dialogue"
            );
            return Ok((0, DialogueEvidence::WholeTake));
        }
        let spans = &a.dialogue_spans;
        ensure!(
            spans
                .iter()
                .all(|s| s.start_ms < s.end_ms && s.end_ms <= a.duration_ms())
                && spans.windows(2).all(|w| w[0].end_ms <= w[1].start_ms),
            "Beat {id}: invalid or overlapping dialogue timestamps"
        );
        let mut choices = Vec::new();
        for (i, first) in spans.iter().enumerate() {
            let mut text = String::new();
            for (j, span) in spans.iter().enumerate().skip(i) {
                if span.partial || span.end_ms - first.start_ms > length {
                    break;
                }
                text.push(' ');
                text.push_str(&span.text);
                if !crate::same_label(line, &text) {
                    continue;
                }
                // No other line may bleed into this range on either side.
                let before = if i > 0 { spans[i - 1].end_ms } else { 0 };
                let after = spans.get(j + 1).map_or(a.duration_ms(), |s| s.start_ms);
                let lo = before.max(span.end_ms.saturating_sub(length));
                let Some(hi) = after.checked_sub(length).map(|x| x.min(first.start_ms)) else {
                    continue;
                };
                if lo <= hi {
                    choices.push(first.start_ms.saturating_sub(100).clamp(lo, hi));
                }
            }
        }
        ensure!(
            choices.len() == 1,
            "Beat {id}: requested dialogue is absent, repeated or clipped by another line"
        );
        Ok((choices[0], DialogueEvidence::TimedLine))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SolvedNode;

    #[test]
    fn editorial_dialogue_uses_whole_line_and_never_drops_negation() {
        let line = |s: &str, start_ms, end_ms| DialogueSpan {
            text: s.into(),
            start_ms,
            end_ms,
            partial: false,
        };
        let mut a = MediaAtom {
            start_ms: 4100,
            end_ms: 11100,
            clean: true,
            dialogue_spans: vec![
                line("Tôi đồng ý.", 20, 1200),
                line("Tôi không", 3000, 3570),
                line("đồng ý.", 3610, 4760),
                line("Về thôi", 5200, 6100),
            ],
            ..Default::default()
        };
        let s = SolvedNode {
            node: StoryNode {
                tier: BeatTier::Quote,
                narration: "Anh nói “Tôi không đồng ý.”".into(),
                end_ms: 2000,
                ..Default::default()
            },
            ..Default::default()
        };
        let p = s.playback(&a, None).unwrap();
        assert_eq!((p.start_us, p.duration_us), (7000000, 2000000));
        a.dialogue_spans[2].partial = true;
        assert!(s.playback(&a, None).is_err());
        a.dialogue_spans.clear();
        a.transcript = "Tôi đồng ý.".into();
        assert!(s.playback(&a, None).is_err());
    }
}

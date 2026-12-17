//! Local visual hypotheses. Never used to satisfy a required observation.
use crate::{MediaAtom, Mood, ShotRole, StoryNode, VisualStrategy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StorySample {
    pub at_ms: u64,
    pub tone: String,
    #[serde(default)]
    pub expression: String,
    pub margin: f32,
    pub similarity: f32,
    pub composition: String,
}
/// A change in visual labels, not proof of identity, intent or emotion.
#[derive(Debug, Serialize)]
pub struct Performance {
    pub from: String,
    pub to: String,
    pub change_at_ms: u64, // atom-local, first observed new label
    pub tail_ms: u64,
    pub short_hold: bool,
    pub speech_overlap: bool,
}

impl StoryNode {
    pub fn performance_windows<'a>(
        &self,
        a: &'a MediaAtom,
    ) -> impl Iterator<Item = &'a [StorySample]> {
        let eligible = self.shot_role() == ShotRole::Reaction
            && !a.is_photo()
            && a.characters.len() <= 1
            && self.required_characters.len() <= 1
            && self.required_characters.iter().all(|name| {
                a.characters.iter().any(|x| crate::same_label(x, name))
                    || a.observed_throughout(name)
            });
        a.story_samples.windows(4).filter(move |w| {
            eligible
                && w.iter().all(|s| {
                    matches!(
                        s.expression.as_str(),
                        "still" | "smile" | "downcast" | "brow" | "speaking"
                    ) && matches!(s.composition.as_str(), "portrait_closeup" | "medium_shot")
                        && s.composition == w[0].composition
                })
                && w.windows(2)
                    .all(|p| (50..=1250).contains(&p[1].at_ms.saturating_sub(p[0].at_ms)))
                && w[0].expression == w[1].expression
                && w[2].expression == w[3].expression
                && w[1].expression != w[2].expression
        })
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Reading {
    pub performance: Option<Performance>,
    pub tone: Option<String>,
    pub composition: Option<String>,
    pub support: usize,
    pub tone_conflict: bool,
    pub role_fit: bool,
    pub speech_ms: u64,
    pub measured_audio_ms: u64,
    pub loud_under_pause: bool,
    pub adjustment: f64,
}

impl StoryNode {
    pub fn read_range(&self, a: &MediaAtom, start: u64, end: u64) -> Reading {
        let mut r = Reading::default();
        let end = end.min(a.duration_ms());
        if start >= end {
            return r;
        }
        let audio = a.sound_window(start, end);
        r.speech_ms = audio.speech_ms;
        r.measured_audio_ms = audio.measured_ms;
        r.loud_under_pause = self.shot_role() == ShotRole::Pause
            && audio.measured_ms >= (end - start) / 2
            && audio
                .tags
                .iter()
                .any(|t| matches!(*t, "high_energy_sfx" | "impact_hit" | "music_swell"));
        if let Some(w) = self
            .performance_windows(a)
            .find(|w| w[0].at_ms >= start && w[3].at_ms < end)
        {
            let tail = end - w[2].at_ms;
            let minimum = if matches!(self.mood, Mood::Sad | Mood::Reflective | Mood::Nostalgic) {
                550
            } else {
                300
            };
            let short_hold = tail < minimum || end - w[3].at_ms < 100;
            let speech_overlap = w[2].expression == "speaking"
                && a.sound_window(w[2].at_ms, w[3].at_ms).speech_ms > 0;
            if self.visual_strategy == VisualStrategy::Literal
                && self.tier != crate::BeatTier::Quote
            {
                r.adjustment = if short_hold {
                    -0.45
                } else if speech_overlap {
                    -0.35
                } else if w[2].expression == "speaking" {
                    0.
                } else {
                    0.55
                };
            }
            r.performance = Some(Performance {
                from: w[1].expression.clone(),
                to: w[2].expression.clone(),
                change_at_ms: w[2].at_ms,
                tail_ms: tail,
                short_hold,
                speech_overlap,
            });
        }
        let mut previous: Option<&StorySample> = None;
        let mut total = 0;
        let mut votes = std::collections::BTreeMap::new();
        for s in &a.story_samples {
            if s.at_ms < start || s.at_ms >= end {
                continue;
            }
            total += 1;
            if s.margin < 0.012
                || s.similarity < 0.085
                || !s.margin.is_finite()
                || !s.similarity.is_finite()
            {
                previous = None;
                continue;
            }
            let v = votes
                .entry(s.tone.as_str())
                .or_insert((0usize, false, None));
            v.0 += 1;
            if let Some(p) = previous {
                if p.at_ms < s.at_ms && s.at_ms - p.at_ms <= 2500 && p.tone == s.tone {
                    v.1 = true;
                    if p.composition == s.composition {
                        v.2 = Some(s.composition.as_str());
                    }
                }
            }
            previous = Some(s);
        }
        let Some((tone, (count, _, composition))) =
            votes.into_iter().find(|(_, v)| v.1 && v.0 * 2 > total)
        else {
            r.composition = None;
            return r;
        };
        r.composition = composition.map(str::to_owned);
        r.tone = Some(tone.into());
        r.support = count;
        let mood = self.visual_mood.unwrap_or(self.mood);
        let (fits, conflict) = match tone {
            "joyful_warm" | "funny_absurd" => (
                matches!(mood, Mood::Warm | Mood::Funny | Mood::Upbeat),
                matches!(mood, Mood::Sad | Mood::Tense),
            ),
            "sad_melancholic" => (
                matches!(mood, Mood::Sad | Mood::Reflective | Mood::Nostalgic),
                matches!(mood, Mood::Funny | Mood::Upbeat),
            ),
            "tense_suspense" | "shock_horror" | "epic_dramatic" => (
                matches!(mood, Mood::Action | Mood::Tense),
                matches!(mood, Mood::Warm | Mood::Funny),
            ),
            "calm_reflective" => (
                matches!(mood, Mood::Reflective | Mood::Nostalgic | Mood::Warm),
                false,
            ),
            "curious_mysterious" => (mood == Mood::Curious, false),
            _ => (false, false),
        };
        r.role_fit = matches!(
            (self.shot_role(), r.composition.as_deref()),
            (ShotRole::Reaction, Some("portrait_closeup"))
                | (
                    ShotRole::Establishing,
                    Some("wide_establishing" | "aerial_drone")
                )
                | (
                    ShotRole::Dialogue,
                    Some("over_the_shoulder" | "medium_shot" | "portrait_closeup")
                )
        );
        r.tone_conflict = conflict && self.visual_strategy == VisualStrategy::Literal;
        r.adjustment += if r.tone_conflict {
            -1.3
        } else {
            (if fits { 0.65 } else { 0. }) + if r.role_fit { 0.45 } else { 0. }
        };
        r
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editorial_performance_needs_two_stable_sides_and_time_to_settle() {
        let mut n = StoryNode {
            mood: Mood::Reflective,
            ..Default::default()
        };
        n.direction.role = ShotRole::Reaction;
        let mut a = MediaAtom {
            end_ms: 2000,
            ..Default::default()
        };
        for (i, label) in ["still", "still", "downcast", "downcast"]
            .into_iter()
            .enumerate()
        {
            a.story_samples.push(StorySample {
                at_ms: 100 + 200 * i as u64,
                expression: label.into(),
                tone: String::new(),
                margin: 0.,
                similarity: 0.,
                composition: "portrait_closeup".into(),
            });
        }
        let r = n.read_range(&a, 0, 1200);
        assert!(r.adjustment > 0. && r.tone.is_none());
        assert_eq!(r.performance.unwrap().change_at_ms, 500);
        assert!(n.read_range(&a, 0, 750).adjustment < 0.);
        assert!(n.read_range(&a, 0, 700).performance.is_none());
        a.story_samples[3].expression = "still".into();
        assert!(n.read_range(&a, 0, 1200).performance.is_none());
        for s in &mut a.story_samples[2..] {
            s.expression = "speaking".into();
        }
        assert_eq!(n.read_range(&a, 0, 1200).adjustment, 0.);
        a.dialogue_spans.push(crate::DialogueSpan {
            start_ms: 500,
            end_ms: 800,
            text: "hello".into(),
            partial: false,
        });
        assert!(
            n.read_range(&a, 0, 1200)
                .performance
                .unwrap()
                .speech_overlap
        );
        a.characters = vec!["A".into(), "B".into()];
        assert!(n.read_range(&a, 0, 1200).performance.is_none());
    }
    #[test]
    fn editorial_tone_is_local_and_respects_intentional_contrast() {
        let mut n = StoryNode {
            mood: Mood::Sad,
            ..Default::default()
        };
        let mut a = MediaAtom {
            end_ms: 5000,
            ..Default::default()
        };
        for i in 0..4 {
            a.story_samples.push(StorySample {
                at_ms: 500 + i * 1000,
                expression: String::new(),
                tone: if i < 2 {
                    "joyful_warm"
                } else {
                    "sad_melancholic"
                }
                .into(),
                margin: 0.03,
                similarity: 0.18,
                composition: "medium_shot".into(),
            });
        }
        assert!(n.read_range(&a, 0, 2000).tone_conflict);
        assert!(n.read_range(&a, 2000, 4000).adjustment > 0.);
        assert!(n.read_range(&a, 0, 4000).tone.is_none());
        n.visual_strategy = VisualStrategy::IronicContrast;
        assert!(!n.read_range(&a, 0, 2000).tone_conflict);
    }
}

//! All intervals are half-open and relative to the current take, including partial downloads.
use crate::MediaAtom;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSpan {
    pub start_ms: u64,
    pub end_ms: u64,
    pub tags: Vec<String>,
    pub rms_db: f32,
    pub clipped_fraction: f32,
}

#[derive(Debug, Default, Serialize)]
pub struct SoundWindow<'a> {
    pub measured_ms: u64,
    pub quiet_ms: u64,
    pub clipped_ms: u64,
    pub speech_ms: u64,
    pub transcript: String,
    pub tags: Vec<&'a str>,
}

impl MediaAtom {
    // An audible lead-in must not conceal an entirely silent subtitle.
    pub fn silent_line(&self, start: u64, end: u64) -> bool {
        self.dialogue_spans
            .iter()
            .filter(|s| {
                !s.partial
                    && s.start_ms >= start
                    && s.end_ms <= end
                    && s.end_ms.saturating_sub(s.start_ms) >= 300
                    && !s.text.trim().is_empty()
            })
            .any(|s| {
                let w = self.sound_window(s.start_ms, s.end_ms);
                w.quiet_ms == s.end_ms - s.start_ms
            })
    }

    pub fn sound_window(&self, start: u64, end: u64) -> SoundWindow<'_> {
        let mut w = SoundWindow::default();
        let end = end.min(self.duration_ms());
        if start >= end {
            return w;
        }
        let mut prev = 0;
        for s in &self.audio_spans {
            if s.start_ms < prev
                || s.end_ms <= s.start_ms
                || s.end_ms > self.duration_ms()
                || !s.rms_db.is_finite()
                || !(0.0..=1.).contains(&s.clipped_fraction)
            {
                w = SoundWindow::default();
                break;
            }
            prev = s.end_ms;
            let ms = end.min(s.end_ms).saturating_sub(start.max(s.start_ms));
            if ms == 0 {
                continue;
            }
            w.measured_ms += ms;
            if s.rms_db < -55.0 {
                w.quiet_ms += ms;
            }
            if s.clipped_fraction > 0.01 {
                w.clipped_ms += ms;
            }
            if ms * 2 >= s.end_ms - s.start_ms {
                for tag in &s.tags {
                    if !w.tags.contains(&tag.as_str()) {
                        w.tags.push(tag);
                    }
                }
            }
        }
        let mut covered = start;
        for s in &self.dialogue_spans {
            if s.end_ms <= s.start_ms || s.end_ms > self.duration_ms() {
                continue;
            }
            let overlap = end.min(s.end_ms).saturating_sub(covered.max(s.start_ms));
            if overlap == 0 {
                continue;
            }
            w.speech_ms += overlap;
            covered = s.end_ms;
            if !s.partial && s.start_ms >= start && s.end_ms <= end {
                if !w.transcript.is_empty() {
                    w.transcript.push(' ');
                }
                w.transcript.push_str(s.text.trim());
            }
        }
        if start == 0 && end == self.duration_ms() {
            if self.dialogue_spans.is_empty() {
                w.transcript = self.transcript.clone();
            }
            if self.audio_spans.is_empty() {
                w.tags = self.audio_tags.iter().map(String::as_str).collect();
            }
        }
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editorial_noise_before_dialogue_cannot_mask_silent_line() {
        let mut a = MediaAtom {
            end_ms: 2000,
            ..Default::default()
        };
        a.dialogue_spans.push(crate::DialogueSpan {
            text: "Hello".into(),
            start_ms: 1000,
            end_ms: 2000,
            partial: false,
        });
        for i in 0..2 {
            a.audio_spans.push(AudioSpan {
                start_ms: i * 1000,
                end_ms: i * 1000 + 1000,
                tags: vec![],
                rms_db: if i == 0 { -12. } else { -70. },
                clipped_fraction: 0.,
            });
        }
        assert!(a.silent_line(0, 2000));
        a.audio_spans.pop();
        assert!(!a.silent_line(0, 2000));
    }

    #[test]
    fn editorial_sound_is_local_and_partial_speech_is_not_a_match() {
        let mut a = MediaAtom {
            end_ms: 4000,
            transcript: "unrelated".into(),
            audio_tags: vec!["impact_hit".into()],
            ..Default::default()
        };
        a.dialogue_spans =
            serde_json::from_str(r#"[{"start_ms":500,"end_ms":1300,"text":"door closes"}]"#)
                .unwrap();
        a.audio_spans = vec![AudioSpan {
            start_ms: 2000,
            end_ms: 2500,
            tags: vec![],
            rms_db: -70.,
            clipped_fraction: 0.,
        }];
        let w = a.sound_window(1000, 2000);
        assert_eq!((w.speech_ms, w.measured_ms, w.quiet_ms), (300, 0, 0));
        assert!(w.tags.is_empty() && w.transcript.is_empty());
        assert_eq!(a.sound_window(0, 1500).transcript, "door closes");
        assert_eq!(a.sound_window(2100, 2500).quiet_ms, 400);
    }
}

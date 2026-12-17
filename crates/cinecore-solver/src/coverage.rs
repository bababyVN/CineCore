//! Choose a source range on its own visual evidence before applying style.
//! These samples are sparse. They can rank footage, never certify an action.
use crate::{cosine_sim, subshot_trim::compute_sliding_in_offset_ms};
use cinecore_ir::{BeatTier, MatchWindow, MediaAtom, StoryNode};

#[derive(Default)]
pub(super) struct Evidence {
    pub similarity: Option<f64>,
    pub window: Option<MatchWindow>,
}

pub(super) fn measure(n: &StoryNode, query: Option<&[f32]>, a: &MediaAtom) -> Evidence {
    let Some(q) = query.filter(|q| !q.is_empty() && q.len() == a.embedding.len()) else {
        return Evidence::default();
    };
    let pooled = cosine_sim(q, &a.embedding) as f64;
    let fallback = Evidence {
        similarity: pooled.is_finite().then_some(pooled),
        window: None,
    };
    let span = a.duration_ms();
    if a.is_photo()
        || n.channel.eq_ignore_ascii_case("gfx")
        || a.visual_samples.len() < 3
        || span == 0
        || n.duration_ms() == 0
    {
        return fallback;
    }
    let mut samples: Vec<(u64, f64)> = Vec::with_capacity(a.visual_samples.len());
    for s in &a.visual_samples {
        if s.vector.len() != q.len()
            || s.at_ms >= span
            || samples.last().is_some_and(|(t, _)| *t >= s.at_ms)
        {
            return fallback;
        }
        let mut dot = 0.0f32;
        let mut norm = 0.0f32;
        for (&x, &v) in q.iter().zip(&s.vector) {
            dot += x * v as f32;
            norm += (v as f32) * (v as f32);
        }
        if norm <= 0.0 || !dot.is_finite() {
            return fallback;
        }
        samples.push((s.at_ms, (dot / norm.sqrt()) as f64));
    }
    let rate = if n.speed > 0.05 {
        (n.speed as f64).clamp(0.25, 4.0)
    } else {
        1.0
    };
    let locked = n.tier == BeatTier::Quote || n.direction.needs_observations();
    let fixed = if locked {
        match crate::placement::Placement::for_take(n, a, None) {
            Ok(p) => Some(p.offset_ms),
            Err(_) => return fallback,
        }
    } else {
        None
    };
    let rate = if n.tier == BeatTier::Quote { 1. } else { rate };
    let length = ((n.duration_ms() as f64 * rate).round() as u64).clamp(1, span);
    let preferred = compute_sliding_in_offset_ms(a, length, n.tier);
    let last = span - length;
    // Enough headroom to keep a measured observation away from a cut.
    let margin = 50.min(length / 4);
    let mut starts = vec![preferred.min(last), 0, last];
    for &(t, _) in &samples {
        for shift in [margin, length / 2, length.saturating_sub(margin).max(1) - 1] {
            starts.push(t.saturating_sub(shift).min(last));
        }
    }
    if let Some(offset) = fixed {
        starts = vec![offset.min(last)];
    } else {
        for w in n.performance_windows(a) {
            starts.push(w[0].at_ms.saturating_sub(margin).min(last));
            for hold in [300, 550] {
                let out = w[2]
                    .at_ms
                    .saturating_add(hold)
                    .max(w[3].at_ms.saturating_add(100));
                starts.push(out.saturating_sub(length).min(last));
            }
        }
        for s in &a.dialogue_spans {
            starts.push(s.end_ms.min(last));
            starts.push(s.start_ms.saturating_sub(length).min(last));
        }
    }
    starts.sort_unstable();
    starts.dedup();
    let mut best = None;
    let mut best_value = f64::NEG_INFINITY;
    let min_score = n.similarity_floor();
    let mut paired = false;
    for start in starts {
        let end = start + length;
        let mut count = 0;
        let mut weight = 0.0;
        let mut run = 0;
        let mut longest = 0;
        let mut peak_pair = f64::NEG_INFINITY;
        let mut previous = None;
        let mut peak = f64::NEG_INFINITY;
        for (i, &(t, score)) in samples.iter().enumerate() {
            // Weight the nearest measured sample by time. A flash cannot
            // dominate a long selection solely because it is the best frame.
            let lo = if i == 0 {
                0
            } else {
                samples[i - 1].0 + (t - samples[i - 1].0) / 2
            };
            let hi = samples.get(i + 1).map_or(span, |(u, _)| t + (u - t) / 2);
            let overlap = hi.min(end).saturating_sub(lo.max(start));
            weight += score * (overlap as f64 / length as f64);
            if t < start
                || t >= end
                || (start > 0 && t - start < margin)
                || (end < span && end - t < margin)
            {
                continue;
            }
            count += 1;
            peak = peak.max(score);
            if let Some((prev, value)) = previous {
                if t - prev <= span.saturating_mul(35) / 100 {
                    peak_pair = peak_pair.max(score.min(value));
                } else {
                    run = 0;
                }
            }
            if score >= min_score {
                run += 1;
            } else {
                run = 0;
            }
            longest = longest.max(run);
            previous = Some((t, score));
        }
        if count == 0 {
            continue;
        }
        let pair = peak_pair.is_finite();
        // Prefer two observations when there is space for them. Do not
        // improve a match by moving an inconvenient frame just off screen.
        if paired && !pair {
            continue;
        }
        let score = if pair {
            let robust = 0.6 * peak_pair + 0.4 * weight;
            if longest < 2 {
                robust.min(min_score - 0.0001)
            } else {
                robust
            }
        } else {
            (0.5 * peak + 0.5 * weight).min(pooled)
        };
        // Sound can break a close visual tie but cannot raise visual confidence.
        let sound = a.sound_window(start, end);
        let speech = sound.speech_ms as f64 / length as f64;
        let audio_fit = if n.tier == BeatTier::Quote {
            0.0
        } else if n.shot_role() == cinecore_ir::ShotRole::Pause {
            0.009 * sound.quiet_ms as f64 / length as f64 - 0.012 * speech
        } else if n.tier == BeatTier::Broll || n.shot_role() == cinecore_ir::ShotRole::Reaction {
            -0.009 * speech
        } else {
            0.
        };
        let clear = longest >= 2 && score >= min_score;
        let previous_clear = best.as_ref().is_some_and(|e: &Evidence| {
            e.similarity.is_some_and(|v| v >= min_score)
                && e.window
                    .as_ref()
                    .is_some_and(|w| w.consecutive_matches >= 2)
        });
        if previous_clear && !clear {
            continue;
        }
        // Emotional fit breaks near ties only after sustained visual evidence.
        let tone_fit = if clear && !a.story_samples.is_empty() {
            0.004 * n.read_range(a, start, end).adjustment
        } else {
            0.
        };
        let value =
            score + audio_fit + tone_fit - 0.004 * (start.abs_diff(preferred) as f64 / span as f64);
        if (clear && !previous_clear) || (pair && !paired) || value > best_value {
            best_value = value;
            paired = pair;
            best = Some(Evidence {
                similarity: Some(score),
                window: Some(MatchWindow {
                    offset_ms: start,
                    source_length_ms: length,
                    samples: count,
                    consecutive_matches: longest,
                }),
            });
        }
    }
    best.unwrap_or(fallback)
}

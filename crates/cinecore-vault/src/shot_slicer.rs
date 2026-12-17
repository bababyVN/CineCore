use cinecore_ir::SrtCue;

/// Preserve natural `scdet` camera shots up to 16s without artificial 4.5s chopping.
/// Ultra-long uncut takes (>16s) are divided cleanly into 12s windows (covering start to tail).
pub fn build_natural_shot_windows(cuts_ms: &[u64], cap: usize) -> Vec<(u64, u64)> {
    const MIN_SHOT_MS: u64 = 700;
    const NATURAL_KEEP_MAX_MS: u64 = 16_000;
    const LONG_CHUNK_MS: u64 = 12_000;

    let mut all_windows: Vec<(u64, u64)> = Vec::new();
    for w in cuts_ms.windows(2) {
        let s = w[0];
        let e = w[1];
        let span = e.saturating_sub(s);
        if span < MIN_SHOT_MS {
            continue;
        }
        if span <= NATURAL_KEEP_MAX_MS {
            all_windows.push((s, e));
        } else {
            let mut cur = s;
            while cur < e {
                let rem = e.saturating_sub(cur);
                if rem <= NATURAL_KEEP_MAX_MS {
                    all_windows.push((cur, e));
                    break;
                }
                let end = (cur + LONG_CHUNK_MS).min(e);
                if e.saturating_sub(end) < MIN_SHOT_MS {
                    all_windows.push((cur, e));
                    break;
                }
                all_windows.push((cur, end));
                cur = end;
            }
        }
    }

    if cap == 0 || all_windows.len() <= cap {
        return all_windows;
    }
    if cap == 1 {
        return vec![all_windows[0]];
    }
    let total = all_windows.len();
    let mut sampled = Vec::with_capacity(cap);
    for i in 0..cap {
        let idx = i * (total - 1) / (cap - 1);
        sampled.push(all_windows[idx]);
    }
    sampled
}

/// Safe head/tail margins preserving natural clip beginnings/endings while skipping edge flash frames.
pub fn safe_clip_bounds_ms(duration_ms: u64) -> (u64, u64) {
    if duration_ms < 2500 {
        return (0, duration_ms);
    }
    let edge = if duration_ms < 300_000 {
        ((duration_ms as f64 * 0.02).round() as u64).min(1500)
    } else {
        1500
    };
    (edge, duration_ms.saturating_sub(edge))
}

/// Map SRT cues onto a shot window and detect dialogue density.
pub fn map_srt_to_window(cues: &[SrtCue], s_ms: u64, e_ms: u64) -> (String, bool) {
    if cues.is_empty() {
        return (String::new(), false);
    }
    let dur = e_ms.saturating_sub(s_ms).max(1) as f64;
    let mut ov_ms = 0u64;
    let mut texts = Vec::new();
    for c in cues {
        let ov = e_ms.min(c.end_ms).saturating_sub(s_ms.max(c.start_ms));
        if ov > 0 {
            ov_ms += ov;
            texts.push(c.text.as_str());
        }
    }
    (texts.join(" "), (ov_ms as f64 / dur) >= 0.35)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_natural_shots_up_to_16s_and_covers_long_takes() {
        let cuts = vec![0u64, 9_500u64, 24_500u64];
        let win = build_natural_shot_windows(&cuts, 64);
        assert_eq!(win, vec![(0, 9_500), (9_500, 24_500)]);

        let long = vec![207_000u64, 304_000u64];
        let lw = build_natural_shot_windows(&long, 320);
        assert!(lw.len() >= 8);
        assert_eq!(lw.first().unwrap().0, 207_000);
        assert_eq!(lw.last().unwrap().1, 304_000);
        for pair in lw.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
    }

    #[test]
    fn preserve_boundaries_around_fast_cuts() {
        assert_eq!(build_natural_shot_windows(&[0, 2000, 2300, 3500, 5900], 10),
            vec![(0, 2000), (2300, 3500), (3500, 5900)]);
    }

    #[test]
    fn safe_bounds_keep_96_percent_of_short_clips() {
        let (s, e) = safe_clip_bounds_ms(30_000);
        assert_eq!((s, e), (600, 29_400));
    }
}

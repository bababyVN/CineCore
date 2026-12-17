//! Source ranges are half-open. The picture clock always follows the edit.
use crate::{BeatTier, MediaAtom, SolvedNode, SpeedProfile, StoryNode};
use anyhow::{ensure, Result};

#[derive(Clone, Copy, Debug)]
pub struct Playback {
    pub start_us: u64,
    pub duration_us: u64,
    pub speed: f64,
    pub profile: SpeedProfile,
    pub fitted: bool,
}

impl SpeedProfile {
    pub fn rate(self) -> f64 {
        match self {
            Self::Normal => 1.0,
            Self::RampIn => 1.18,
            Self::ImpactSlowMo => 0.92,
            Self::FastMontage => 1.35,
        }
    }
}

impl StoryNode {
    /// Check timed requirements before ranking. All editorial actions use
    /// normal speed by default. An explicit authored speed still applies.
    pub fn can_place(&self, atom: &MediaAtom) -> bool {
        if self.direction.is_empty() {
            return true;
        }
        let sn = SolvedNode {
            node: self.clone(),
            ..Default::default()
        };
        sn.playback(atom, None).is_ok()
    }
}

impl SolvedNode {
    /// Resolve trim and speed together. A legacy edit can request a longer
    /// shot than exists. Fit the selected shot without exposing the next one.
    pub fn playback(&self, atom: &MediaAtom, file_us: Option<u64>) -> Result<Playback> {
        let n = &self.node;
        let target = n.duration_ms().saturating_mul(1000);
        ensure!(target > 0, "Beat {} is empty", n.id);
        let quote = n.tier == BeatTier::Quote;
        n.validate_direction()?;
        if atom.is_photo() {
            ensure!(!quote, "Dialogue beat {} points to a photo", n.id);
            n.directed_offset_us(atom, 0, target, 1.0, target)?;
            return Ok(Playback {
                start_us: 0,
                duration_us: target,
                speed: 1.0,
                profile: SpeedProfile::Normal,
                fitted: false,
            });
        }
        let base = atom.start_ms.saturating_mul(1000);
        let limit = file_us.unwrap_or(u64::MAX);
        let end = if atom.end_ms > atom.start_ms {
            atom.end_ms.saturating_mul(1000).min(limit)
        } else {
            limit
        };
        ensure!(
            base < end,
            "Beat {} starts beyond the end of {}",
            n.id,
            atom.atom_id
        );
        let explicit = n.speed > 0.05;
        let profile = if quote || explicit {
            SpeedProfile::Normal
        } else {
            self.speed_profile
        };
        let speed = if explicit && !quote {
            (n.speed as f64).clamp(0.25, 4.0)
        } else {
            profile.rate()
        };
        let requested = ((target as f64 * speed).round() as u64).max(1);
        let duration_us = requested.min(end - base);
        let fitted = duration_us != requested;
        let offset = if quote {
            n.dialogue_window(atom, self.best_in_offset_ms)?.0
        } else {
            self.best_in_offset_ms
        };
        let desired = base.saturating_add(offset.saturating_mul(1000));
        if quote {
            ensure!(!fitted && desired <= end - requested,
                "Dialogue beat {} has insufficient source at 1x. Select a longer take or trim the quote.", n.id);
        }
        let rate = duration_us as f64 / target as f64;
        let start_us =
            base + n.directed_offset_us(atom, desired - base, duration_us, rate, end - base)?;
        ensure!(
            rate >= 0.25,
            "Beat {} needs a longer take ({:.2}x)",
            n.id,
            rate
        );
        Ok(Playback {
            start_us,
            duration_us,
            speed: rate,
            profile: if fitted {
                SpeedProfile::Normal
            } else {
                profile
            },
            fitted: fitted || desired > end - duration_us,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoryNode;

    #[test]
    fn short_clip_stays_inside_shot_and_quotes_do_not_time_stretch() {
        let mut sn = SolvedNode {
            node: StoryNode {
                id: 3,
                end_ms: 4320,
                ..Default::default()
            },
            best_in_offset_ms: 150,
            ..Default::default()
        };
        let a = MediaAtom {
            start_ms: 11000,
            end_ms: 14200,
            ..Default::default()
        };
        let p = sn.playback(&a, Some(900_000_000)).unwrap();
        assert_eq!((p.start_us, p.duration_us), (11_000_000, 3_200_000));
        assert!((p.speed - 3.2 / 4.32).abs() < 1e-8);
        sn.node.tier = BeatTier::Quote;
        assert!(sn.playback(&a, None).is_err());
    }

    #[test]
    fn ramp_consumes_source_and_bounds_the_offset() {
        let sn = SolvedNode {
            node: StoryNode {
                end_ms: 2000,
                ..Default::default()
            },
            best_in_offset_ms: 900,
            speed_profile: SpeedProfile::RampIn,
            ..Default::default()
        };
        let a = MediaAtom {
            start_ms: 1000,
            end_ms: 4200,
            ..Default::default()
        };
        let p = sn.playback(&a, Some(4_000_000)).unwrap();
        assert_eq!(p.start_us + p.duration_us, 4_000_000);
        assert_eq!(p.duration_us, 2_360_000);
    }
}

//! The beam, trim and exporter share the same source-clock decision.
use crate::subshot_trim::compute_sliding_in_offset_ms;
use anyhow::Result;
use cinecore_ir::{BeatTier, DirectorIntent, MediaAtom, SolvedNode, SpeedProfile, StoryNode};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    pub offset_ms: u64,
    pub profile: SpeedProfile,
    pub start_us: u64,
    pub end_us: u64,
}

impl Placement {
    pub fn for_take(node: &StoryNode, a: &MediaAtom, sampled_offset: Option<u64>) -> Result<Self> {
        let dur = node.duration_ms();
        let immutable = sampled_offset.is_some()
            || a.is_photo()
            || node.tier == BeatTier::Quote
            || node.direction.needs_observations()
            || node.important_audio()
            || node.speed > 0.05;
        let profile = if immutable {
            SpeedProfile::Normal
        } else if node.tier == BeatTier::Hero
            && node.intent == DirectorIntent::DramaticAction
            && a.motion_energy >= 0.18
            && a.duration_ms() >= dur.saturating_add(1000)
        {
            SpeedProfile::ImpactSlowMo
        } else if matches!(
            node.intent,
            DirectorIntent::HookCuriosity | DirectorIntent::DramaticAction
        ) && dur >= 2500
            && a.duration_ms() >= (dur as f64 * 1.25).round() as u64
        {
            SpeedProfile::RampIn
        } else {
            SpeedProfile::Normal
        };
        let rate = if node.speed > 0.05 && node.tier != BeatTier::Quote {
            (node.speed as f64).clamp(0.25, 4.0)
        } else {
            profile.rate()
        };
        let needed = (dur as f64 * rate).ceil() as u64;
        let preferred =
            sampled_offset.unwrap_or_else(|| compute_sliding_in_offset_ms(a, needed, node.tier));
        let sn = SolvedNode {
            node: node.clone(),
            best_in_offset_ms: preferred,
            speed_profile: profile,
            ..Default::default()
        };
        let play = sn.playback(a, None)?;
        let (start_us, end_us) = a.source_interval_us(&play);
        Ok(Self {
            offset_ms: (play.start_us / 1000).saturating_sub(a.start_ms),
            profile,
            start_us,
            end_us,
        })
    }

    pub fn intersects(&self, b: &Self, margin_us: u64) -> bool {
        self.start_us < b.end_us.saturating_add(margin_us)
            && b.start_us < self.end_us.saturating_add(margin_us)
    }
}

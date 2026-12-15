use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::CartridgeSpec;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShotSizeRatios {
    #[serde(default)]
    pub ws: f64,
    #[serde(default)]
    pub ms: f64,
    #[serde(default)]
    pub cu: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StyleDna {
    #[serde(default)]
    pub source_video: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub hook_avg_shot_ms: u64,
    #[serde(default)]
    pub body_avg_shot_ms: u64,
    #[serde(default)]
    pub climax_avg_shot_ms: u64,
    #[serde(default)]
    pub cuts_per_min: f64,
    #[serde(default)]
    pub shot_size_ratios: ShotSizeRatios,
    #[serde(default)]
    pub avg_luma: f64,
    #[serde(default)]
    pub avg_saturation: f64,
    #[serde(default)]
    pub warmth_score: f64,
    #[serde(default)]
    pub recommended_master_look: String,
    #[serde(default)]
    pub silence_ratio: f64,
    #[serde(default)]
    pub recommended_bgm_volume: f64,
}

impl StyleDna {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read StyleDNA {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid StyleDNA JSON {}", path.display()))
    }

    /// Tune CartridgeSpec pacing and audio parameters safely within editorial bounds.
    pub fn apply_to_cartridge(&self, cart: &mut CartridgeSpec) {
        if self.climax_avg_shot_ms > 0 {
            cart.min_clip_ms = self.climax_avg_shot_ms.clamp(900, 3500);
        }
        if self.body_avg_shot_ms > 0 {
            let max_c = (self.body_avg_shot_ms.saturating_mul(16) / 10).clamp(3200, 12000);
            cart.max_clip_ms = max_c.max(cart.min_clip_ms.saturating_add(1200));
        }
        if self.recommended_bgm_volume > 0.01 {
            cart.bgm_volume = self.recommended_bgm_volume.clamp(0.08, 0.35);
        }
        cart.enable_macro_pacing = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_dna_applies_safe_clamped_pacing_to_cartridge() {
        let dna = StyleDna {
            hook_avg_shot_ms: 1500,
            body_avg_shot_ms: 4200,
            climax_avg_shot_ms: 1100,
            recommended_bgm_volume: 0.24,
            ..Default::default()
        };
        let mut cart: CartridgeSpec = toml::from_str("name = \"t\"").unwrap();
        dna.apply_to_cartridge(&mut cart);
        assert_eq!(cart.min_clip_ms, 1100);
        assert_eq!(cart.max_clip_ms, 6720);
        assert!(cart.enable_macro_pacing);
        assert!((cart.bgm_volume - 0.24).abs() < 1e-6);
    }
}

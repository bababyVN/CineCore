use crate::patches::CriticPatchOp;
use cinecore_ir::{BeatTier, MediaAtom, SolvedTimeline, VaultStore, VisualStrategy};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropoffZone {
    pub start_ms: u64,
    pub end_ms: u64,
    pub center_beat_id: usize,
    pub risk_reason: String,
    pub severity: f64,
    pub suggested_patch: CriticPatchOp,
}

/// Detect potential viewer retention drop-off zones:
/// 1) Monotonous pacing stretches (`>=5` consecutive non-GFX beats spanning >=16s with <450ms duration stddev),
/// 2) Long flat B-roll stretches (`>=25s`) lacking any Quote, GFX, or Breather pause,
/// 3) Static/low-motion plateaus across consecutive B-roll beats (`mean motion_energy < 0.04`).
pub fn detect_cognitive_dropoffs(tl: &SolvedTimeline, vault: &VaultStore) -> Vec<DropoffZone> {
    if tl.nodes.len() < 4 {
        return Vec::new();
    }
    let amap: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut zones: Vec<DropoffZone> = Vec::new();

    // 1. Long flat non-GFX B-roll stretch > 25s without Quote or Breather
    let mut run_start_idx = 0usize;
    for (idx, sn) in tl.nodes.iter().enumerate() {
        let breaks_monotony = sn.node.tier == BeatTier::Quote
            || sn.node.channel.eq_ignore_ascii_case("gfx")
            || sn.node.is_breather
            || sn.node.pre_pause_ms >= 600
            || sn.node.post_pause_ms >= 600;
        let is_end = idx + 1 == tl.nodes.len();
        let seg_end_idx = if breaks_monotony { idx } else if is_end { idx + 1 } else { continue };

        if seg_end_idx > run_start_idx {
            let slice = &tl.nodes[run_start_idx..seg_end_idx];
            let s_ms = slice.first().unwrap().node.start_ms;
            let e_ms = slice.last().unwrap().node.end_ms;
            if e_ms.saturating_sub(s_ms) >= 25_000 && slice.len() >= 4 {
                let mid = &slice[slice.len() / 2];
                zones.push(DropoffZone {
                    start_ms: s_ms,
                    end_ms: e_ms,
                    center_beat_id: mid.node.id,
                    risk_reason: format!(
                        "Long {:.1}s uninterrupted literal B-roll stretch without Quote, GFX, or Breather",
                        (e_ms - s_ms) as f64 / 1000.0
                    ),
                    severity: 0.78,
                    suggested_patch: CriticPatchOp::InsertBreather {
                        after_beat: mid.node.id,
                        duration_ms: 1400,
                        reason: "cognitive_dropoff_breather".into(),
                    },
                });
            }
        }
        run_start_idx = idx + 1;
    }

    // 2. Monotonous cut rhythm (`stddev < 450ms` over 5 consecutive beats spanning >= 16s)
    if tl.nodes.len() >= 5 {
        for win in tl.nodes.windows(5) {
            let s_ms = win[0].node.start_ms;
            let e_ms = win[4].node.end_ms;
            if e_ms.saturating_sub(s_ms) < 16_000 {
                continue;
            }
            if win.iter().any(|sn| sn.node.channel == "gfx" || sn.node.is_breather) {
                continue;
            }
            let durs: Vec<f64> = win.iter().map(|sn| sn.node.duration_ms() as f64).collect();
            let mean = durs.iter().sum::<f64>() / durs.len() as f64;
            let var = durs.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / durs.len() as f64;
            let std = var.sqrt();
            if std < 420.0 {
                let mid = &win[2];
                if !zones.iter().any(|z| z.start_ms < e_ms && z.end_ms > s_ms) {
                    zones.push(DropoffZone {
                        start_ms: s_ms,
                        end_ms: e_ms,
                        center_beat_id: mid.node.id,
                        risk_reason: format!(
                            "Monotonous pacing rhythm (5 beats avg {:.1}s, stddev {:.0}ms)",
                            mean / 1000.0,
                            std
                        ),
                        severity: 0.65,
                        suggested_patch: CriticPatchOp::SetVisualStrategy {
                            beat: mid.node.id,
                            strategy: VisualStrategy::Metaphor,
                            visual_cue: Some(format!("contrast close-up detail for: {}", mid.node.effective_cue())),
                            visual_mood: None,
                            reason: "break_monotonous_rhythm".into(),
                        },
                    });
                }
            }

            // 3. Static low-motion plateau check
            let motions: Vec<f64> = win
                .iter()
                .filter_map(|sn| {
                    sn.chosen_atom_id
                        .as_deref()
                        .and_then(|id| amap.get(id))
                        .map(|a| a.motion_energy as f64)
                })
                .collect();
            if motions.len() == 5 && motions.iter().sum::<f64>() / 5.0 < 0.035 {
                let mid = &win[2];
                if !zones.iter().any(|z| z.center_beat_id == mid.node.id) {
                    zones.push(DropoffZone {
                        start_ms: s_ms,
                        end_ms: e_ms,
                        center_beat_id: mid.node.id,
                        risk_reason: "Low-motion static plateau across 5 consecutive beats".into(),
                        severity: 0.60,
                        suggested_patch: CriticPatchOp::InsertBreather {
                            after_beat: mid.node.id,
                            duration_ms: 1200,
                            reason: "low_motion_plateau_reset".into(),
                        },
                    });
                }
            }
        }
    }

    zones
}

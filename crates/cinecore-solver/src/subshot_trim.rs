use cinecore_ir::{BeatTier, MediaAtom, SolvedTimeline, VaultStore};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

/// Compute optimal in-point offset (`ms`) inside a natural camera shot for a beat of length `beat_dur_ms`.
/// Avoids abrupt cut-edge frames (`±150ms`) when headroom allows and lands ~200ms before action onset.
pub fn compute_sliding_in_offset_ms(atom: &MediaAtom, beat_dur_ms: u64, tier: BeatTier) -> u64 {
    if tier == BeatTier::Quote || atom.is_photo() {
        return 0;
    }
    let atom_dur = atom.duration_ms();
    if atom_dur <= beat_dur_ms.saturating_add(250) {
        return 0;
    }
    let max_offset = atom_dur.saturating_sub(beat_dur_ms);
    let edge_guard = if max_offset >= 400 { 150 } else { 0 };

    if atom.action_curve.len() < 2 {
        return edge_guard.min(max_offset);
    }

    let mut best_i = 0usize;
    let mut best_score = f32::NEG_INFINITY;
    for i in 0..atom.action_curve.len() {
        let onset = if i == 0 {
            atom.action_curve[0] * 0.75
        } else {
            (atom.action_curve[i] - atom.action_curve[i - 1]).max(0.0) * 0.65
                + atom.action_curve[i] * 0.35
        };
        if onset > best_score {
            best_score = onset;
            best_i = i;
        }
    }
    let peak_t_ms =
        ((best_i as f64 / atom.action_curve.len() as f64) * atom_dur as f64).round() as u64;
    let raw = peak_t_ms.saturating_sub(200);
    raw.clamp(edge_guard, max_offset.saturating_sub(edge_guard).max(edge_guard))
        .min(max_offset)
}

/// Optional local frame-exact cut refinement (±160ms max) via `workers/video_read.py --refine-ms`.
/// Never changes timeline `StoryNode.start_ms/end_ms` so voiceover sync remains locked.
pub fn refine_solved_cuts_with_video_read(
    tl: &mut SolvedTimeline,
    vault: &VaultStore,
    python_exe: &Path,
    video_read_script: &Path,
) -> usize {
    if !python_exe.is_file() || !video_read_script.is_file() {
        return 0;
    }
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();
    let mut refined = 0usize;
    for i in 0..tl.nodes.len() {
        let sn=&tl.nodes[i];
        let n = &sn.node;
        if sn.chosen_candidate().is_some_and(|c|c.window.is_some()) || n.direction.needs_observations() || n.pinned_atom_id.is_some() || !(n.is_hook || n.tier == BeatTier::Hero) || n.tier == BeatTier::Quote || n.is_breather {
            continue;
        }
        let Some(aid) = &sn.chosen_atom_id else {
            continue;
        };
        let Some(atom) = atom_map.get(aid.as_str()).copied() else {
            continue;
        };
        if atom.is_photo() || atom.uri.is_empty() || !Path::new(&atom.uri).is_file() {
            continue;
        }
        let Ok(playback) = sn.playback(atom, None) else { continue; };
        let beat_dur = playback.duration_us.div_ceil(1000);
        if atom.duration_ms() <= beat_dur.saturating_add(400) {
            continue;
        }
        let cur_abs_ms = atom.start_ms.saturating_add(sn.best_in_offset_ms);
        let Ok(out) = Command::new(python_exe)
            .arg(video_read_script)
            .args(["--video"])
            .arg(&atom.uri)
            .args(["--refine-ms", &cur_abs_ms.to_string()])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
            continue;
        };
        let Some(new_abs) = val
            .get("cut_ms")
            .or_else(|| val.get("refined_ms"))
            .and_then(|x| x.as_u64())
        else {
            continue;
        };
        let conf = val.get("confidence").and_then(|x| x.as_f64()).unwrap_or(1.0);
        if conf < 0.25 {
            continue;
        }
        let delta = new_abs as i64 - cur_abs_ms as i64;
        let clamped_abs = (cur_abs_ms as i64 + delta.clamp(-160, 160)).max(atom.start_ms as i64) as u64;
        let max_in = atom.end_ms.saturating_sub(beat_dur);
        let new_in_abs = clamped_abs.min(max_in).max(atom.start_ms);
        let new_off = new_in_abs.saturating_sub(atom.start_ms);
        if new_off != sn.best_in_offset_ms {
            let mut changed=sn.clone();
            changed.best_in_offset_ms=new_off;
            if tl.nodes.iter().enumerate().any(|(j,other)|i!=j &&
                other.chosen_atom_id.as_deref().and_then(|id|atom_map.get(id))
                    .is_some_and(|a|changed.shares_source_time(atom,other,a))){continue;}
            tl.nodes[i]=changed;
            refined += 1;
        }
    }
    refined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliding_offset_respects_edge_guard_and_action_onset() {
        let a = MediaAtom {
            atom_id: "shot1".into(),
            kind: "video".into(),
            start_ms: 0,
            end_ms: 12_000,
            action_curve: vec![0.02, 0.03, 0.05, 0.85, 0.60, 0.15, 0.10, 0.08],
            ..Default::default()
        };
        let off = compute_sliding_in_offset_ms(&a, 3000, BeatTier::Broll);
        // Peak index 3/8 * 12000 = 4500ms, minus 200ms = 4300ms
        assert!((4100..=4500).contains(&off), "unexpected offset {off}");
        assert_eq!(compute_sliding_in_offset_ms(&a, 3000, BeatTier::Quote), 0);
    }
}

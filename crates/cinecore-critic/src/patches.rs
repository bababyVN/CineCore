use anyhow::{Context, Result};
use cinecore_gfx::MotionGfxPlan;
use cinecore_ir::{DirectorBlueprint, Mood, SolvedTimeline, StoryNode, VaultStore, VisualStrategy};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CriticPatchOp {
    InsertBreather {
        after_beat: usize,
        duration_ms: u64,
        #[serde(default)]
        reason: String,
    },
    AdjustPause {
        beat: usize,
        #[serde(default)]
        pre_pause_ms: Option<u64>,
        #[serde(default)]
        post_pause_ms: Option<u64>,
        #[serde(default)]
        reason: String,
    },
    RejectAndReswap {
        beat: usize,
        #[serde(default)]
        atom_id: Option<String>,
        #[serde(default)]
        replacement_atom_id: Option<String>,
        #[serde(default)]
        reason: String,
    },
    ShiftGfxCue {
        beat: usize,
        delta_ms: i64,
        #[serde(default)]
        reason: String,
    },
    RefineCut {
        beat: usize,
        delta_ms: i64,
        #[serde(default)]
        reason: String,
    },
    SetVisualStrategy {
        beat: usize,
        strategy: VisualStrategy,
        #[serde(default)]
        visual_cue: Option<String>,
        #[serde(default)]
        visual_mood: Option<Mood>,
        #[serde(default)]
        reason: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PatchApplyReport {
    pub total_ops: usize,
    pub applied: usize,
    pub skipped: usize,
    #[serde(default)]
    pub missing_beats: Vec<usize>,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct PatchFileWrapper {
    patches: Vec<CriticPatchOp>,
}

pub fn parse_critic_patches(raw: &str) -> Result<Vec<CriticPatchOp>> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<CriticPatchOp>>(trimmed)
            .context("Failed to parse patches JSON array")
    } else {
        serde_json::from_str::<PatchFileWrapper>(trimmed)
            .map(|w| w.patches)
            .context("Failed to parse patches JSON object (`{\"patches\": [...]}`)")
    }
}

fn add_signed_ms(val: u64, delta: i64) -> u64 {
    if delta >= 0 {
        val.saturating_add(delta as u64)
    } else {
        val.saturating_sub(delta.unsigned_abs())
    }
}

fn shift_story_nodes_pause(
    mut nodes: Vec<&mut StoryNode>,
    target_beat: usize,
    pre_override: Option<u64>,
    post_update: PauseUpdate,
) -> Option<i64> {
    let idx = nodes.iter().position(|n| n.id == target_beat)?;
    let old_pre = nodes[idx].pre_pause_ms;
    let old_post = nodes[idx].post_pause_ms;

    let new_pre = pre_override.unwrap_or(old_pre);
    let new_post = match post_update {
        PauseUpdate::Add(add_ms) => old_post.saturating_add(add_ms),
        PauseUpdate::Set(Some(v)) => v,
        PauseUpdate::Set(None) => old_post,
    };

    let delta = (new_pre as i64 - old_pre as i64) + (new_post as i64 - old_post as i64);
    nodes[idx].pre_pause_ms = new_pre;
    nodes[idx].post_pause_ms = new_post;
    nodes[idx].end_ms = add_signed_ms(nodes[idx].end_ms, delta).max(nodes[idx].start_ms);

    if delta != 0 {
        for later in nodes.into_iter().skip(idx + 1) {
            later.start_ms = add_signed_ms(later.start_ms, delta);
            later.end_ms = add_signed_ms(later.end_ms, delta).max(later.start_ms);
        }
    }
    Some(delta)
}

#[derive(Clone, Copy)]
enum PauseUpdate {
    Add(u64),
    Set(Option<u64>),
}

pub fn apply_critic_patches(
    ops: &[CriticPatchOp],
    mut blueprint: Option<&mut DirectorBlueprint>,
    mut solved: Option<&mut SolvedTimeline>,
    mut gfx_plan: Option<&mut MotionGfxPlan>,
    vault: Option<&VaultStore>,
) -> PatchApplyReport {
    let mut report = PatchApplyReport {
        total_ops: ops.len(),
        ..Default::default()
    };

    for op in ops {
        match op {
            CriticPatchOp::InsertBreather {
                after_beat,
                duration_ms,
                reason,
            } => {
                let mut changed = false;
                if let Some(bp) = blueprint.as_deref_mut() {
                    let refs: Vec<&mut StoryNode> = bp.nodes.iter_mut().collect();
                    if shift_story_nodes_pause(refs, *after_beat, None, PauseUpdate::Add(*duration_ms))
                        .is_some()
                    {
                        changed = true;
                    }
                }
                if let Some(tl) = solved.as_deref_mut() {
                    let refs: Vec<&mut StoryNode> =
                        tl.nodes.iter_mut().map(|sn| &mut sn.node).collect();
                    if shift_story_nodes_pause(refs, *after_beat, None, PauseUpdate::Add(*duration_ms))
                        .is_some()
                    {
                        changed = true;
                    }
                }
                if changed {
                    report.applied += 1;
                    report.notes.push(format!(
                        "insert_breather after beat {} +{}ms ({})",
                        after_beat, duration_ms, reason
                    ));
                } else {
                    report.skipped += 1;
                    report.notes.push(format!(
                        "SKIP insert_breather: beat {} not found",
                        after_beat
                    ));
                }
            }
            CriticPatchOp::AdjustPause {
                beat,
                pre_pause_ms,
                post_pause_ms,
                reason,
            } => {
                let mut changed = false;
                if let Some(bp) = blueprint.as_deref_mut() {
                    let refs: Vec<&mut StoryNode> = bp.nodes.iter_mut().collect();
                    if shift_story_nodes_pause(
                        refs,
                        *beat,
                        *pre_pause_ms,
                        PauseUpdate::Set(*post_pause_ms),
                    )
                    .is_some()
                    {
                        changed = true;
                    }
                }
                if let Some(tl) = solved.as_deref_mut() {
                    let refs: Vec<&mut StoryNode> =
                        tl.nodes.iter_mut().map(|sn| &mut sn.node).collect();
                    if shift_story_nodes_pause(
                        refs,
                        *beat,
                        *pre_pause_ms,
                        PauseUpdate::Set(*post_pause_ms),
                    )
                    .is_some()
                    {
                        changed = true;
                    }
                }
                if changed {
                    report.applied += 1;
                    report.notes.push(format!(
                        "adjust_pause beat {} pre={:?} post={:?} ({})",
                        beat, pre_pause_ms, post_pause_ms, reason
                    ));
                } else {
                    report.skipped += 1;
                    report
                        .notes
                        .push(format!("SKIP adjust_pause: beat {} not found", beat));
                }
            }
            CriticPatchOp::RejectAndReswap {
                beat,
                atom_id,
                replacement_atom_id,
                reason,
            } => {
                let Some(tl) = solved.as_deref_mut() else {
                    report.skipped += 1;
                    report
                        .notes
                        .push(format!("SKIP reject_and_reswap beat {}: no SolvedTimeline", beat));
                    continue;
                };
                let Some(sn) = tl.nodes.iter_mut().find(|sn| sn.node.id == *beat) else {
                    report.skipped += 1;
                    report
                        .notes
                        .push(format!("SKIP reject_and_reswap: beat {} not found", beat));
                    continue;
                };

                let prev_atom = sn.chosen_atom_id.clone().unwrap_or_default();
                let next_atom: Option<String> = if let Some(explicit_rep) = replacement_atom_id {
                    let exists = vault
                        .map(|v| v.atoms.iter().any(|a| a.atom_id == *explicit_rep))
                        .unwrap_or(true);
                    if exists {
                        Some(explicit_rep.clone())
                    } else {
                        None
                    }
                } else {
                    sn.top_candidates
                        .iter()
                        .find(|cand| {
                            cand.atom_id != prev_atom
                                && atom_id.as_deref() != Some(cand.atom_id.as_str())
                                && vault
                                    .map(|v| {
                                        v.atoms
                                            .iter()
                                            .any(|a| a.atom_id == cand.atom_id && a.clean)
                                    })
                                    .unwrap_or(true)
                        })
                        .map(|cand| cand.atom_id.clone())
                };

                if let Some(new_id) = next_atom {
                    sn.chosen_atom_id = Some(new_id.clone());
                    sn.needs_refill = false;
                    report.applied += 1;
                    report.notes.push(format!(
                        "reject_and_reswap beat {}: {} -> {} ({})",
                        beat, prev_atom, new_id, reason
                    ));
                } else {
                    sn.needs_refill = true;
                    sn.refill_reason = format!("critic_rejected: {reason}");
                    if !report.missing_beats.contains(beat) {
                        report.missing_beats.push(*beat);
                    }
                    report.skipped += 1;
                    report.notes.push(format!(
                        "MISSING reject_and_reswap beat {}: flagged needs_refill (no valid alternate candidate)",
                        beat
                    ));
                }
            }
            CriticPatchOp::ShiftGfxCue {
                beat,
                delta_ms,
                reason,
            } => {
                let Some(gp) = gfx_plan.as_deref_mut() else {
                    report.skipped += 1;
                    report
                        .notes
                        .push(format!("SKIP shift_gfx_cue beat {}: no MotionGfxPlan", beat));
                    continue;
                };
                let mut hits = 0usize;
                for ho in &mut gp.html_overlays {
                    if ho.beat_id == *beat {
                        ho.start_ms = add_signed_ms(ho.start_ms, *delta_ms);
                        hits += 1;
                    }
                }
                for nc in &mut gp.newspaper_cards {
                    if nc.beat_id == *beat {
                        nc.start_ms = add_signed_ms(nc.start_ms, *delta_ms);
                        hits += 1;
                    }
                }
                for sp in &mut gp.split_screens {
                    if sp.beat_id == *beat {
                        sp.start_ms = add_signed_ms(sp.start_ms, *delta_ms);
                        hits += 1;
                    }
                }
                for kc in &mut gp.kinetic_callouts {
                    if kc.beat_id == *beat {
                        kc.start_ms = add_signed_ms(kc.start_ms, *delta_ms);
                        hits += 1;
                    }
                }
                for pi in &mut gp.punch_ins {
                    if pi.beat_id == *beat {
                        pi.start_ms = add_signed_ms(pi.start_ms, *delta_ms);
                        hits += 1;
                    }
                }
                if hits > 0 {
                    report.applied += 1;
                    report.notes.push(format!(
                        "shift_gfx_cue beat {} {:+}ms across {} cues ({})",
                        beat, delta_ms, hits, reason
                    ));
                } else {
                    report.skipped += 1;
                    report.notes.push(format!(
                        "SKIP shift_gfx_cue: no GFX cues found for beat {}",
                        beat
                    ));
                }
            }
            CriticPatchOp::RefineCut {
                beat,
                delta_ms,
                reason,
            } => {
                let Some(tl) = solved.as_deref_mut() else {
                    report.skipped += 1;
                    report.notes.push(format!("SKIP refine_cut beat {}: no SolvedTimeline", beat));
                    continue;
                };
                let Some(sn) = tl.nodes.iter_mut().find(|sn| sn.node.id == *beat) else {
                    report.skipped += 1;
                    report.notes.push(format!("SKIP refine_cut: beat {} not found", beat));
                    continue;
                };
                let clamp_delta = (*delta_ms).clamp(-160, 160);
                let max_off = sn
                    .chosen_atom_id
                    .as_deref()
                    .and_then(|aid| vault.and_then(|v| v.atoms.iter().find(|a| a.atom_id == aid)))
                    .map(|a| a.duration_ms().saturating_sub(sn.node.duration_ms()))
                    .unwrap_or(500);
                let new_off = if clamp_delta >= 0 {
                    sn.best_in_offset_ms.saturating_add(clamp_delta as u64).min(max_off)
                } else {
                    sn.best_in_offset_ms.saturating_sub(clamp_delta.unsigned_abs())
                };
                sn.best_in_offset_ms = new_off;
                report.applied += 1;
                report.notes.push(format!(
                    "refine_cut beat {} {:+}ms -> in_offset={}ms ({})",
                    beat, clamp_delta, new_off, reason
                ));
            }
            CriticPatchOp::SetVisualStrategy {
                beat,
                strategy,
                visual_cue,
                visual_mood,
                reason,
            } => {
                let mut changed = false;
                let update_node = |n: &mut StoryNode| {
                    n.visual_strategy = *strategy;
                    if let Some(cue) = visual_cue {
                        n.visual_cue = cue.clone();
                    }
                    if let Some(m) = visual_mood {
                        n.visual_mood = Some(*m);
                    }
                };
                if let Some(bp) = blueprint.as_deref_mut() {
                    if let Some(n) = bp.nodes.iter_mut().find(|n| n.id == *beat) {
                        update_node(n);
                        changed = true;
                    }
                }
                if let Some(tl) = solved.as_deref_mut() {
                    if let Some(sn) = tl.nodes.iter_mut().find(|sn| sn.node.id == *beat) {
                        update_node(&mut sn.node);
                        changed = true;
                    }
                }
                if changed {
                    report.applied += 1;
                    report.notes.push(format!(
                        "set_visual_strategy beat {} -> {:?} ({})",
                        beat, strategy, reason
                    ));
                } else {
                    report.skipped += 1;
                    report.notes.push(format!(
                        "SKIP set_visual_strategy: beat {} not found",
                        beat
                    ));
                }
            }
        }
    }

    report
}

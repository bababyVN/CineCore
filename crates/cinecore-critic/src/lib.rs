use anyhow::{Context, Result};
use cinecore_audio::SoundDesignPlan;
use cinecore_gfx::{MotionGfxPlan, PunchInCue};
use cinecore_ir::{BeatTier, CartridgeSpec, MediaAtom, ShotSize, SolvedNode, SolvedTimeline, VaultStore};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeatCritique {
    pub beat_id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub chosen_atom_id: Option<String>,
    pub entity_match_score: f64,
    pub cleanliness_score: f64,
    pub pacing_score: f64,
    pub polish_score: f64,
    pub overall_score: f64,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub refill_query: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineCritiqueReport {
    pub project_name: String,
    pub total_beats: usize,
    pub threshold: f64,
    pub overall_score: f64,
    pub grade: String,
    pub avg_entity_score: f64,
    pub avg_cleanliness_score: f64,
    pub avg_pacing_score: f64,
    pub avg_polish_score: f64,
    pub beats_below_threshold: usize,
    pub auto_refinements_applied: usize,
    pub score_before_refine: f64,
    #[serde(default)]
    pub weak_beats: Vec<BeatCritique>,
    #[serde(default)]
    pub refill_queries: Vec<String>,
    #[serde(default)]
    pub actionable_summary: Vec<String>,
}

impl TimelineCritiqueReport {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read TimelineCritiqueReport: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid TimelineCritiqueReport JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn to_markdown(&self) -> String {
        let mut md = format!(
            "# CineCore 3.0 Critic-Refiner Audit Report — {}\n\n\
             - **Final Score:** `{:.2}/10` (Grade `{}` | Before Auto-Refine: `{:.2}/10`)\n\
             - **Threshold:** `{:.2}/10` | **Beats < Threshold:** `{}/{}`\n\
             - **Auto-Refinements Applied:** `{}`\n\
             - **Axis Breakdown:** Entity `{:.2}` | Cleanliness `{:.2}` | Pacing `{:.2}` | Polish `{:.2}`\n\n\
             ## Summary\n",
            self.project_name,
            self.overall_score,
            self.grade,
            self.score_before_refine,
            self.threshold,
            self.beats_below_threshold,
            self.total_beats,
            self.auto_refinements_applied,
            self.avg_entity_score,
            self.avg_cleanliness_score,
            self.avg_pacing_score,
            self.avg_polish_score
        );
        for line in &self.actionable_summary {
            md.push_str(&format!("- {line}\n"));
        }
        if !self.weak_beats.is_empty() {
            md.push_str("\n## Weak Beats Needing Stronger Sources (`cinecore hunt-v3`)\n");
            for wb in self.weak_beats.iter().take(40) {
                md.push_str(&format!(
                    "- **Beat #{:03}** (`{:.2}s..{:.2}s`) | Score `{:.2}/10` (E={:.1}, C={:.1}, P={:.1}, Pol={:.1}) | `{}`\n",
                    wb.beat_id,
                    wb.start_ms as f64 / 1000.0,
                    wb.end_ms as f64 / 1000.0,
                    wb.overall_score,
                    wb.entity_match_score,
                    wb.cleanliness_score,
                    wb.pacing_score,
                    wb.polish_score,
                    wb.issues.join("; ")
                ));
            }
        }
        if !self.refill_queries.is_empty() {
            md.push_str("\n## Suggested `cinecore hunt-v3` Queries\n");
            for q in self.refill_queries.iter().take(25) {
                md.push_str(&format!("- `{q}`\n"));
            }
        }
        md
    }
}

fn parse_siglip_from_reason(reason: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"SigLIP=([-0-9.]+)").unwrap());
    re.captures(reason).and_then(|c| c[1].parse::<f64>().ok())
}

fn chosen_siglip(sn: &SolvedNode) -> f64 {
    let Some(aid) = sn.chosen_atom_id.as_deref() else {
        return 0.0;
    };
    sn.top_candidates
        .iter()
        .find(|c| c.atom_id == aid)
        .or_else(|| sn.top_candidates.first())
        .and_then(|c| parse_siglip_from_reason(&c.reason))
        .unwrap_or(0.095)
}

fn is_strict_era_clash(req_phase: &str, atom_phase: &str) -> bool {
    (req_phase.eq_ignore_ascii_case("then") && atom_phase.eq_ignore_ascii_case("now"))
        || (req_phase.eq_ignore_ascii_case("now") && atom_phase.eq_ignore_ascii_case("then"))
}

fn atom_matches_scope(atom: &MediaAtom, req_scope: &str) -> bool {
    if req_scope.is_empty() {
        return true;
    }
    atom.tags.iter().any(|t| t == req_scope)
}

fn compute_entity_and_cleanliness(
    sn: &SolvedNode,
    atom_opt: Option<&MediaAtom>,
    siglip: f64,
    issues: &mut Vec<String>,
) -> (f64, f64) {
    let n = &sn.node;
    let Some(atom) = atom_opt else {
        issues.push("missing_chosen_atom".into());
        return (0.0, 0.0);
    };

    let mut entity: f64 = if siglip >= 0.125 {
        9.7
    } else if siglip >= 0.105 {
        9.0
    } else if siglip >= 0.090 {
        8.2
    } else if siglip >= 0.075 {
        7.0
    } else {
        issues.push(format!("low_siglip({siglip:.3})"));
        5.2
    };

    if let Some(req_scope) = n.required_scope.as_deref().filter(|s| !s.is_empty()) {
        if atom_matches_scope(atom, req_scope) {
            entity += 0.3;
        } else {
            entity -= 3.2;
            issues.push(format!("scope_mismatch(want={req_scope})"));
        }
    }
    if let Some(req_phase) = n.required_phase.as_deref().filter(|s| !s.is_empty()) {
        if atom.phase.eq_ignore_ascii_case(req_phase) {
            entity += 0.2;
        } else if is_strict_era_clash(req_phase, &atom.phase) {
            entity -= 1.8;
            issues.push(format!("phase_mismatch(want={req_phase},got={})", atom.phase));
        }
    }
    if let Some(req_scene) = n.required_scene_id.as_deref().filter(|s| !s.is_empty()) {
        if atom.scene_id == req_scene {
            entity += 0.4;
        } else {
            entity -= 2.0;
            issues.push(format!("scene_mismatch(want={req_scene})"));
        }
    }

    let mut clean = 10.0f64;
    if !atom.clean {
        clean -= 3.5;
        issues.push("flagged_unclean".into());
    }
    if n.tier == BeatTier::Broll && atom.has_lip_flap {
        clean -= 2.5;
        issues.push("lip_flap_on_broll".into());
    }
    if atom.has_corner_bug {
        clean -= 1.5;
        issues.push("corner_bug_present".into());
    }
    if atom.width > 0 && atom.width < 720 {
        clean -= 1.5;
        issues.push(format!("low_res({}x{})", atom.width, atom.height));
    }
    if atom.letterbox_ratio > 0.10 {
        clean -= 1.0;
        issues.push("heavy_letterbox".into());
    }

    (entity.clamp(0.0, 10.0), clean.clamp(0.0, 10.0))
}

fn suggest_refill_query(sn: &SolvedNode) -> Option<String> {
    let n = &sn.node;
    let base = if !n.visual_cue.trim().is_empty() {
        n.visual_cue.split_whitespace().take(7).collect::<Vec<_>>().join(" ")
    } else {
        n.narration.split_whitespace().take(7).collect::<Vec<_>>().join(" ")
    };
    if base.trim().is_empty() {
        return None;
    }
    if !n.section_title.is_empty()
        && !base
            .to_ascii_lowercase()
            .contains(&n.section_title.to_ascii_lowercase())
    {
        Some(format!("{} {}", n.section_title, base))
    } else {
        Some(base)
    }
}

fn grade_for_score(s: f64) -> String {
    if s >= 9.3 {
        "S+".into()
    } else if s >= 8.8 {
        "S".into()
    } else if s >= 8.2 {
        "A".into()
    } else if s >= 7.4 {
        "B".into()
    } else if s >= 6.5 {
        "C".into()
    } else {
        "D".into()
    }
}

/// Evaluate all beats across Entity Match, Cleanliness, Pacing Rhythm, and Polish/Interrupts.
pub fn evaluate_timeline(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
    threshold: f64,
) -> TimelineCritiqueReport {
    let atom_map: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();

    let mut sfx_beats: HashSet<usize> = HashSet::new();
    let mut drop_beats: HashSet<usize> = HashSet::new();
    if let Some(sp) = sound_plan {
        for c in &sp.sfx_cues {
            sfx_beats.insert(c.beat_id);
        }
        for d in &sp.music_drops {
            drop_beats.insert(d.target_beat_id);
        }
    }

    let mut gfx_beats: HashSet<usize> = HashSet::new();
    if let Some(gp) = gfx_plan {
        for c in &gp.punch_ins {
            gfx_beats.insert(c.beat_id);
        }
        for c in &gp.kinetic_callouts {
            gfx_beats.insert(c.beat_id);
        }
        for c in &gp.split_screens {
            gfx_beats.insert(c.beat_id);
        }
        for c in &gp.newspaper_cards {
            gfx_beats.insert(c.beat_id);
        }
    }

    let mut prev_shot_size: Option<ShotSize> = None;
    let mut same_shot_streak = 0usize;
    let mut static_photo_streak = 0usize;
    let mut last_interrupt_ms = 0u64;

    let mut critiques: Vec<BeatCritique> = Vec::with_capacity(tl.nodes.len());

    for sn in &tl.nodes {
        let n = &sn.node;
        let dur_ms = n.duration_ms();
        let atom_opt = sn.chosen_atom_id.as_deref().and_then(|id| atom_map.get(id).copied());
        let mut issues = Vec::new();
        let siglip = chosen_siglip(sn);

        let (entity_score, clean_score) = compute_entity_and_cleanliness(sn, atom_opt, siglip, &mut issues);

        let mut pacing = 9.5f64;
        if dur_ms < ((cartridge.min_clip_ms as f64) * 0.65) as u64 {
            pacing -= 1.5;
            issues.push("too_short_flash_cut".into());
        } else if n.tier != BeatTier::Hero && dur_ms > ((cartridge.max_clip_ms as f64) * 1.55) as u64 {
            pacing -= 1.4;
            issues.push("stale_long_clip".into());
        }

        if let Some(atom) = atom_opt {
            if prev_shot_size == Some(atom.shot_size) && atom.shot_size != ShotSize::Unknown {
                same_shot_streak += 1;
            } else {
                same_shot_streak = 1;
            }
            prev_shot_size = Some(atom.shot_size);
            if same_shot_streak >= 5 {
                pacing -= 1.1;
                issues.push("monotonous_shot_size_streak".into());
            }

            if atom.is_photo() {
                static_photo_streak += 1;
            } else {
                static_photo_streak = 0;
            }
            if static_photo_streak >= 4 && !gfx_beats.contains(&n.id) {
                pacing -= 1.1;
                issues.push("long_static_photo_streak".into());
            }
        }
        pacing = pacing.clamp(0.0, 10.0);

        let has_interrupt = sfx_beats.contains(&n.id)
            || drop_beats.contains(&n.id)
            || gfx_beats.contains(&n.id)
            || n.is_section_start
            || n.is_title_card;
        let mut polish = 8.6f64;
        if has_interrupt {
            polish += 1.1;
            last_interrupt_ms = n.start_ms;
        } else if n.start_ms.saturating_sub(last_interrupt_ms) > 14_000 {
            polish -= 1.8;
            issues.push("flat_stretch_no_pattern_interrupt".into());
        }
        polish = polish.clamp(0.0, 10.0);

        let overall = (0.42 * entity_score + 0.23 * clean_score + 0.18 * pacing + 0.17 * polish)
            .clamp(0.0, 10.0);

        let refill_query = if overall < threshold {
            suggest_refill_query(sn)
        } else {
            None
        };

        critiques.push(BeatCritique {
            beat_id: n.id,
            start_ms: n.start_ms,
            end_ms: n.end_ms,
            chosen_atom_id: sn.chosen_atom_id.clone(),
            entity_match_score: entity_score,
            cleanliness_score: clean_score,
            pacing_score: pacing,
            polish_score: polish,
            overall_score: overall,
            issues,
            refill_query,
        });
    }

    let n_total = critiques.len().max(1) as f64;
    let avg_e = critiques.iter().map(|c| c.entity_match_score).sum::<f64>() / n_total;
    let avg_c = critiques.iter().map(|c| c.cleanliness_score).sum::<f64>() / n_total;
    let avg_p = critiques.iter().map(|c| c.pacing_score).sum::<f64>() / n_total;
    let avg_pol = critiques.iter().map(|c| c.polish_score).sum::<f64>() / n_total;
    let overall_score = critiques.iter().map(|c| c.overall_score).sum::<f64>() / n_total;

    let mut weak_beats: Vec<BeatCritique> = critiques
        .into_iter()
        .filter(|c| c.overall_score < threshold)
        .collect();
    weak_beats.sort_by(|a, b| a.overall_score.partial_cmp(&b.overall_score).unwrap_or(std::cmp::Ordering::Equal));

    let mut seen_q = HashSet::new();
    let mut refill_queries = Vec::new();
    for wb in &weak_beats {
        if let Some(q) = &wb.refill_query {
            if seen_q.insert(q.to_ascii_lowercase()) {
                refill_queries.push(q.clone());
            }
        }
    }

    let mut actionable_summary = Vec::new();
    if weak_beats.is_empty() {
        actionable_summary.push("All beats passed threshold cleanly; timeline ready for final render.".into());
    } else {
        actionable_summary.push(format!(
            "{} beat(s) scored below {:.2}/10 — run `cinecore hunt-v3` with the suggested refill queries if higher visual match is desired.",
            weak_beats.len(),
            threshold
        ));
    }

    TimelineCritiqueReport {
        project_name: tl.project_name.clone(),
        total_beats: tl.nodes.len(),
        threshold,
        overall_score,
        grade: grade_for_score(overall_score),
        avg_entity_score: avg_e,
        avg_cleanliness_score: avg_c,
        avg_pacing_score: avg_p,
        avg_polish_score: avg_pol,
        beats_below_threshold: weak_beats.len(),
        auto_refinements_applied: 0,
        score_before_refine: overall_score,
        weak_beats,
        refill_queries,
        actionable_summary,
    }
}

/// Audit a timeline and optionally apply deterministic auto-refinements:
/// (1) swap unclean/weak beats to better unused clean candidates from `top_candidates` while preserving 0-repeat,
/// (2) inject subtle `PunchInCue` on flat `>14s` stretches when `gfx_plan` is supplied.
pub fn critique_and_refine(
    tl: &mut SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    sound_plan: Option<&SoundDesignPlan>,
    mut gfx_plan: Option<&mut MotionGfxPlan>,
    threshold: f64,
    auto_refine: bool,
) -> TimelineCritiqueReport {
    let initial = evaluate_timeline(
        tl,
        vault,
        cartridge,
        sound_plan,
        gfx_plan.as_deref(),
        threshold,
    );
    let score_before = initial.overall_score;

    let mut applied = 0usize;
    if auto_refine {
        let atom_map: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
        let mut used_atoms: HashSet<String> = tl
            .nodes
            .iter()
            .filter_map(|sn| sn.chosen_atom_id.clone())
            .collect();
        let weak_ids: HashMap<usize, &BeatCritique> = initial
            .weak_beats
            .iter()
            .map(|wb| (wb.beat_id, wb))
            .collect();

        // 1. Swap weak/unclean chosen atoms for strictly better clean unused candidates
        for sn in &mut tl.nodes {
            let Some(wb) = weak_ids.get(&sn.node.id) else {
                continue;
            };
            let cur_id = sn.chosen_atom_id.clone();
            let req_scope = sn.node.required_scope.as_deref().unwrap_or("");
            let req_phase = sn.node.required_phase.as_deref().unwrap_or("");

            let mut best_swap: Option<(String, f64)> = None;
            for cand in &sn.top_candidates {
                if Some(cand.atom_id.as_str()) == cur_id.as_deref() || used_atoms.contains(&cand.atom_id) {
                    continue;
                }
                let Some(atom) = atom_map.get(cand.atom_id.as_str()).copied() else {
                    continue;
                };
                if !atom_matches_scope(atom, req_scope) {
                    continue;
                }
                if !req_phase.is_empty() && is_strict_era_clash(req_phase, &atom.phase) {
                    continue;
                }
                if !atom.clean || (sn.node.tier == BeatTier::Broll && atom.has_lip_flap) {
                    continue;
                }
                let mut tmp_issues = Vec::new();
                let sig = parse_siglip_from_reason(&cand.reason).unwrap_or(0.09);
                let (e_sc, c_sc) = compute_entity_and_cleanliness(sn, Some(atom), sig, &mut tmp_issues);
                let proxy = 0.65 * e_sc + 0.35 * c_sc;
                let cur_proxy = 0.65 * wb.entity_match_score + 0.35 * wb.cleanliness_score;
                if proxy > cur_proxy + 0.35 && best_swap.as_ref().map(|(_, bs)| proxy > *bs).unwrap_or(true) {
                    best_swap = Some((cand.atom_id.clone(), proxy));
                }
            }

            if let Some((new_id, _)) = best_swap {
                if let Some(old) = cur_id {
                    used_atoms.remove(&old);
                }
                used_atoms.insert(new_id.clone());
                sn.chosen_atom_id = Some(new_id);
                applied += 1;
            }
        }

        // 2. Inject subtle PunchInCue into flat >14s stretches if MotionGfxPlan provided
        if let Some(ref mut gp) = gfx_plan {
            let mut total_dur = 0u64;
            let mut existing_punch_beats: HashSet<usize> = gp.punch_ins.iter().map(|p| p.beat_id).collect();
            let mut flat_beat_ids: HashSet<usize> = HashSet::new();
            for wb in &initial.weak_beats {
                if wb.issues.iter().any(|i| i == "flat_stretch_no_pattern_interrupt") {
                    flat_beat_ids.insert(wb.beat_id);
                }
            }
            for sn in &tl.nodes {
                total_dur = total_dur.max(sn.node.end_ms);
                if flat_beat_ids.contains(&sn.node.id)
                    && !existing_punch_beats.contains(&sn.node.id)
                    && sn.node.duration_ms() >= 1500
                {
                    gp.punch_ins.push(PunchInCue {
                        beat_id: sn.node.id,
                        start_ms: sn.node.start_ms,
                        duration_ms: sn.node.duration_ms(),
                        peak_scale: 1.07,
                        hold_ms: 800.min(sn.node.duration_ms() / 2),
                        reason: "critic_flat_stretch_rescue".into(),
                    });
                    existing_punch_beats.insert(sn.node.id);
                    applied += 1;
                }
            }
            gp.recompute_stats(total_dur);
        }
    }

    let mut final_rep = evaluate_timeline(
        tl,
        vault,
        cartridge,
        sound_plan,
        gfx_plan.as_deref(),
        threshold,
    );
    final_rep.auto_refinements_applied = applied;
    final_rep.score_before_refine = score_before;
    if applied > 0 {
        final_rep.actionable_summary.insert(
            0,
            format!(
                "Critic-Refiner applied {} refinement(s), lifting overall score from {:.2}/10 to {:.2}/10.",
                applied, score_before, final_rep.overall_score
            ),
        );
    }
    final_rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_gfx::GfxStats;
    use cinecore_ir::{CandidatePick, MediaMode, Mood, StoryNode};

    #[test]
    fn critic_flags_lip_flap_and_auto_refines_to_clean_candidate() {
        let mk_atom = |id: &str, lip_flap: bool| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(), uri: "x".into(),
            kind: "video".into(), phase: "then".into(), start_ms: 0, end_ms: 3500, width: 1920, height: 1080,
            luma: 0.5, motion_energy: 0.1, shot_size: ShotSize::MS, has_lip_flap: lip_flap,
            transcript: "".into(), action_caption: "".into(), phash: "0".into(), clean: !lip_flap,
            tags: vec!["char_01".into()], embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0,
            has_corner_bug: false, letterbox_ratio: 0.0, scene_id: "".into(), characters: vec![],
            dense_labels: vec![], virtual_url: None,
        };

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![mk_atom("dirty_talker", true), mk_atom("clean_broll", false)],
        };
        let mut tl = SolvedTimeline {
            project_name: "CriticTest".into(), video_title: "CriticTest".into(),
            cartridge_name: "docu".into(), voice_path: "".into(), srt_path: "".into(),
            bgm_path: "".into(), watermark_label: "CC".into(),
            nodes: vec![
                SolvedNode {
                    node: StoryNode {
                        id: 1, start_ms: 0, end_ms: 16_000,
                        narration: "Narrator line here".into(), visual_cue: "Quiet street".into(),
                        tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Neutral,
                        section_number: None, section_title: "Act".into(), is_hook: false,
                        is_title_card: true, is_section_start: false, lower_third_label: "".into(),
                        required_source_id: None, required_scope: Some("char_01".into()),
                        required_phase: Some("then".into()), quote_keywords: vec![],
                        required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
                        dense_2fps_action: false, narrative_arc: None,
                    },
                    chosen_atom_id: Some("dirty_talker".into()),
                    top_candidates: vec![
                        CandidatePick { atom_id: "dirty_talker".into(), score: 10.0, reason: "SigLIP=0.1100".into() },
                        CandidatePick { atom_id: "clean_broll".into(), score: 9.8, reason: "SigLIP=0.1120".into() },
                    ],
                },
                SolvedNode {
                    node: StoryNode {
                        id: 2, start_ms: 16_000, end_ms: 20_000,
                        narration: "Later flat scene".into(), visual_cue: "Empty hall".into(),
                        tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Neutral,
                        section_number: None, section_title: "Act".into(), is_hook: false,
                        is_title_card: false, is_section_start: false, lower_third_label: "".into(),
                        required_source_id: None, required_scope: Some("char_01".into()),
                        required_phase: Some("then".into()), quote_keywords: vec![],
                        required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
                        dense_2fps_action: false, narrative_arc: None,
                    },
                    chosen_atom_id: Some("dirty_talker".into()), // simulate dirty weak second beat too
                    top_candidates: vec![],
                },
            ],
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu","max_clip_ms":4500}"#).unwrap();
        let mut gfx = MotionGfxPlan {
            project_name: "CriticTest".into(),
            punch_ins: vec![], kinetic_callouts: vec![], split_screens: vec![], newspaper_cards: vec![],
            stats: GfxStats { total_punch_ins: 0, total_kinetic_callouts: 0, total_split_screens: 0, total_newspaper_cards: 0, visual_interrupts_per_min: 0.0 },
        };

        let rep = critique_and_refine(&mut tl, &vault, &spec, None, Some(&mut gfx), 9.0, true);
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("clean_broll"));
        assert!(rep.auto_refinements_applied >= 2);
        assert!(rep.overall_score > rep.score_before_refine);
        assert_eq!(gfx.punch_ins.len(), 1);
        assert!(rep.to_markdown().contains("Critic-Refiner Audit Report"));
    }
}

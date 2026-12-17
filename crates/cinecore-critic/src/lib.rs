use anyhow::{Context, Result};

pub mod dropoff;
pub mod editorial;
mod sequence;
pub use dropoff::{detect_cognitive_dropoffs, DropoffZone};
pub mod patches;
pub use patches::{apply_critic_patches, parse_critic_patches, CriticPatchOp, PatchApplyReport};
use cinecore_audio::SoundDesignPlan;
use cinecore_gfx::{MotionGfxPlan, PunchInCue};
use cinecore_ir::{BeatTier, CartridgeSpec, MediaAtom, ShotSize, SolvedNode, SolvedTimeline, VaultStore};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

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
    /// Include issues even when a strong score elsewhere masks the problem.
    #[serde(default)]
    pub issue_beats: std::collections::BTreeMap<String, Vec<usize>>,
    #[serde(default)]
    pub requires_review: bool,
    #[serde(default)]
    pub refill_queries: Vec<String>,
    #[serde(default)]
    pub actionable_summary: Vec<String>,
    #[serde(default)]
    pub dropoff_zones: Vec<DropoffZone>,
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
            "# CineCore Critic-Refiner Audit Report — {}\n\n\
             - **Timeline estimate:** `{:.2}/10` (Grade `{}` | Before Auto-Refine: `{:.2}/10`)\n\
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
        if !self.issue_beats.is_empty() {
            md.push_str("\n## Flags across all beats\n");
            for (issue, ids) in &self.issue_beats {
                md.push_str(&format!("- `{issue}` ({} beats) {:?}\n", ids.len(), ids));
            }
        }
        if !self.dropoff_zones.is_empty() {
            md.push_str("\n## Cognitive Drop-off Risk Zones\n");
            for z in self.dropoff_zones.iter().take(15) {
                md.push_str(&format!(
                    "- `{:.1}s..{:.1}s` (Beat #{}) [sev {:.2}]: {}\n",
                    z.start_ms as f64 / 1000.0,
                    z.end_ms as f64 / 1000.0,
                    z.center_beat_id,
                    z.severity,
                    z.risk_reason
                ));
            }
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

    let mut entity: f64 = if !siglip.is_finite() {
        issues.push("unverified_selection".into());
        5.0
    } else if siglip >= 0.125 {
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
    if atom.has_corner_bug && atom.crop_zoom <= 1.01 {
        clean -= 1.5;
        issues.push("corner_bug_present".into());
    }
    if !atom.overlay_cropped_out {
        if atom.has_burned_subs {
            clean -= 2.2;
            issues.push("burned_in_subtitles".into());
        }
        if atom.has_streamer_pip {
            clean -= 2.5;
            issues.push("streamer_pip_box".into());
        }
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
        for c in &gp.html_overlays {
            gfx_beats.insert(c.beat_id);
        }
    }

    let mut prev_shot_size: Option<ShotSize> = None;
    let mut same_shot_streak = 0usize;
    let mut static_photo_streak = 0usize;
    let mut last_interrupt_ms = 0u64;

    let mut source_max_ms: HashMap<&str, u64> = HashMap::new();
    let mut has_long_film = false;
    let mut long_film_has_bible = false;
    for a in &vault.atoms {
        if !a.is_photo() {
            let cur_max = source_max_ms.entry(a.source_id.as_str()).or_insert(0);
            *cur_max = (*cur_max).max(a.end_ms);
            if a.end_ms >= 1_200_000 {
                has_long_film = true;
                if !a.scene_id.is_empty() {
                    long_film_has_bible = true;
                }
            }
        }
    }
    let mut prev_non_hook_long: Option<(&str, u64)> = None;
    let mut backward_jumps = 0usize;
    let mut huge_leaps = 0usize;
    let mut non_gfx_beats = 0usize;
    let mut video_beats = 0usize;
    let mut last_cid_source: Option<&str> = None;
    let mut consecutive_cid_ms: u64 = 0;
    let total_dur_ms: u64 = tl.nodes.iter().map(|sn| sn.node.duration_ms()).sum();

    let mut critiques: Vec<BeatCritique> = Vec::with_capacity(tl.nodes.len());

    for sn in &tl.nodes {
        let n = &sn.node;
        let dur_ms = n.duration_ms();
        let is_gfx_beat = n.channel.eq_ignore_ascii_case("gfx") || gfx_beats.contains(&n.id);
        let atom_opt = sn.chosen_atom_id.as_deref().and_then(|id| atom_map.get(id).copied());
        if !is_gfx_beat {
            non_gfx_beats += 1;
            if atom_opt.is_some_and(|a| !a.is_photo()) {
                video_beats += 1;
            }
        }
        let mut issues = Vec::new();
        let siglip = sn.chosen_similarity().unwrap_or(f64::NAN);
        let (entity_score, clean_score) = if atom_opt.is_none() && n.channel.eq_ignore_ascii_case("gfx")
            && (gfx_beats.contains(&n.id) || !n.gfx_html_path.is_empty() || !n.overlay_elements.is_empty()) {
            issues.push("unverified_graphic".into());
            (5.0, 8.0)
        } else {
            compute_entity_and_cleanliness(sn, atom_opt, siglip, &mut issues)
        };
        if let Some(a) = atom_opt {
            if !n.accepts_take(a) || !n.cast_matches(a) { issues.push("take_constraint_conflict".into()); }
            if a.audio_tags.iter().any(|t|t=="speech_without_detected_face") {issues.push("check_speech_frames".into());}
            if n.tier==BeatTier::Hero && a.has_lip_flap && !tl.voice_path.is_empty() {issues.push("check_speech_frames".into());}
            if n.pinned_atom_id.as_ref().is_some_and(|pin| pin != &a.atom_id) {
                issues.push("broken_lock".into());
            }
            match sn.playback(a, None) {
                Err(_) => issues.push("insufficient_source".into()),
                Ok(p) if p.fitted && p.speed < 0.75 => issues.push("heavy_slowdown".into()),
                Ok(p) if p.fitted => issues.push("source_range_adjusted".into()),
                _ => {}
            }
        }
        if sn.needs_refill { issues.push("needs_refill".into()); }

        let mut pacing = 9.5f64;
        if cartridge.max_continuous_source_ms > 0 {
            if let Some(atom) = atom_opt.filter(|a| !a.is_photo() && !is_gfx_beat) {
                if last_cid_source == Some(atom.source_id.as_str()) {
                    consecutive_cid_ms = consecutive_cid_ms.saturating_add(dur_ms);
                    if consecutive_cid_ms > cartridge.max_continuous_source_ms {
                        pacing -= 1.6;
                        issues.push("content_id_continuous_clip".into());
                    }
                } else {
                    last_cid_source = Some(atom.source_id.as_str());
                    consecutive_cid_ms = dur_ms;
                }
            } else {
                last_cid_source = None;
                consecutive_cid_ms = 0;
            }
        }
        let max_elastic_hold_ms = if matches!(
            n.intent,
            cinecore_ir::DirectorIntent::EmotionalBreathe
                | cinecore_ir::DirectorIntent::ExplainerStory
        ) {
            10_000u64.max(((cartridge.max_clip_ms as f64) * 2.2) as u64)
        } else {
            ((cartridge.max_clip_ms as f64) * 1.55) as u64
        };
        if dur_ms < ((cartridge.min_clip_ms as f64) * 0.65) as u64 {
            pacing -= 1.5;
            issues.push("too_short_flash_cut".into());
        } else if !is_gfx_beat && atom_opt.is_some_and(|a| a.is_photo()) {
            if dur_ms > 7000 {
                pacing -= 2.8;
                issues.push("stale_static_photo_hold(>7s)".into());
            } else if dur_ms > 4800 {
                pacing -= 1.8;
                issues.push("stale_static_photo_hold(>4.8s)".into());
            }
        } else if n.tier != BeatTier::Hero && dur_ms > max_elastic_hold_ms {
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

            let is_long_src = source_max_ms.get(atom.source_id.as_str()).copied().unwrap_or(0) >= 600_000;
            if cartridge.chronological_weight >= 1.5 && !n.is_hook && is_long_src {
                if let Some((prev_src, prev_ms)) = prev_non_hook_long {
                    if prev_src == atom.source_id {
                        if atom.start_ms + 30_000 < prev_ms {
                            pacing -= 2.2;
                            backward_jumps += 1;
                            issues.push("narrative_backward_jump".into());
                        } else if n.required_scene_id.as_deref().unwrap_or("").is_empty()
                            && atom.start_ms.abs_diff(prev_ms) > 900_000
                        {
                            pacing -= 1.8;
                            huge_leaps += 1;
                            issues.push("narrative_time_leap_15m".into());
                        }
                    }
                }
                prev_non_hook_long = Some((atom.source_id.as_str(), atom.start_ms));
            }
        }
        pacing = pacing.clamp(0.0, 10.0);

        let has_interrupt = sfx_beats.contains(&n.id)
            || drop_beats.contains(&n.id)
            || gfx_beats.contains(&n.id)
            || n.channel.eq_ignore_ascii_case("gfx")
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
    let mut overall_score = critiques.iter().map(|c| c.overall_score).sum::<f64>() / n_total;

    let mut issue_beats = std::collections::BTreeMap::<String, Vec<usize>>::new();
    for c in &critiques {
        for issue in &c.issues {
            let key = issue.split('(').next().unwrap_or(issue);
            issue_beats.entry(key.to_string()).or_default().push(c.beat_id);
        }
    }
    let critical = ["missing_chosen_atom", "insufficient_source", "take_constraint_conflict", "broken_lock"]
        .iter().any(|k| issue_beats.contains_key(*k));
    let requires_review = critical || ["unverified_selection", "low_siglip", "lip_flap_on_broll",
            "unverified_graphic", "heavy_slowdown", "needs_refill", "check_speech_frames"]
        .iter().any(|k| issue_beats.contains_key(*k)) || critiques.iter().any(|c| c.overall_score < threshold);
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

    let clean_atoms = vault.atoms.iter().filter(|a| a.clean).count();
    let indexed_atoms = vault.atoms.iter().filter(|a| a.clean && !a.scene_id.is_empty()).count();
    let mut actionable_summary = Vec::new();
    let missing_long_bible = has_long_film && cartridge.chronological_weight >= 1.5 && !long_film_has_bible;
    let missing_univ_bible = !has_long_film && clean_atoms >= 25 && indexed_atoms == 0;
    if missing_long_bible {
        overall_score = (overall_score - 1.5).max(0.0);
        actionable_summary.push(
            "CRITICAL: Long film (>20m) cut without Story Bible (0 scene_id atoms) — run 'cinecore understand' before 'cut'!".into(),
        );
    } else if missing_univ_bible {
        overall_score = (overall_score - 0.8).max(0.0);
        actionable_summary.push(
            "Vault has >=25 clean atoms without Universal Story Bible — run 'cinecore understand' so scenes, web photos, and recurring subjects are organized before cutting.".into(),
        );
    }
    if backward_jumps > 0 || huge_leaps > 0 {
        actionable_summary.push(format!(
            "Continuity audit: narrative_backward_jumps={backward_jumps}, narrative_time_leaps_15m={huge_leaps}."
        ));
    }
    let refill_flagged = tl.nodes.iter().filter(|sn| sn.needs_refill).count();
    if refill_flagged > 0 {
        actionable_summary.push(format!(
            "Match Floor Guard: {refill_flagged} beat(s) flagged 'needs_refill' (SigLIP < 0.085 or missing candidate) — switch to HTML GFX or run targeted refill."
        ));
    }
    actionable_summary.push("Timeline estimates only. Check the rendered program against the recording before approval.".into());
    if let Some(ids) = issue_beats.get("lip_flap_on_broll") {
        actionable_summary.push(format!("Review {} B-roll shots with a speech flag. This may come from subtitle overlap and does not establish visible lip motion.", ids.len()));
    }
    if !weak_beats.is_empty() {
        actionable_summary.push(format!(
            "{} beat(s) scored below {:.2}/10 — run `cinecore hunt-v3` with the suggested refill queries if higher visual match is desired.",
            weak_beats.len(),
            threshold
        ));
    }

    let video_ratio = video_beats as f64 / non_gfx_beats.max(1) as f64;
    if non_gfx_beats >= 4 && video_ratio < 0.50 {
        let pen = ((0.50 - video_ratio) * 5.0).min(2.5);
        overall_score = (overall_score - pen).max(0.0);
        actionable_summary.push(format!(
            "SLIDESHOW WARNING: Only {:.0}% moving video ({}/{} non-GFX beats; target >=60%).",
            video_ratio * 100.0,
            video_beats,
            non_gfx_beats
        ));
    }
    let avg_beat_sec = (total_dur_ms as f64 / 1000.0) / n_total;
    if tl.nodes.len() >= 4 && cartridge.max_clip_ms <= 6000 && avg_beat_sec > 5.5 {
        let pen = ((avg_beat_sec - 5.5) * 0.45).min(2.0);
        overall_score = (overall_score - pen).max(0.0);
        actionable_summary.push(format!(
            "SLOW PACING WARNING: Avg shot {:.1}s (target 2.5-4.5s).",
            avg_beat_sec
        ));
    }

    let mut grade = grade_for_score(overall_score);
    if non_gfx_beats >= 4 {
        if video_ratio < 0.25 && matches!(grade.as_str(), "S+" | "S" | "A" | "B") {
            grade = "C".into();
        } else if video_ratio < 0.45 && matches!(grade.as_str(), "S+" | "S" | "A") {
            grade = "B".into();
        }
    }

    if critical {
        grade = "D".into();
    } else if requires_review && matches!(grade.as_str(), "S+" | "S" | "A") {
        grade = "B".into();
    }
    let dropoff_zones = detect_cognitive_dropoffs(tl, vault);
    for z in &dropoff_zones {
        actionable_summary.push(format!(
            "DROPOFF RISK {:.1}s..{:.1}s (beat {}): {}",
            z.start_ms as f64 / 1000.0,
            z.end_ms as f64 / 1000.0,
            z.center_beat_id,
            z.risk_reason
        ));
    }

    TimelineCritiqueReport {
        project_name: tl.project_name.clone(),
        total_beats: tl.nodes.len(),
        threshold,
        overall_score,
        grade,
        avg_entity_score: avg_e,
        avg_cleanliness_score: avg_c,
        avg_pacing_score: avg_p,
        avg_polish_score: avg_pol,
        beats_below_threshold: weak_beats.len(),
        auto_refinements_applied: 0,
        score_before_refine: overall_score,
        weak_beats,
        issue_beats,
        requires_review,
        refill_queries,
        actionable_summary,
        dropoff_zones,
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
        for pos in 0..tl.nodes.len() {
            let sn=&tl.nodes[pos];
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
                if !sn.node.accepts_auto_swap(atom) {
                    continue;
                }
                if tl.proposed_take(sn.node.id,&cand.atom_id,false,&atom_map).is_err(){continue;}
                let mut tmp_issues = Vec::new();
                let Some(sig) = cand.similarity() else { continue; };
                if sig < sn.node.similarity_floor() && !sn.node.explicit_evidence() { continue; }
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
                tl.nodes[pos].replace_take(new_id, false);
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
                    && !sn.node.reserves_picture()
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
                "Critic applied {} edits. Diagnostic score before {:.2}/10, after {:.2}/10.",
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
            atom_id: id.into(), source_id: id.into(), source_title: id.into(), uri: id.into(),
            kind: "video".into(), phase: "then".into(), start_ms: 0, end_ms: 17000, width: 1920, height: 1080,
            luma: 0.5, motion_energy: 0.1, shot_size: ShotSize::MS, has_lip_flap: lip_flap,
            transcript: "".into(), action_caption: "".into(), phash: "0".into(), clean: !lip_flap,
            tags: vec!["char_01".into()], embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0,
            has_corner_bug: false, letterbox_ratio: 0.0, scene_id: "".into(), characters: vec![],
            dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![mk_atom("dirty_talker", true), mk_atom("clean_broll", false)],
            ..Default::default()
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
                        dense_2fps_action: false, narrative_arc: None, ..Default::default()
                    },
                    chosen_atom_id: Some("dirty_talker".into()),
                    top_candidates: vec![
                        CandidatePick { window: None, visual_similarity: None, atom_id: "dirty_talker".into(), score: 10.0, reason: "SigLIP=0.1100".into() },
                        CandidatePick { window: None, visual_similarity: None, atom_id: "clean_broll".into(), score: 9.8, reason: "SigLIP=0.1120".into() },
                    ],
                    ..Default::default()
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
                        dense_2fps_action: false, narrative_arc: None, ..Default::default()
                    },
                    chosen_atom_id: Some("dirty_talker".into()), // simulate dirty weak second beat too
                    top_candidates: vec![],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu","max_clip_ms":4500}"#).unwrap();
        let mut gfx = MotionGfxPlan {
            project_name: "CriticTest".into(),
            punch_ins: vec![], kinetic_callouts: vec![], split_screens: vec![], newspaper_cards: vec![],
            html_overlays: vec![],
            stats: GfxStats { total_punch_ins: 0, total_kinetic_callouts: 0, total_split_screens: 0, total_newspaper_cards: 0, visual_interrupts_per_min: 0.0 },
        };

        let rep = critique_and_refine(&mut tl, &vault, &spec, None, Some(&mut gfx), 9.0, true);
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("clean_broll"));
        assert!(rep.auto_refinements_applied >= 2);
        assert!(rep.overall_score > rep.score_before_refine);
        assert_eq!(gfx.punch_ins.len(), 1);
        assert!(rep.to_markdown().contains("Critic-Refiner Audit Report"));
    }

    #[test]
    fn critic_penalizes_chaotic_backward_jumps_and_missing_story_bible() {
        let mk_long_atom = |id: &str, start_ms: u64| MediaAtom {
            atom_id: id.into(), source_id: "movie_full".into(), source_title: "Movie".into(), uri: "m.mp4".into(),
            kind: "video".into(), phase: "then".into(), start_ms, end_ms: start_ms + 3500, width: 1920, height: 1080,
            luma: 0.45, motion_energy: 0.08, shot_size: ShotSize::MS, has_lip_flap: false,
            transcript: "".into(), action_caption: "".into(), phash: id.into(), clean: true,
            tags: vec![], embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0,
            has_corner_bug: false, letterbox_ratio: 0.0, scene_id: "".into(), characters: vec![],
            dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };
        let vault = VaultStore {
            topic: "recap".into(),
            model_id: "m".into(),
            atoms: vec![mk_long_atom("late_min105", 6_300_000), mk_long_atom("early_min11", 660_000)],
            ..Default::default()
        };
        let mut tl = SolvedTimeline {
            project_name: "BlindCut".into(), video_title: "BlindCut".into(),
            cartridge_name: "phephim_recap".into(), voice_path: "".into(), srt_path: "".into(),
            bgm_path: "".into(), watermark_label: "".into(),
            nodes: vec![
                SolvedNode {
                    node: StoryNode {
                        id: 1, start_ms: 0, end_ms: 3500,
                        narration: "Act 1 scene".into(), visual_cue: "office".into(),
                        tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Tense,
                        is_hook: false, ..Default::default()
                    },
                    chosen_atom_id: Some("late_min105".into()),
                    top_candidates: vec![CandidatePick { window: None, visual_similarity: None, atom_id: "late_min105".into(), score: 10.0, reason: "SigLIP=0.1100".into() }],
                    ..Default::default()
                },
                SolvedNode {
                    node: StoryNode {
                        id: 2, start_ms: 3500, end_ms: 7000,
                        narration: "Next beat".into(), visual_cue: "street".into(),
                        tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Tense,
                        is_hook: false, ..Default::default()
                    },
                    chosen_atom_id: Some("early_min11".into()),
                    top_candidates: vec![CandidatePick { window: None, visual_similarity: None, atom_id: "early_min11".into(), score: 10.0, reason: "SigLIP=0.1100".into() }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"phephim_recap","chronological_weight":4.5,"max_clip_ms":4400}"#).unwrap();
        let rep = critique_and_refine(&mut tl, &vault, &spec, None, None, 9.2, false);
        assert!(rep.actionable_summary.iter().any(|s| s.contains("without Story Bible")));
        assert!(rep.actionable_summary.iter().any(|s| s.contains("narrative_backward_jumps=1")));
        assert!(rep.weak_beats.iter().any(|w| w.issues.iter().any(|i| i == "narrative_backward_jump")));
    }

    #[test]
    fn critic_rejects_slow_static_slideshow_as_grade_c_or_lower() {
        let mk_photo = |id: &str| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(), uri: format!("{id}.jpg"),
            kind: "photo".into(), phase: "now".into(), start_ms: 0, end_ms: 0, width: 1920, height: 1080,
            luma: 0.5, motion_energy: 0.0, shot_size: ShotSize::WS, has_lip_flap: false,
            transcript: "".into(), action_caption: "".into(), phash: id.into(), clean: true,
            tags: vec![], embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0,
            has_corner_bug: false, letterbox_ratio: 0.0, scene_id: "s1".into(), characters: vec![],
            dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };
        let nodes: Vec<SolvedNode> = (1..=6)
            .map(|i| SolvedNode {
                node: StoryNode {
                    id: i, start_ms: (i as u64 - 1) * 8500, end_ms: (i as u64) * 8500,
                    narration: "Slow static slide".into(), visual_cue: "plane".into(),
                    tier: BeatTier::Hero, media_mode: MediaMode::Auto, mood: Mood::Tense,
                    ..Default::default()
                },
                chosen_atom_id: Some(format!("p{i}")),
                top_candidates: vec![CandidatePick { window: None, visual_similarity: None, atom_id: format!("p{i}"), score: 10.0, reason: "SigLIP=0.1400".into() }],
                ..Default::default()
            })
            .collect();
        let vault = VaultStore {
            topic: "doc".into(), model_id: "m".into(),
            atoms: (1..=6).map(|i| mk_photo(&format!("p{i}"))).collect(),
            ..Default::default()
        };
        let mut tl = SolvedTimeline {
            project_name: "SlideshowFail".into(), video_title: "SlideshowFail".into(),
            cartridge_name: "top15_docu".into(), nodes, ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu","max_clip_ms":4500}"#).unwrap();
        let rep = critique_and_refine(&mut tl, &vault, &spec, None, None, 8.5, false);
        assert!(rep.overall_score < 7.4, "Expected slideshow score < 7.4, got {}", rep.overall_score);
        assert!(matches!(rep.grade.as_str(), "C" | "D"), "Expected C or D grade, got {}", rep.grade);
        assert!(rep.actionable_summary.iter().any(|s| s.contains("SLIDESHOW WARNING")));
        assert!(rep.actionable_summary.iter().any(|s| s.contains("SLOW PACING WARNING")));
    }

    #[test]
    fn test_critic_flags_burned_subs_pip_and_content_id() {
        let mut a1 = MediaAtom {
            atom_id: "dirty1".into(),
            source_id: "movie_x".into(),
            uri: "d1.mp4".into(),
            kind: "video".into(),
            start_ms: 0,
            end_ms: 4000,
            width: 1920,
            height: 1080,
            shot_size: ShotSize::WS,
            clean: true,
            phash: "1111".into(),
            embedding: vec![1.0, 0.0],
            has_burned_subs: true,
            ..Default::default()
        };
        let a2 = MediaAtom {
            atom_id: "dirty2".into(),
            source_id: "movie_x".into(),
            uri: "d2.mp4".into(),
            kind: "video".into(),
            start_ms: 4000,
            end_ms: 8000,
            width: 1920,
            height: 1080,
            shot_size: ShotSize::MS,
            clean: true,
            phash: "2222".into(),
            embedding: vec![1.0, 0.0],
            has_streamer_pip: true,
            ..Default::default()
        };
        a1.luma = 0.5;
        let vault = VaultStore {
            atoms: vec![a1, a2],
            ..Default::default()
        };
        let mut tl = SolvedTimeline {
            project_name: "SubPipCid".into(),
            cartridge_name: "phephim_recap".into(),
            nodes: vec![
                SolvedNode {
                    node: StoryNode {
                        id: 1,
                        start_ms: 0,
                        end_ms: 3000,
                        tier: BeatTier::Broll,
                        ..Default::default()
                    },
                    chosen_atom_id: Some("dirty1".into()),
                    top_candidates: vec![CandidatePick { window: None, visual_similarity: None,
                        atom_id: "dirty1".into(),
                        score: 10.0,
                        reason: "SigLIP=0.1400".into(),
                    }],
                    ..Default::default()
                },
                SolvedNode {
                    node: StoryNode {
                        id: 2,
                        start_ms: 3000,
                        end_ms: 6000,
                        tier: BeatTier::Broll,
                        ..Default::default()
                    },
                    chosen_atom_id: Some("dirty2".into()),
                    top_candidates: vec![CandidatePick { window: None, visual_similarity: None,
                        atom_id: "dirty2".into(),
                        score: 10.0,
                        reason: "SigLIP=0.1400".into(),
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec =
            serde_json::from_str(r#"{"name":"phephim_recap","max_continuous_source_ms":4500}"#)
                .unwrap();
        let rep = critique_and_refine(&mut tl, &vault, &spec, None, None, 9.5, false);
        assert!(rep.weak_beats.iter().any(|b| b.beat_id == 1 && b.issues.iter().any(|i| i == "burned_in_subtitles")));
        assert!(rep.weak_beats.iter().any(|b| b.beat_id == 2 && b.issues.iter().any(|i| i == "streamer_pip_box")));
        assert!(rep.weak_beats.iter().any(|b| b.beat_id == 2 && b.issues.iter().any(|i| i == "content_id_continuous_clip")));
    }

    #[test]
    fn test_apply_critic_patches_all_ops() {
        use cinecore_gfx::{GfxStats, HtmlGfxCue};
        use cinecore_ir::{DirectorBlueprint, VisualStrategy};

        let mut bp = DirectorBlueprint {
            nodes: vec![
                StoryNode {
                    id: 1,
                    start_ms: 0,
                    end_ms: 3000,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    start_ms: 3000,
                    end_ms: 6000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let vault = VaultStore {
            atoms: vec![
                MediaAtom {
                    atom_id: "bad_atom".into(),
                    clean: true,
                    ..Default::default()
                },
                MediaAtom {
                    atom_id: "good_atom".into(),
                    end_ms: 5000,
                    clean: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut tl = SolvedTimeline {
            nodes: vec![
                SolvedNode {
                    node: bp.nodes[0].clone(),
                    chosen_atom_id: Some("bad_atom".into()),
                    top_candidates: vec![
                        CandidatePick { window: None, visual_similarity: None,
                            atom_id: "bad_atom".into(),
                            score: 12.0,
                            reason: "first".into(),
                        },
                        CandidatePick { window: None, visual_similarity: Some(0.126),
                            atom_id: "good_atom".into(),
                            score: 11.5,
                            reason: "second".into(),
                        },
                    ],
                    ..Default::default()
                },
                SolvedNode {
                    node: bp.nodes[1].clone(),
                    chosen_atom_id: None,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut gp = MotionGfxPlan {
            project_name: "p".into(),
            punch_ins: vec![],
            kinetic_callouts: vec![],
            split_screens: vec![],
            newspaper_cards: vec![],
            html_overlays: vec![HtmlGfxCue {
                beat_id: 2,
                start_ms: 3000,
                duration_ms: 2000,
                html_path: "a.html".into(),
                transparent: false,
                rendered_path: "".into(),
            }],
            stats: GfxStats {
                total_punch_ins: 0,
                total_kinetic_callouts: 0,
                total_split_screens: 0,
                total_newspaper_cards: 0,
                visual_interrupts_per_min: 0.0,
            },
        };

        let ops = parse_critic_patches(
            r#"[
              {"op":"insert_breather","after_beat":1,"duration_ms":1500,"reason":"hook breath"},
              {"op":"adjust_pause","beat":2,"pre_pause_ms":300,"post_pause_ms":200,"reason":"tighten"},
              {"op":"reject_and_reswap","beat":1,"atom_id":"bad_atom","reason":"subtitles"},
              {"op":"shift_gfx_cue","beat":2,"delta_ms":500,"reason":"align word"},
              {"op":"set_visual_strategy","beat":2,"strategy":"ironic_contrast","visual_cue":"empty office","visual_mood":"tense","reason":"subtext"}
            ]"#,
        )
        .unwrap();

        let mut unmeasured=tl.clone();
        unmeasured.nodes[0].top_candidates[1].visual_similarity=None;
        let skipped=apply_critic_patches(&ops[2..3],None,Some(&mut unmeasured),None,Some(&vault));
        assert_eq!(skipped.applied,0);
        assert_eq!(unmeasured.nodes[0].chosen_atom_id.as_deref(),Some("bad_atom"));
        // Reject a duplicate, a stale swap and an attempt to override a lock.
        let mut duplicate = tl.clone();
        duplicate.nodes[1].chosen_atom_id = Some("good_atom".into());
        let dup = apply_critic_patches(&ops[2..3], None, Some(&mut duplicate), None, Some(&vault));
        assert_eq!(dup.applied, 0);
        assert!(duplicate.nodes[0].needs_refill);
        duplicate.nodes[1].chosen_atom_id = None;
        duplicate.nodes[0].node.pinned_atom_id = Some("bad_atom".into());
        let pinned = apply_critic_patches(&ops[2..3], None, Some(&mut duplicate), None, Some(&vault));
        assert_eq!(pinned.applied, 0);
        assert_eq!(duplicate.nodes[0].chosen_atom_id.as_deref(), Some("bad_atom"));
        tl.nodes[0].best_in_offset_ms = 4200;
        let rep = apply_critic_patches(&ops, Some(&mut bp), Some(&mut tl), Some(&mut gp), Some(&vault));
        assert_eq!(tl.nodes[0].best_in_offset_ms, 0);
        let stale = apply_critic_patches(&ops[2..3], None, Some(&mut tl), None, Some(&vault));
        assert_eq!(stale.applied, 0);
        assert!(!tl.nodes[0].needs_refill);
        assert_eq!(rep.total_ops, 5);
        assert_eq!(rep.applied, 5);
        assert_eq!(rep.skipped, 0);
        assert_eq!(bp.nodes[0].post_pause_ms, 1500);
        assert_eq!(bp.nodes[0].end_ms, 4500);
        assert_eq!(bp.nodes[1].start_ms, 4500);
        assert_eq!(bp.nodes[1].pre_pause_ms, 300);
        assert_eq!(bp.nodes[1].post_pause_ms, 200);
        assert_eq!(bp.nodes[1].end_ms, 8000);
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("good_atom"));
        assert_eq!(gp.html_overlays[0].start_ms, 3500);
        assert_eq!(tl.nodes[1].node.visual_strategy, VisualStrategy::IronicContrast);
        assert_eq!(tl.nodes[1].node.visual_cue, "empty office");
        assert_eq!(tl.nodes[1].node.visual_mood, Some(Mood::Tense));
    }

    #[test]
    fn test_apply_critic_patches_refine_cut_and_missing_beats() {
        let mut tl = SolvedTimeline {
            nodes: vec![
                SolvedNode {
                    node: StoryNode {
                        id: 1,
                        start_ms: 0,
                        end_ms: 4000,
                        visual_cue: "radar operator".into(),
                        ..Default::default()
                    },
                    chosen_atom_id: Some("bad_only".into()),
                    best_in_offset_ms: 100,
                    top_candidates: vec![CandidatePick { window: None, visual_similarity: None,
                        atom_id: "bad_only".into(),
                        score: 9.0,
                        reason: "only".into(),
                    }],
                    ..Default::default()
                },
                SolvedNode {
                    node: StoryNode {
                        id: 2,
                        start_ms: 4000,
                        end_ms: 8000,
                        visual_cue: "control tower".into(),
                        ..Default::default()
                    },
                    chosen_atom_id: Some("good_atom".into()),
                    best_in_offset_ms: 100,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let vault = VaultStore {
            atoms: vec![MediaAtom {
                atom_id: "bad_only".into(),
                clean: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let ops = parse_critic_patches(
            r#"[
              {"op":"reject_and_reswap","beat":1,"atom_id":"bad_only","reason":"burned subtitle"},
              {"op":"refine_cut","beat":2,"delta_ms":300,"reason":"trim pre-roll"}
            ]"#,
        )
        .unwrap();
        let rep = apply_critic_patches(&ops, None, Some(&mut tl), None, Some(&vault));
        assert_eq!(rep.applied, 1);
        assert_eq!(rep.skipped, 1);
        assert!(tl.nodes[0].needs_refill);
        assert!(tl.nodes[0].refill_reason.contains("burned subtitle"));
        assert_eq!(rep.missing_beats, vec![1]);
        // Delta clamped to +160ms: 100 + 160 = 260
        assert_eq!(tl.nodes[1].best_in_offset_ms, 260);
    }

    #[test]
    fn cognitive_dropoff_flags_long_monotonous_stretch() {
        let tl = SolvedTimeline {
            nodes: (1..=7)
                .map(|i| SolvedNode {
                    node: StoryNode {
                        id: i,
                        start_ms: (i as u64 - 1) * 4000,
                        end_ms: i as u64 * 4000,
                        tier: BeatTier::Broll,
                        narration: format!("Beat {i}"),
                        ..Default::default()
                    },
                    chosen_atom_id: Some(format!("a{i}")),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let vault = VaultStore::default();
        let zones = detect_cognitive_dropoffs(&tl, &vault);
        assert!(!zones.is_empty());
        assert!(zones.iter().any(|z| z.risk_reason.contains("uninterrupted") || z.risk_reason.contains("Monotonous")));
    }

    #[test]
    fn critic_does_not_flag_cleanly_cropped_sub_or_pip() {
        let mut a = MediaAtom {
            atom_id: "safe_nasa".into(),
            source_id: "nasa_1".into(),
            uri: "nasa.mp4".into(),
            kind: "video".into(),
            start_ms: 0,
            end_ms: 5000,
            width: 1920,
            height: 1080,
            clean: true,
            luma: 0.45,
            embedding: vec![1.0, 0.0],
            has_burned_subs: true,
            has_corner_bug: true,
            crop_zoom: 1.48,
            crop_offset_y: -0.22,
            overlay_cropped_out: true,
            ..Default::default()
        };
        let sn = SolvedNode {
            node: StoryNode {
                id: 1,
                start_ms: 0,
                end_ms: 4000,
                tier: BeatTier::Broll,
                ..Default::default()
            },
            chosen_atom_id: Some("safe_nasa".into()),
            ..Default::default()
        };
        let mut issues = Vec::new();
        let (_, clean_cropped) = compute_entity_and_cleanliness(&sn, Some(&a), 0.14, &mut issues);
        assert!(issues.is_empty(), "Cleanly safe-cropped clip should emit no overlay issues, got {issues:?}");
        assert!(clean_cropped >= 9.9, "Expected full cleanliness score, got {clean_cropped}");

        a.overlay_cropped_out = false;
        a.crop_zoom = 1.0;
        let mut uncropped_issues = Vec::new();
        let (_, clean_uncropped) = compute_entity_and_cleanliness(&sn, Some(&a), 0.14, &mut uncropped_issues);
        assert!(uncropped_issues.contains(&"burned_in_subtitles".to_string()));
        assert!(clean_uncropped < clean_cropped);
    }
}

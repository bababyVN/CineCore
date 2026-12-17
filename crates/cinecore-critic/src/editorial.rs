//! Preflight uses typed project data only. No decoders, model calls, files or network.
use cinecore_audio::VoicePlan;
use cinecore_ir::{
    BeatTier, DirectorBlueprint, MatchWindow, MediaAtom, ShotDirection, ShotRole, ShotSize,
    SolvedNode, SolvedTimeline, VaultStore,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Serialize)]
pub struct EditorialPlan {
    pub version: u8,
    pub project: String,
    pub stage: &'static str,
    pub status: &'static str,
    pub scope: &'static str,
    pub blocking_issues: Vec<String>,
    pub blocked_beats: Vec<usize>,
    pub review_beats: Vec<usize>,
    pub duration_ms: u64,
    pub premixed: bool,
    pub recording: Option<VoicePlan>,
    pub beats: Vec<BeatPlan>,
}

#[derive(Debug, Serialize)]
pub struct BeatPlan {
    pub id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub role: ShotRole,
    pub narration: String,
    pub visual_request: String,
    pub direction: ShotDirection,
    pub required_characters: Vec<String>,
    pub audio_priority: &'static str,
    pub word_clock: &'static str,
    pub action_at_ms: Option<u64>,
    pub spoken_at_ms: Option<u64>,
    pub protect_picture: bool,
    pub eligible_takes: Option<usize>,
    pub chosen: Option<String>,
    pub source_in_us: Option<u64>,
    pub source_out_us: Option<u64>,
    pub speed: Option<f64>,
    pub evidence: &'static str,
    pub similarity: Option<f64>,
    pub window: Option<MatchWindow>,
    pub blockers: Vec<String>,
    pub review: Vec<String>,
    pub reading: Option<cinecore_ir::Reading>,
    pub cause_id:Option<usize>,
    pub inferred_cause:bool,
    pub continuity:Option<cinecore_ir::Continuity>,
}

impl EditorialPlan {
    pub fn before_selection(
        bp: &DirectorBlueprint,
        vault: Option<&VaultStore>,
        source_ms: Option<u64>,
    ) -> Self {
        let tl = SolvedTimeline {
            project_name: bp.project_name.clone(),
            voice_path: bp.voice_path.clone(),
            bgm_path: bp.bgm_path.clone(),
            bgm_by_mood: bp.bgm_by_mood.clone(),
            premixed: bp.premixed,
            timeline_mode: bp.timeline_mode,
            music_structure: bp.music_structure.clone(),
            nodes: bp
                .nodes
                .iter()
                .map(|n| SolvedNode {
                    node: n.clone(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        Self::inspect(&tl, vault, source_ms, false)
    }

    pub fn selected(tl: &SolvedTimeline, vault: &VaultStore, source_ms: Option<u64>) -> Self {
        Self::inspect(tl, Some(vault), source_ms, true)
    }

    pub fn blocked(&self) -> bool {
        !self.blocking_issues.is_empty() || !self.blocked_beats.is_empty()
    }

    fn inspect(
        tl: &SolvedTimeline,
        vault: Option<&VaultStore>,
        source_ms: Option<u64>,
        selected: bool,
    ) -> Self {
        let mut plan=Self{
            version:1,project:tl.project_name.clone(), stage:if selected{"selection"}else{"script"},
            status:"pending",scope:"Metadata only. Similarity ranks candidates and cannot certify a fact, identity, performance or final mix.",
            blocking_issues:vec![],blocked_beats:vec![],review_beats:vec![],duration_ms:0,premixed:tl.premixed,
            recording:None,beats:Vec::with_capacity(tl.nodes.len())};
        if tl.nodes.is_empty() {
            plan.blocking_issues.push("empty_timeline".into());
        }
        let voice = !tl.voice_path.trim().is_empty() || source_ms.is_some();
        if tl.premixed
            && (!voice
                || !tl.bgm_path.trim().is_empty()
                || !tl.bgm_by_mood.is_empty()
                || tl.music_structure.is_some()
                || tl.nodes.iter().any(|s| s.node.tier == BeatTier::Quote))
        {
            plan.blocking_issues
                .push("premixed_requires_single_program_track".into());
        }
        if let Some(ms) = source_ms {
            match VoicePlan::resolve(tl, ms) {
                Ok(track) => plan.recording = Some(track),
                Err(e) => plan.blocking_issues.push(format!("recording_clock: {e}")),
            }
        }
        let mut atoms = HashMap::new();
        for a in vault.into_iter().flat_map(|v| v.atoms.iter()) {
            if atoms.insert(a.atom_id.as_str(), a).is_some() {
                plan.blocking_issues
                    .push(format!("duplicate_take: {}", a.atom_id));
            }
        }
        let mut beat_ids = HashSet::new();
        let mut used: Vec<(&SolvedNode, &MediaAtom)> = vec![];
        let mut run = (ShotSize::Unknown, 0usize, 0u64);
        for sn in &tl.nodes {
            let n = &sn.node;
            let clock = if n.words.is_empty() {
                "absent"
            } else if n.word_clock_current() {
                "measured"
            } else {
                "stale"
            };
            let action_at_ms = n
                .action_ms()
                .ok()
                .flatten()
                .map(|ms| n.start_ms.saturating_add(ms));
            let spoken_at_ms = n
                .direction
                .sync
                .as_ref()
                .and_then(|s| n.phrase_ms(&s.phrase, s.occurrence))
                .map(|ms| n.start_ms.saturating_add(ms));
            let mut b = BeatPlan {
                id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                role: n.shot_role(),
                narration: n.narration.clone(),
                visual_request: n.effective_cue(),
                direction: n.direction.clone(),
                required_characters: n.required_characters.clone(),
                audio_priority: if tl.premixed {
                    "program_mix"
                } else if n.tier == BeatTier::Quote {
                    "source_dialogue"
                } else if n.is_breather || n.shot_role() == ShotRole::Pause {
                    "pause"
                } else if voice {
                    "narration"
                } else {
                    "unassigned"
                },
                word_clock: clock,
                action_at_ms,
                spoken_at_ms,
                protect_picture: n.reserves_picture(),
                eligible_takes: None,
                chosen: sn.chosen_atom_id.clone(),
                source_in_us: None,
                source_out_us: None,
                speed: None,
                evidence: "none",
                similarity: sn.chosen_similarity(),
                window: sn.chosen_candidate().and_then(|p| p.window.clone()),
                blockers: vec![],
                review: vec![],reading:None,cause_id:None,inferred_cause:false,continuity:None,
            };
            if !beat_ids.insert(n.id) {
                b.blockers.push("duplicate_beat_id".into());
            }
            if n.start_ms != plan.duration_ms || n.end_ms <= n.start_ms {
                b.blockers.push(format!(
                    "picture_clock: expected start {}ms",
                    plan.duration_ms
                ));
            }
            if n.pre_pause_ms.saturating_add(n.post_pause_ms) > n.duration_ms() {
                b.blockers.push("pause_exceeds_beat".into());
            }
            plan.duration_ms = n.end_ms;
            if let Err(e) = n.validate_direction() {
                b.blockers.push(format!("direction: {e}"));
            }
            if clock == "stale" {
                b.review.push("word_times_disagree_with_script".into());
            }
            if !voice
                && !n.narration.trim().is_empty()
                && n.tier != BeatTier::Quote
                && !n.is_breather
            {
                b.review.push("narration_track_unassigned".into());
            }
            if n.shot_role() == ShotRole::Evidence && !n.explicit_evidence() {
                b.review
                    .push("evidence_needs_sighting_or_source_review".into());
            }
            if n.shot_role() == ShotRole::Action && n.direction.sync.is_none() {
                b.review.push("action_has_no_spoken_anchor".into());
            }
            if n.channel.eq_ignore_ascii_case("gfx")
                && n.gfx_html_path.trim().is_empty()
                && n.overlay_elements.is_empty()
            {
                b.review.push("graphic_content_unconfirmed".into());
            }
            if !selected {
                if let Some(v) = vault.filter(|_| b.blockers.is_empty()) {
                    let eligible = v
                        .atoms
                        .iter()
                        .filter(|a| {
                            if n.pinned_atom_id.as_ref().is_some_and(|id| id != &a.atom_id) {
                                return false;
                            }
                            n.accepts_take(a)
                                && n.cast_matches(a)
                                && !n.spoken_conflict(a)
                                && (n.pinned_atom_id.is_some()
                                    || a.is_photo()
                                    || a.duration_ms() >= (n.duration_ms() * 3).div_ceil(4))
                                && sn.playback(a, None).is_ok()
                        })
                        .count();
                    b.eligible_takes = Some(eligible);
                    if eligible == 0 {
                        b.blockers.push("no_take_meets_direction".into());
                    }
                }
            } else if let Some(a) = sn
                .chosen_atom_id
                .as_deref()
                .and_then(|key| atoms.get(key).copied())
            {
                if a.tags.iter().any(|v| v == "internet_unverified") {
                    b.review
                        .push("verify_source_identity_date_and_rights".into());
                }
                if n.pinned_atom_id
                    .as_ref()
                    .is_some_and(|pin| pin != &a.atom_id)
                {
                    b.blockers.push("broken_lock".into());
                }
                if !n.cast_matches(a) {
                    b.blockers.push("required_cast_missing".into());
                }
                if !n.accepts_take(a) {
                    b.blockers.push("take_constraint_conflict".into());
                }
                if n.spoken_conflict(a)
                    || (voice && n.tier != BeatTier::Quote && a.has_lip_flap)
                    || a.audio_tags
                        .iter()
                        .any(|k| k == "speech_without_detected_face")
                {
                    b.review.push("check_visible_speech".into());
                }
                if n.tier == BeatTier::Quote
                    && !matches!(
                        n.dialogue_window(a, sn.best_in_offset_ms),
                        Ok((
                            _,
                            cinecore_ir::DialogueEvidence::TimedLine
                                | cinecore_ir::DialogueEvidence::AuthoredSource
                        ))
                    )
                {
                    b.review.push("source_dialogue_unverified".into());
                }
                if let Some((prev, _)) = used.iter().find(|(p, x)| sn.shares_source_time(a, p, x)) {
                    b.review
                        .push(format!("source_reused_from_beat: {}", prev.node.id));
                }
                used.push((sn, a));
                if a.shot_size != ShotSize::Unknown && a.shot_size == run.0 && !n.is_section_start {
                    run.1 += 1;
                    run.2 = run.2.saturating_add(n.duration_ms());
                    if run.1 >= 3 && run.2 >= 12000 {
                        b.review.push("repeated_framing_over_12s".into());
                    }
                } else {
                    run = (a.shot_size, 1, n.duration_ms());
                }
                match sn.playback(a, None) {
                    Err(e) => b.blockers.push(format!("unusable_window: {e}")),
                    Ok(p) => {
                        b.source_in_us = Some(p.start_us);
                        b.source_out_us = Some(p.start_us.saturating_add(p.duration_us));
                        b.speed = Some(p.speed);
                        if !a.is_photo(){
                            let start=(p.start_us/1000).saturating_sub(a.start_ms);
                            let reading=n.read_range(a,start,start.saturating_add(p.duration_us.div_ceil(1000)));
                            if reading.tone_conflict{b.review.push("check_emotional_contrast".into());}
                            if let Some(change)=&reading.performance {
                                if change.short_hold {b.review.push("check_short_reaction_hold".into());}
                                if change.speech_overlap {b.review.push("check_speaking_reaction".into());}
                            }
                            b.reading=Some(reading);
                        }
                        if n.tier==BeatTier::Quote{
                            let start=(p.start_us/1000).saturating_sub(a.start_ms);
                            let length=p.duration_us.div_ceil(1000);
                            let sound=a.sound_window(start,start.saturating_add(length));
                            if a.silent_line(start,start.saturating_add(length)){b.blockers.push("silent_timed_dialogue".into());}
                            if sound.measured_ms<length {b.review.push("quote_audio_incomplete".into());}
                            else if sound.quiet_ms==length {b.blockers.push("quote_audio_silent".into());}
                            if sound.clipped_ms>0 {b.review.push("quote_possible_clipping".into());}
                        }
                        if p.fitted {
                            b.review.push("adjusted_playback".into());
                        }
                        if let Some(w) = &b.window {
                            if w.offset_ms != sn.best_in_offset_ms
                                || (p.duration_us / 1000).abs_diff(w.source_length_ms) > 1
                            {
                                b.review.push("selection_range_changed".into());
                                b.similarity = None;
                            } else if w.consecutive_matches < 2 {
                                b.review.push("single_sample_only".into());
                            }
                        }
                        b.evidence = if n.tier == BeatTier::Quote {
                            match n.dialogue_window(a, sn.best_in_offset_ms) {
                                Ok((_, cinecore_ir::DialogueEvidence::TimedLine)) => {
                                    "timed_dialogue"
                                }
                                Ok((_, cinecore_ir::DialogueEvidence::AuthoredSource)) => {
                                    "authored_dialogue"
                                }
                                Ok((_, cinecore_ir::DialogueEvidence::WholeTake)) => {
                                    "whole_take_transcript"
                                }
                                _ => "unverified_dialogue",
                            }
                        } else if n.direction.sync.is_some() {
                            "timed_observation"
                        } else if n.explicit_evidence() {
                            "observation"
                        } else if b.similarity.is_none() {
                            "unmeasured"
                        } else if b.window.is_some() {
                            "sampled_range"
                        } else {
                            "whole_take"
                        };
                    }
                }
                if !a.is_photo() && !n.channel.eq_ignore_ascii_case("gfx") && !n.explicit_evidence() {
                    if b.window.is_none() && a.duration_ms()>n.duration_ms().saturating_add(100){
                        b.review.push("no_visual_evidence_for_actual_trim".into());
                    }
                    if n.has_requested_dialogue() && (b.similarity.is_none_or(|v|v<n.similarity_floor()) || b.window.is_none()){
                        b.review.push("dialogue_picture_not_confirmed".into());
                    }
                }
                if sn.needs_visual_review() {
                    b.review
                        .push(if sn.needs_refill && !sn.refill_reason.is_empty() {
                            sn.refill_reason.clone()
                        } else if b.similarity.is_none() {
                            "unmeasured_choice".into()
                        } else {
                            "weak_picture_match".into()
                        });
                }
            } else {
                b.blockers.push("missing_selected_take".into());
                if !sn.refill_reason.is_empty() {
                    b.blockers.push(sn.refill_reason.clone());
                }
            }
            if !b.blockers.is_empty() {
                plan.blocked_beats.push(n.id);
            }
            if !b.review.is_empty() {
                plan.review_beats.push(n.id);
            }
            plan.beats.push(b);
        }
        crate::sequence::links(tl,&atoms,&mut plan,selected);
        if selected {crate::sequence::audit(tl,&atoms,&mut plan);}
        plan.status = if plan.blocked() {
            "blocked"
        } else if !plan.review_beats.is_empty() {
            "needs_review"
        } else if selected {
            "ready_for_edit"
        } else {
            "ready_for_selection"
        };
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{ActionSync, ObservationSource, StoryNode, VisualObservation, WordTiming};

    fn script() -> DirectorBlueprint {
        DirectorBlueprint {
            voice_path: "narration".into(),
            nodes: vec![StoryNode {
                id: 12,
                end_ms: 2400,
                narration: "Đóng cửa".into(),
                words: vec![
                    WordTiming {
                        word: "Đóng".into(),
                        start_ms: 500,
                        end_ms: 900,
                    },
                    WordTiming {
                        word: "cửa".into(),
                        start_ms: 980,
                        end_ms: 1230,
                    },
                ],
                direction: ShotDirection {
                    sync: Some(ActionSync {
                        phrase: "đóng".into(),
                        event: "closing".into(),
                        lead_ms: 80,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    fn catalog() -> VaultStore {
        VaultStore {
            atoms: vec![MediaAtom {
                atom_id: "A".into(),
                clean: true,
                start_ms: 1200,
                end_ms: 6500,
                observations: vec![VisualObservation {
                    label: "closing".into(),
                    at_ms: Some(1420),
                    source: ObservationSource::Editor,
                    confidence: None,
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    #[test]
    fn editorial_trim_requires_local_evidence_even_with_high_pooled_score(){
        let mut n=script().nodes.remove(0);
        n.direction=Default::default();
        let mut v=catalog();
        v.atoms[0].kind="video".into();
        let tl=SolvedTimeline{nodes:vec![SolvedNode{node:n,chosen_atom_id:Some("A".into()),
            top_candidates:vec![cinecore_ir::CandidatePick{atom_id:"A".into(),window:None,
                visual_similarity:Some(0.95),score:12.,reason:String::new()}],..Default::default()}],..Default::default()};
        let plan=EditorialPlan::selected(&tl,&v,Some(2400));
        assert!(plan.beats[0].review.iter().any(|s|s=="no_visual_evidence_for_actual_trim"));
    }
    #[test]
    fn editorial_plan_distinguishes_action_time_from_physical_source_time() {
        let bp = script();
        let v = catalog();
        let before = EditorialPlan::before_selection(&bp, Some(&v), Some(2400));
        assert_eq!(before.status, "ready_for_selection");
        assert_eq!(before.beats[0].eligible_takes, Some(1));
        let tl = SolvedTimeline {
            voice_path: "recording".into(),
            nodes: vec![SolvedNode {
                node: bp.nodes[0].clone(),
                chosen_atom_id: Some("A".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let plan = EditorialPlan::selected(&tl, &v, Some(2400));
        let b = &plan.beats[0];
        assert_eq!(plan.status, "ready_for_edit");
        assert_eq!(b.spoken_at_ms, Some(500));
        assert_eq!(b.action_at_ms, Some(420));
        assert_eq!(b.source_in_us, Some(2_200_000));
        assert_eq!(b.source_out_us, Some(4_600_000));
        assert_eq!(b.evidence, "timed_observation");
        assert!(b.similarity.is_none());
    }

    #[test]
    fn editorial_plan_blocks_missing_words_evidence_and_recording_overrun() {
        let mut bp = script();
        let mut vault = catalog();
        vault.atoms[0].observations.clear();
        let none = EditorialPlan::before_selection(&bp, Some(&vault), Some(2400));
        assert_eq!(none.blocked_beats, [12]);
        assert_eq!(none.beats[0].eligible_takes, Some(0));
        bp.nodes[0].words.clear();
        let missing = EditorialPlan::before_selection(&bp, None, Some(3200));
        assert!(missing.blocked());
        assert!(missing.blocking_issues[0].contains("recording_clock"));
        assert!(missing.beats[0].blockers[0].contains("phrase"));
        assert!(missing.beats[0].action_at_ms.is_none());
    }
}

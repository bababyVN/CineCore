//! JSON-only regressions. No source path in the fixture exists or is opened.
use cinecore_ir::{
    AudioSpan, BeatTier, CartridgeSpec, DialogueSpan, DirectorBlueprint, ShotRole, VaultStore,
};
use cinecore_studio::*;
use serde_json::json;

fn inputs() -> (StudioBrief, DirectorBlueprint, VaultStore, CartridgeSpec) {
    let b = serde_json::from_str(include_str!("../../../examples/studio/studio.json")).unwrap();
    let bp = serde_json::from_str(include_str!("../../../examples/studio/blueprint.json")).unwrap();
    let v = serde_json::from_str(include_str!("../../../examples/studio/vault.json")).unwrap();
    (
        b,
        bp,
        v,
        serde_json::from_value(json!({"name":"test"})).unwrap(),
    )
}
#[test]
fn anchored_edit_uses_source_origin_and_word_clock() {
    let (b, bp, v, style) = inputs();
    let r = plan(&b, &bp, &v, &style).unwrap();
    assert_eq!(r.report.status, Status::Pass);
    let first = r.report.decisions[0].selected.as_ref().unwrap();
    assert_eq!(first.atom, "key");
    assert_eq!(
        (first.source_in_us, first.source_out_us),
        (48_580_000, 51_180_000)
    );
    assert_eq!(r.report.edits[0].action_ms, Some(1220));
    let second = r.report.decisions[1].selected.as_ref().unwrap();
    assert_eq!(second.source_in_us, 52_800_000);
    assert!(second.performance.as_ref().unwrap().contains("downcast"));
    assert_eq!(
        r.report.decisions[2].graphic.as_ref().unwrap()["template"],
        "stat_bar"
    );
    assert_eq!(r.report.alternatives.len(), 4);
    assert_eq!(
        r.report.revision,
        plan(&b, &bp, &v, &style).unwrap().report.revision
    );
}
#[test]
fn rights_hold_survives_lock_and_other_chapters_continue() {
    let (mut b, mut bp, v, s) = inputs();
    bp.nodes[0].pinned_atom_id = Some("key".into());
    b.sources.get_mut("story").unwrap().rights.status = RightsStatus::Unknown;
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(r.report.status, Status::Block);
    assert_eq!(r.report.blocked, vec![14, 6]);
    assert!(r.timeline.nodes[0].chosen_atom_id.is_none());
    assert!(r.report.decisions[0]
        .pending
        .iter()
        .any(|x| x.issues.contains(&"rights_pending".into())));
    assert!(r.report.decisions[2].graphic.is_some());
    let rights = &mut b.sources.get_mut("story").unwrap().rights;
    rights.status = RightsStatus::Approved;
    rights.reviewer = "bot".into();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
    b.sources.get_mut("story").unwrap().rights.reviewer = "user".into();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    b.sources.get_mut("story").unwrap().rights.status = RightsStatus::Denied;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.decisions[0]
        .pending
        .is_empty());
}
#[test]
fn captions_transcripts_and_embeddings_never_certify_action() {
    let (b, bp, mut v, s) = inputs();
    v.atoms[1].observations.clear();
    v.atoms[1].scene_card = v.atoms[0].scene_card.clone();
    v.atoms[1].embedding = vec![1., 0.];
    v.atoms[1].transcript = bp.nodes[0].narration.clone();
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert!(r.report.blocked.contains(&14));
    assert!(r.report.blocked.contains(&6));
    assert!(r
        .report
        .discovery
        .iter()
        .any(|q| q.beat == 14 && q.kind == "video"));
}
#[test]
fn source_time_or_scope_mismatch_invalidates_witness() {
    let (mut b, bp, mut v, s) = inputs();
    b.observations[0].start_ms += 1500;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&6));
    b.observations[0].start_ms -= 1500;
    v.atoms[2].source_origin_ms += 1500;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&6));
    v.atoms[2].source_origin_ms -= 1500;
    v.atoms[2].uri = "other.mp4".into();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&6));
}
#[test]
fn profile_changes_bind_to_sentence_and_chapter_after_retiming() {
    let (mut b, mut bp, v, s) = inputs();
    b.changes.insert(
        0,
        Change {
            genre: "comedy".into(),
            beat: Some(6),
            chapter: None,
        },
    );
    bp.nodes[1].end_ms += 300;
    bp.nodes[2].start_ms += 300;
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(r.report.decisions[1].genre, "comedy");
    assert_eq!(r.report.decisions[2].genre, "science");
    assert_eq!(r.report.edits[2].at_ms, 5500);
    assert_eq!(r.report.edits[2].dissolve_ms, 0);
    b.changes[0].beat = Some(81);
    assert!(plan(&b, &bp, &v, &s).is_err());
    b.changes[0].beat = Some(999);
    assert!(plan(&b, &bp, &v, &s).is_err());
}
#[test]
fn user_genre_rules_are_executable_and_validated() {
    let (mut b, bp, v, s) = inputs();
    assert_eq!(profiles().len(), 10);
    b.genre = "local_short".into();
    let mut profile = profiles()["film_analysis"].clone();
    profile.music_gain = 0.;
    profile.pacing_ms = [600, 1800];
    b.profiles.insert(b.genre.clone(), profile);
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(r.report.status, Status::Review);
    assert!(r
        .report
        .score
        .cues
        .iter()
        .all(|c| c.beat == 81 || c.track != "A2"));
    b.profiles.get_mut(&b.genre).unwrap().music_gain = 2.;
    assert!(plan(&b, &bp, &v, &s).is_err());
}
#[test]
fn local_feedback_is_project_bound_and_cannot_erase_evidence() {
    let (mut b, bp, v, s) = inputs();
    b.feedback.push(Feedback {
        project_id: "foreign".into(),
        beat: 14,
        sentence: bp.nodes[0].narration.clone(),
        atom: "key".into(),
        decision: Decision::Reject,
        by: Reviewer::User,
        reason: "Wrong table".into(),
    });
    assert!(plan(&b, &bp, &v, &s).is_err());
    b.feedback[0].project_id = b.project_id.clone();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&14));
    b.feedback[0].atom = "headline-only".into();
    b.feedback[0].decision = Decision::Lock;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&14));
    b.feedback[0].sentence = "Other".into();
    assert!(plan(&b, &bp, &v, &s).is_err());
}
#[test]
fn different_units_can_agree_but_wrong_values_and_cycles_block() {
    let (mut b, bp, v, s) = inputs();
    let c = b.claims.get_mut("weight").unwrap();
    c.citations[0].measurement.as_mut().unwrap().value = 2001.;
    assert!(inspect_claims(&b)["weight"]
        .issues
        .contains(&"source_value_or_unit_conflict".into()));
    let c = b.claims.get_mut("weight").unwrap();
    c.citations[0].measurement.as_mut().unwrap().value = 2000.;
    c.causes = vec!["weight".into()];
    assert!(inspect_claims(&b)["weight"]
        .issues
        .contains(&"cyclic_cause".into()));
    let c = b.claims.get_mut("weight").unwrap();
    c.causes.clear();
    c.citations[0].verdict = Verdict::Contradicts;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
}
#[test]
fn syndicated_evidence_counts_once() {
    let (mut b, bp, v, s) = inputs();
    let c = b.claims.get_mut("weight").unwrap();
    let mut copy = c.citations[0].clone();
    copy.url = "https://other.example.invalid/page".into();
    copy.original_publisher = copy.publisher.clone();
    copy.publisher = "Other".into();
    c.citations.push(copy);
    b.changes[0].genre = "investigation".into();
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(r.report.claims["weight"].independent, 1);
    assert!(r.report.blocked.contains(&81));
    b.claims.get_mut("weight").unwrap().citations[1]
        .original_publisher
        .clear();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
}
#[test]
fn no_unsourced_quotes_or_unverified_fallback() {
    let (mut b, bp, v, s) = inputs();
    b.beats[2].graphic = None;
    b.beats[2].allow_cited_card = true;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
    b.claims.get_mut("weight").unwrap().citations[0].reproduction =
        Some(b.sources["story"].rights.clone());
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(
        r.report.decisions[2].graphic.as_ref().unwrap()["data"]["quote"],
        "Mẫu thử nặng 2000 g."
    );
    b.no_graphics = true;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
}
#[test]
fn silence_download_rights_and_onsets_survive_selection() {
    let (mut b, bp, v, s) = inputs();
    let r = plan(&b, &bp, &v, &s).unwrap();
    let cues = &r.report.score.cues;
    assert_eq!(
        cues.iter().find(|c| c.track == "A4").unwrap().start_ms,
        1185
    );
    assert!(cues.iter().all(|c| c.beat != 6));
    assert!(cues
        .iter()
        .all(|c| c.start_ms + c.duration_ms <= 6500 || c.start_ms >= 7000));
    b.effects[0].source.rights = Rights::default();
    b.music[0].source.rights = Rights::default();
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert!(r.report.score.cues.is_empty());
    assert_eq!(r.report.score.alternatives.len(), 2);
    assert!(r
        .report
        .score
        .alternatives
        .iter()
        .all(|x| x.issue.is_some()));
}
#[test]
fn no_keyword_foley_or_vocals_behind_speech() {
    let (mut b, bp, v, s) = inputs();
    b.music[0].instrumental = false;
    b.effects[0].event = "key".into();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.score.cues.is_empty());
}
#[test]
fn broken_voice_clock_and_identity_block_before_emotion() {
    let (mut b, mut bp, v, s) = inputs();
    bp.nodes[0].words[1].word = "khác".into();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&14));
    bp.nodes[0].words[1].word = "khóa".into();
    let profile = b.voice.as_mut().unwrap();
    profile.synthetic = true;
    profile.authorized = true;
    profile.speaker = "Actor".into();
    profile.accent = "North".into();
    profile.checks = bp
        .nodes
        .iter()
        .map(|n| TakeCheck {
            beat: n.id,
            transcript: n.narration.clone(),
            speaker: "Actor".into(),
            accent: "North".into(),
            identity: 0.93,
            pronunciation_confirmed: true,
            emotion: 1.,
            start_ms: n.start_ms,
            end_ms: n.end_ms,
        })
        .collect();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    b.voice.as_mut().unwrap().checks[0].accent = "South".into();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&14));
}
#[test]
fn quoting_requires_complete_transcript_and_measured_sound() {
    let (mut b, mut bp, mut v, s) = inputs();
    b.voice = None;
    bp.voice_path.clear();
    b.changes.clear();
    bp.nodes.truncate(1);
    b.beats.truncate(1);
    b.observations.clear();
    let n = &mut bp.nodes[0];
    n.tier = BeatTier::Quote;
    n.direction.sync = None;
    n.direction.role = ShotRole::Dialogue;
    let take = &mut v.atoms[1];
    take.dialogue_spans = vec![DialogueSpan {
        text: n.narration.clone(),
        start_ms: 400,
        end_ms: 1930,
        partial: false,
    }];
    take.audio_spans = vec![AudioSpan {
        start_ms: 0,
        end_ms: 4300,
        rms_db: -17.,
        clipped_fraction: 0.,
        tags: vec!["dialogue_active".into()],
    }];
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    v.atoms[1].audio_spans[0].rms_db = -80.;
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
    v.atoms[1].audio_spans[0].rms_db = -17.;
    v.atoms[1].dialogue_spans[0].partial = true;
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
}
#[test]
fn story_order_cannot_be_reversed_by_an_attractive_cut() {
    let (mut b, bp, mut v, s) = inputs();
    v.atoms[2].start_ms = 0;
    v.atoms[2].end_ms = 3000;
    b.observations[0].start_ms = 45000;
    b.observations[0].end_ms = 48000;
    b.observations[0].cause_confirmed = true;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&6));
}
#[test]
fn metadata_search_is_bounded_and_fair() {
    let (mut b, bp, mut v, s) = inputs();
    v.atoms.clear();
    b.max_queries = 2;
    b.beats[0].queries = vec!["Chìa khóa".into(), "Chìa khóa".into(), "Key".into()];
    let r = plan(&b, &bp, &v, &s).unwrap();
    let searches = hunt_queries(&r.report.discovery);
    assert_eq!(searches.len(), 2);
    assert_eq!(searches[0].query, "Chìa khóa");
    assert_eq!(searches[1].beat_ids, vec![6]);
}

#[test]
fn citations_bind_to_this_sentence_and_paraphrases_expire() {
    let (mut b, bp, v, s) = inputs();
    let key = "weight";
    let revised = "Một thiết bị khác nặng 2 kg.";
    b.claims.get_mut(key).unwrap().text = revised.into();
    let bad = plan(&b, &bp, &v, &s).unwrap();
    assert!(bad.report.decisions[2]
        .issues
        .contains(&"confirm_claim_in_sentence:weight".into()));
    let sentence = b.beats[2].sentence.clone();
    b.beats[2].claim_bindings.insert(
        key.into(),
        ClaimBinding {
            sentence,
            claim_text: revised.into(),
            by: Reviewer::Agent,
            reason: "Reviewed context".into(),
        },
    );
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    b.claims.get_mut(key).unwrap().text.push_str(" Hôm qua.");
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
}

#[test]
fn cause_requires_a_cited_connection_not_just_two_supported_facts() {
    let (mut b, bp, v, s) = inputs();
    let mut prior = b.claims["weight"].clone();
    prior.measurement = None;
    prior.citations[0].measurement = None;
    prior.text = "Bổ sung vật liệu".into();
    prior.citations[0].excerpt = prior.text.clone();
    b.claims.insert("added".into(), prior);
    b.claims
        .get_mut("weight")
        .unwrap()
        .causes
        .push("added".into());
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
    let proof = &mut b.claims.get_mut("weight").unwrap().citations[0];
    proof.excerpt = "Việc bổ sung vật liệu khiến mẫu thử nặng 2000 g.".into();
    proof.supports_causes.push("added".into());
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    b.claims
        .get_mut("added")
        .unwrap()
        .causes
        .push("weight".into());
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
}

#[test]
fn soundtrack_uses_only_approved_changes_and_respects_a_lock() {
    let (mut b, mut bp, v, s) = inputs();
    let mut second = b.music[0].clone();
    second.source.uri = "piano.wav".into();
    second.map.path = "piano.wav".into();
    second.map.mood = "curious".into();
    second.map.duration_ms = 4000;
    second.map.energy_curve = vec![0.46; 4];
    second.map.energy_phases[0].end_ms = 4000;
    second.map.downbeats_ms.clear();
    second.map.hard_stops.clear();
    b.music.push(second);
    b.beats[2].music_moods = vec!["curious".into()];
    let r = plan(&b, &bp, &v, &s).unwrap();
    let t = r
        .report
        .score
        .cues
        .iter()
        .find(|q| q.beat == 81 && q.track == "A2")
        .unwrap();
    assert_eq!(
        (&t.path[..], t.source_ms, t.start_ms, t.duration_ms),
        ("piano.wav", 0, 5200, 4000)
    );
    bp.bgm_path = "media/score.wav".into();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
    b.beats[2].music_moods.clear();
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Pass);
    bp.music_structure = Some(b.music[1].map.clone());
    assert_eq!(plan(&b, &bp, &v, &s).unwrap().report.status, Status::Block);
}

#[test]
fn effects_cannot_collide_with_words_even_if_the_onset_is_before_speech() {
    let (mut b, bp, v, s) = inputs();
    b.effects[0].peak_db = -1.;
    let r = plan(&b, &bp, &v, &s).unwrap();
    assert!(r.report.score.cues.iter().all(|c| c.track != "A4"));
    b.effects[0].peak_db = -5.;
    b.effects[0].duration_ms = 1050;
    assert!(plan(&b, &bp, &v, &s)
        .unwrap()
        .report
        .score
        .cues
        .iter()
        .all(|c| c.track != "A4"));
}

#[test]
fn contradictory_metadata_is_rejected_before_ranking() {
    let (mut b, bp, v, s) = inputs();
    let mut alias = b.sources["story"].clone();
    alias.rights.status = RightsStatus::Denied;
    b.sources.insert("duplicate".into(), alias);
    assert!(plan(&b, &bp, &v, &s).is_err());
    b.sources.remove("duplicate");
    let f = Feedback {
        project_id: b.project_id.clone(),
        beat: 14,
        sentence: b.beats[0].sentence.clone(),
        atom: "key".into(),
        by: Reviewer::User,
        decision: Decision::Reject,
        reason: "Wrong scene".into(),
    };
    b.feedback = vec![
        f.clone(),
        Feedback {
            decision: Decision::Lock,
            ..f
        },
    ];
    assert!(plan(&b, &bp, &v, &s).is_err());
}

#[test]
fn graphic_fallback_cannot_override_film_or_location_locks() {
    let (b, mut bp, v, s) = inputs();
    bp.nodes[2].direction.role = ShotRole::Evidence;
    let plan_a = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(plan_a.report.status, Status::Pass);
    assert_eq!(plan_a.timeline.nodes[2].node.shot_role(), ShotRole::Graphic);
    assert!(plan_a.timeline.nodes[2].node.validate_direction().is_ok());
    bp.nodes[2].required_phase = Some("then".into());
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
    bp.nodes[2].required_phase = None;
    bp.nodes[2].media_mode = cinecore_ir::MediaMode::Film;
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&81));
}

#[test]
fn exact_timed_sighting_can_ground_a_plain_visual_request() {
    let (mut b, bp, mut v, s) = inputs();
    b.beats[1].required_performance.clear();
    b.observations.clear();
    v.atoms[2].observations.push(
        serde_json::from_value(json!({"label":"Lan khựng lại","at_ms":600,"source":"editor"}))
            .unwrap(),
    );
    let ok = plan(&b, &bp, &v, &s).unwrap();
    assert_eq!(ok.report.status, Status::Pass);
    v.atoms[2].observations[0].label = "Lan".into();
    assert!(plan(&b, &bp, &v, &s).unwrap().report.blocked.contains(&6));
}

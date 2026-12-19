use super::*;
use cinecore_ir::{MediaMode, Mood, ShotSize, SolvedNode, StoryNode};

#[test]
fn draft_names_preserve_existing_edits_and_stay_in_root() {
    let root = std::env::temp_dir().join(new_id());
    fs::create_dir(&root).unwrap();
    let (_, original) = reserve_draft(&root, "Cut").unwrap();
    fs::write(original.join("edit"), "keep").unwrap();
    assert_eq!(reserve_draft(&root, "Cut").unwrap().0, "Cut_v2");
    assert_eq!(fs::read_to_string(original.join("edit")).unwrap(), "keep");
    for bad in ["", ".", "..", "../x", "C:/test", r"..\dir"] {
        assert!(reserve_draft(&root, bad).is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn quote_beat_preserves_film_audio_while_broll_mutes() {
    let mut cart: CartridgeSpec = serde_json::from_str(r#"{"name":"t"}"#).unwrap();
    cart.quote_volume = 0.95;
    assert!((compute_v1_segment_volume(BeatTier::Quote, false, &cart) - 0.95).abs() < 1e-6);
    assert_eq!(compute_v1_segment_volume(BeatTier::Quote, true, &cart), 0.0);
    assert_eq!(
        compute_v1_segment_volume(BeatTier::Broll, false, &cart),
        0.0
    );
    assert_eq!(compute_v1_segment_volume(BeatTier::Hero, false, &cart), 0.0);
}

#[test]
fn export_writes_a3_a4_a5_and_music_drop_silence() {
    let base = std::env::temp_dir().join("cinecore_export_audio_v3_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let img = base.join("pic.jpg");
    let bgm = base.join("bgm.wav");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=320x180:d=1",
            "-frames:v",
            "1"
        ])
        .arg(&img)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=mono:d=12",
            "-c:a",
            "pcm_s16le"
        ])
        .arg(&bgm)
        .status()
        .unwrap()
        .success());

    let mk_atom = |id: &str, kind: &str, phase: &str| MediaAtom {
        atom_id: id.into(),
        source_id: id.into(),
        source_title: id.into(),
        uri: img.to_string_lossy().to_string(),
        kind: kind.into(),
        phase: phase.into(),
        start_ms: 0,
        end_ms: 3500,
        width: 1280,
        height: 720,
        luma: 0.5,
        motion_energy: 0.1,
        shot_size: ShotSize::MS,
        has_lip_flap: false,
        transcript: "".into(),
        action_caption: "".into(),
        phash: format!("{:016x}", id.len()),
        clean: true,
        tags: vec![],
        embedding: vec![1.0],
        thumb_path: "".into(),
        crop_zoom: 1.0,
        has_corner_bug: false,
        letterbox_ratio: 0.0,
        scene_id: "".into(),
        characters: vec![],
        dense_labels: vec![],
        virtual_url: None,
        scene_card: None,
        ..Default::default()
    };
    let mk_node = |id, start_ms, end_ms, narr: &str, tier, mood| StoryNode {
        id,
        start_ms,
        end_ms,
        narration: narr.into(),
        visual_cue: "".into(),
        tier,
        media_mode: MediaMode::Photo,
        mood,
        section_number: None,
        section_title: "".into(),
        is_hook: false,
        is_title_card: false,
        is_section_start: false,
        lower_third_label: "".into(),
        required_source_id: None,
        required_scope: None,
        required_phase: None,
        quote_keywords: vec![],
        required_scene_id: None,
        preferred_scene_ids: vec![],
        required_characters: vec![],
        dense_2fps_action: false,
        narrative_arc: None,
        ..Default::default()
    };

    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![
            mk_atom("v1", "video", "then"),
            mk_atom("p2", "photo", "now"),
            mk_atom("p3", "photo", "now"),
        ],
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "AudioV3Test".into(),
        video_title: "AudioV3Test".into(),
        cartridge_name: "top15_docu".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: bgm.to_string_lossy().to_string(),
        watermark_label: "CC".into(),
        nodes: vec![
            SolvedNode {
                node: mk_node(
                    1,
                    0,
                    3500,
                    "Calm opening years.",
                    BeatTier::Broll,
                    Mood::Nostalgic,
                ),
                chosen_atom_id: Some("v1".into()),
                top_candidates: vec![],
                ..Default::default()
            },
            SolvedNode {
                node: mk_node(
                    2,
                    3500,
                    7500,
                    "However the shocking truth changed everything.",
                    BeatTier::Hero,
                    Mood::Tense,
                ),
                chosen_atom_id: Some("p2".into()),
                top_candidates: vec![],
                ..Default::default()
            },
            SolvedNode {
                node: mk_node(
                    3,
                    7500,
                    11000,
                    "Today in 2026 look at this portrait.",
                    BeatTier::Broll,
                    Mood::Neutral,
                ),
                chosen_atom_id: Some("p3".into()),
                top_candidates: vec![],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let spec: CartridgeSpec =
        serde_json::from_str(r#"{"name":"top15_docu","bgm_volume":0.18}"#).unwrap();
    let res = export_capcut_v9(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("AudioDraft"),
        false,
        true,
    )
    .unwrap();
    assert_eq!(res.music_drops, 1);
    assert!(res.sfx_cues >= 2);

    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let tracks = dc["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 13);
    assert_eq!(tracks[7]["name"].as_str(), Some("A2_BackgroundMusic"));
    assert_eq!(tracks[8]["name"].as_str(), Some("A3_TransitionSFX"));
    assert_eq!(tracks[9]["name"].as_str(), Some("A4_ImpactAndRiserSFX"));
    assert_eq!(tracks[10]["name"].as_str(), Some("A5_AmbienceBed"));
    assert_eq!(tracks[11]["name"].as_str(), Some("V5_MotionGfxOverlay"));
    assert_eq!(tracks[12]["name"].as_str(), Some("T3_KineticCallouts"));

    let a2 = tracks[7]["segments"].as_array().unwrap();
    assert!(a2.iter().any(|s| s["volume"].as_f64() == Some(0.0)));
    assert!(!tracks[9]["segments"].as_array().unwrap().is_empty());
    assert!(!tracks[10]["segments"].as_array().unwrap().is_empty());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn export_writes_v5_t3_and_punch_ins() {
    use cinecore_gfx::{GfxStats, KineticCallout, NewspaperCardCue};
    let base = std::env::temp_dir().join("cinecore_export_gfx_v3_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let img = base.join("pic.jpg");
    let overlay = base.join("card.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=320x180:d=1",
            "-frames:v",
            "1"
        ])
        .arg(&img)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=640x360:d=2:r=30",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast"
        ])
        .arg(&overlay)
        .status()
        .unwrap()
        .success());

    let atom = MediaAtom {
        atom_id: "v1".into(),
        source_id: "v1".into(),
        source_title: "v1".into(),
        uri: img.to_string_lossy().to_string(),
        kind: "video".into(),
        phase: "then".into(),
        start_ms: 0,
        end_ms: 4000,
        width: 1280,
        height: 720,
        luma: 0.5,
        motion_energy: 0.1,
        shot_size: ShotSize::MS,
        has_lip_flap: false,
        transcript: "".into(),
        action_caption: "".into(),
        phash: "0".into(),
        clean: true,
        tags: vec![],
        embedding: vec![1.0],
        thumb_path: "".into(),
        crop_zoom: 1.0,
        has_corner_bug: false,
        letterbox_ratio: 0.0,
        scene_id: "".into(),
        characters: vec![],
        dense_labels: vec![],
        virtual_url: None,
        scene_card: None,
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "GfxExport".into(),
        video_title: "GfxExport".into(),
        cartridge_name: "docu".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        watermark_label: "CC".into(),
        nodes: vec![SolvedNode {
            node: StoryNode {
                id: 1,
                start_ms: 0,
                end_ms: 4000,
                narration: "$40 MILLION".into(),
                visual_cue: "".into(),
                tier: BeatTier::Hero,
                media_mode: MediaMode::Film,
                mood: Mood::Tense,
                section_number: None,
                section_title: "".into(),
                is_hook: false,
                is_title_card: false,
                is_section_start: false,
                lower_third_label: "".into(),
                required_source_id: None,
                required_scope: None,
                required_phase: None,
                quote_keywords: vec![],
                required_scene_id: None,
                preferred_scene_ids: vec![],
                required_characters: vec![],
                dense_2fps_action: false,
                narrative_arc: None,
                ..Default::default()
            },
            chosen_atom_id: Some("v1".into()),
            top_candidates: vec![],
            ..Default::default()
        }],
        ..Default::default()
    };
    let gfx = MotionGfxPlan {
        project_name: "GfxExport".into(),
        punch_ins: vec![PunchInCue {
            beat_id: 1,
            start_ms: 0,
            duration_ms: 4000,
            peak_scale: 1.12,
            hold_ms: 800,
            reason: "test".into(),
        }],
        kinetic_callouts: vec![KineticCallout {
            beat_id: 1,
            start_ms: 200,
            duration_ms: 2000,
            text: "$40 MILLION".into(),
            style: "big_number".into(),
            color_rgb: [1.0, 0.85, 0.2],
            font_size: 11.5,
            pos_x: 0.4,
            pos_y: 0.55,
        }],
        split_screens: vec![],
        newspaper_cards: vec![NewspaperCardCue {
            beat_id: 1,
            start_ms: 500,
            duration_ms: 1800,
            domain: "bbc.co.uk".into(),
            headline: "Test".into(),
            published_date: "".into(),
            snippet: "".into(),
            highlight_phrase: "".into(),
            rendered_path: overlay.to_string_lossy().to_string(),
        }],
        html_overlays: vec![],
        stats: GfxStats {
            total_punch_ins: 1,
            total_kinetic_callouts: 1,
            total_split_screens: 0,
            total_newspaper_cards: 1,
            visual_interrupts_per_min: 10.0,
        },
    };
    let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu"}"#).unwrap();
    let res = export_capcut_v9_full(
        &tl,
        &VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![atom],
            ..Default::default()
        },
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("GfxDraft"),
        false,
        true,
        None,
        Some(&gfx),
    )
    .unwrap();
    assert_eq!(res.gfx_overlays, 1);
    assert_eq!(res.kinetic_callouts, 1);
    assert_eq!(res.punch_ins, 1);

    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let tracks = dc["tracks"].as_array().unwrap();
    assert_eq!(
        tracks[0]["segments"][0]["common_keyframes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(tracks[11]["segments"].as_array().unwrap().len(), 1);
    assert_eq!(tracks[12]["segments"].as_array().unwrap().len(), 1);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn export_supports_multimood_bgm_and_jcut_preroll() {
    let base = std::env::temp_dir().join("cinecore_export_multimood_jcut_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let vid = base.join("clip_with_audio.mp4");
    let bgm_funny = base.join("bgm_funny.wav");
    let bgm_tense = base.join("bgm_tense.wav");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=green:s=320x180:r=24:d=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=520:sample_rate=44100:duration=4",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
        ])
        .arg(&vid)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:sample_rate=44100:duration=5",
            "-c:a",
            "pcm_s16le"
        ])
        .arg(&bgm_funny)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=180:sample_rate=44100:duration=5",
            "-c:a",
            "pcm_s16le"
        ])
        .arg(&bgm_tense)
        .status()
        .unwrap()
        .success());

    let mk_a = |id: &str| MediaAtom {
        atom_id: id.into(),
        source_id: id.into(),
        source_title: id.into(),
        uri: vid.to_string_lossy().to_string(),
        kind: "video".into(),
        phase: "now".into(),
        start_ms: 1000,
        end_ms: 4000,
        width: 1280,
        height: 720,
        luma: 0.5,
        motion_energy: 0.2,
        shot_size: ShotSize::MS,
        has_lip_flap: false,
        transcript: "".into(),
        action_caption: "".into(),
        phash: format!("{:016x}", id.len()),
        clean: true,
        tags: vec![],
        embedding: vec![1.0],
        thumb_path: "".into(),
        crop_zoom: 1.0,
        has_corner_bug: false,
        letterbox_ratio: 0.0,
        scene_id: "".into(),
        characters: vec![],
        dense_labels: vec![],
        virtual_url: None,
        scene_card: None,
        ..Default::default()
    };
    let mut n1 = StoryNode {
        id: 1,
        start_ms: 0,
        end_ms: 3000,
        narration: "Haha joke setup.".into(),
        tier: BeatTier::Broll,
        media_mode: MediaMode::Film,
        mood: Mood::Funny,
        ..Default::default()
    };
    n1.intent = cinecore_ir::DirectorIntent::UpbeatFun;
    let mut n2 = StoryNode {
        id: 2,
        start_ms: 3000,
        end_ms: 6000,
        narration: "Then the storm hit.".into(),
        tier: BeatTier::Hero,
        media_mode: MediaMode::Film,
        mood: Mood::Tense,
        ..Default::default()
    };
    n2.j_cut_ms = 1000;

    let mut bgm_map = HashMap::new();
    bgm_map.insert("funny".to_string(), bgm_funny.to_string_lossy().to_string());
    bgm_map.insert("tense".to_string(), bgm_tense.to_string_lossy().to_string());

    let tl = SolvedTimeline {
        project_name: "MultiMoodJCut".into(),
        video_title: "Test".into(),
        cartridge_name: "top15_docu".into(),
        bgm_path: bgm_funny.to_string_lossy().to_string(),
        bgm_by_mood: bgm_map,
        nodes: vec![
            SolvedNode {
                node: n1,
                chosen_atom_id: Some("a1".into()),
                top_candidates: vec![],
                ..Default::default()
            },
            SolvedNode {
                node: n2,
                chosen_atom_id: Some("a2".into()),
                top_candidates: vec![],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![mk_a("a1"), mk_a("a2")],
        ..Default::default()
    };
    let spec: CartridgeSpec =
        serde_json::from_str(r#"{"name":"top15_docu","bgm_volume":0.16}"#).unwrap();
    let res = export_capcut_v9(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("MultiMoodDraft"),
        false,
        true,
    )
    .unwrap();

    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let tracks = dc["tracks"].as_array().unwrap();
    let a2_segs = tracks[7]["segments"].as_array().unwrap();
    let distinct_bgm_mats: std::collections::HashSet<&str> = a2_segs
        .iter()
        .filter_map(|s| s["material_id"].as_str())
        .collect();
    assert_eq!(
        distinct_bgm_mats.len(),
        2,
        "Multi-mood BGM should emit 2 distinct audio materials!"
    );
    let change = a2_segs.iter().find(|s| s["target_timerange"]["start"] == 3_000_000).unwrap();
    assert_ne!(change["material_id"], a2_segs[0]["material_id"]);
    assert_eq!(change["source_timerange"]["start"], 0);
    assert_eq!(change["source_timerange"]["duration"], 3_000_000);

    let a3_segs = tracks[8]["segments"].as_array().unwrap();
    assert!(
        a3_segs
            .iter()
            .any(|s| s["target_timerange"]["start"].as_u64() == Some(2_000_000)),
        "Expected J-Cut pre-roll starting at 2.0s (1.0s before 3.0s cut)"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v5_skips_newspaper_card_when_html_overlay_covers_same_beat() {
    use cinecore_gfx::{GfxStats, HtmlGfxCue, NewspaperCardCue};

    let base = std::env::temp_dir().join("cinecore_export_v5_dedup_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let img = base.join("frame.jpg");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=navy:s=320x180:d=1",
            "-frames:v",
            "1"
        ])
        .arg(&img)
        .status()
        .unwrap()
        .success());
    let ov_card = base.join("news_card.mp4");
    let ov_html = base.join("html_gfx.mp4");
    for ov in [&ov_card, &ov_html] {
        assert!(Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=320x180:r=24:d=3",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast"
            ])
            .arg(ov)
            .status()
            .unwrap()
            .success());
    }

    let atom = MediaAtom {
        atom_id: "p1".into(),
        source_id: "p1".into(),
        source_title: "P1".into(),
        uri: img.to_string_lossy().to_string(),
        kind: "photo".into(),
        phase: "now".into(),
        start_ms: 0,
        end_ms: 4000,
        width: 1920,
        height: 1080,
        luma: 0.4,
        motion_energy: 0.0,
        shot_size: ShotSize::MS,
        clean: true,
        ..Default::default()
    };
    let n1 = StoryNode {
        id: 1,
        start_ms: 0,
        end_ms: 4000,
        narration: "Evidence.".into(),
        tier: BeatTier::Hero,
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "V5Dedup".into(),
        video_title: "V5Dedup".into(),
        cartridge_name: "top15_docu".into(),
        nodes: vec![SolvedNode {
            node: n1,
            chosen_atom_id: Some("p1".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![atom],
        ..Default::default()
    };
    let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
    let gfx = MotionGfxPlan {
        project_name: "V5Dedup".into(),
        punch_ins: vec![],
        kinetic_callouts: vec![],
        split_screens: vec![],
        newspaper_cards: vec![NewspaperCardCue {
            beat_id: 1,
            start_ms: 0,
            duration_ms: 3000,
            domain: "bbc.com".into(),
            headline: "Test".into(),
            published_date: "".into(),
            snippet: "".into(),
            highlight_phrase: "".into(),
            rendered_path: ov_card.to_string_lossy().to_string(),
        }],
        html_overlays: vec![HtmlGfxCue {
            beat_id: 1,
            start_ms: 0,
            duration_ms: 3000,
            html_path: "".into(),
            transparent: false,
            rendered_path: ov_html.to_string_lossy().to_string(),
        }],
        stats: GfxStats {
            total_punch_ins: 0,
            total_kinetic_callouts: 0,
            total_split_screens: 0,
            total_newspaper_cards: 1,
            visual_interrupts_per_min: 15.0,
        },
    };
    let res = export_capcut_v9_full(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("V5DedupDraft"),
        false,
        true,
        None,
        Some(&gfx),
    )
    .unwrap();
    assert_eq!(res.gfx_overlays, 1);
    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let v5_segs = dc["tracks"].as_array().unwrap()[11]["segments"]
        .as_array()
        .unwrap();
    assert_eq!(v5_segs.len(), 1);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a1_voiceover_splits_around_breathing_pauses() {
    let base = std::env::temp_dir().join("cinecore_export_breath_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let img = base.join("frame.jpg");
    let voice = base.join("voice.wav");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=navy:s=320x180:d=1",
            "-frames:v",
            "1"
        ])
        .arg(&img)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=6",
            "-ar",
            "16000",
            "-ac",
            "1"
        ])
        .arg(&voice)
        .status()
        .unwrap()
        .success());

    let atom1 = MediaAtom {
        atom_id: "p1".into(),
        source_id: "p1".into(),
        source_title: "P1".into(),
        uri: img.to_string_lossy().to_string(),
        kind: "photo".into(),
        phase: "now".into(),
        start_ms: 0,
        end_ms: 8000,
        width: 1920,
        height: 1080,
        luma: 0.4,
        motion_energy: 0.0,
        shot_size: ShotSize::MS,
        clean: true,
        ..Default::default()
    };
    let atom2 = MediaAtom {
        atom_id: "p2".into(),
        source_id: "p2".into(),
        source_title: "P2".into(),
        uri: img.to_string_lossy().to_string(),
        kind: "photo".into(),
        phase: "now".into(),
        start_ms: 0,
        end_ms: 8000,
        width: 1920,
        height: 1080,
        luma: 0.4,
        motion_energy: 0.0,
        shot_size: ShotSize::WS,
        clean: true,
        ..Default::default()
    };
    let n1 = StoryNode {
        id: 1,
        start_ms: 0,
        end_ms: 3000,
        narration: "Intro.".into(),
        ..Default::default()
    };
    let n2 = StoryNode {
        id: 2,
        start_ms: 3000,
        end_ms: 7000,
        pre_pause_ms: 1000,
        narration: "Dramatic reveal.".into(),
        tier: BeatTier::Hero,
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "BreathTest".into(),
        video_title: "BreathTest".into(),
        cartridge_name: "top15_docu".into(),
        voice_path: voice.to_string_lossy().to_string(),
        nodes: vec![
            SolvedNode {
                node: n1,
                chosen_atom_id: Some("p1".into()),
                ..Default::default()
            },
            SolvedNode {
                node: n2,
                chosen_atom_id: Some("p2".into()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![atom1, atom2],
        ..Default::default()
    };
    let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();

    let res = export_capcut_v9_full_opts(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("BreathDraft"),
        false,
        false,
        None,
        None,
        false,
    )
    .unwrap();
    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let tracks = dc["tracks"].as_array().unwrap();
    let a1 = tracks.iter().find(|t| t["name"] == "A1_Voiceover").unwrap()["segments"]
        .as_array()
        .unwrap();
    assert_eq!(a1.len(), 2);
    assert_eq!(a1[0]["target_timerange"]["start"], 0);
    assert_eq!(a1[1]["target_timerange"]["start"], 4_000_000);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_export_curve_speed_and_foley_track() {
    let base = std::env::temp_dir().join("cinecore_export_v7_curve_foley");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let vid = base.join("clip.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=640x360:d=5:r=24",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
        ])
        .arg(&vid)
        .status()
        .unwrap()
        .success());

    let atom = MediaAtom {
        atom_id: "v1".into(),
        source_id: "v1".into(),
        source_title: "radar cockpit scan".into(),
        audio_tags: vec!["sonar".into()],
        // Only a measured event inside the actual sub-trim can motivate a cue.
        audio_spans: vec![cinecore_ir::AudioSpan {
            start_ms: 500, end_ms: 900, tags: vec!["sonar".into()],
            rms_db: -22., clipped_fraction: 0.,
        }],
        uri: vid.to_string_lossy().to_string(),
        kind: "video".into(),
        phase: "then".into(),
        start_ms: 0,
        end_ms: 5000,
        width: 640,
        height: 360,
        shot_size: ShotSize::MS,
        clean: true,
        ..Default::default()
    };
    let n1 = StoryNode {
        id: 1,
        start_ms: 0,
        end_ms: 3000,
        narration: "Radar signal flickered in the cockpit.".into(),
        visual_cue: "radar screen cockpit".into(),
        tier: BeatTier::Hero,
        ..Default::default()
    };
    let mut silent = atom.clone();
    silent.audio_tags.clear();
    silent.audio_spans.clear();
    assert!(cinecore_audio::match_diegetic_foley(&n1, Some(&silent)).is_none());
    let tl = SolvedTimeline {
        project_name: "CurveFoley".into(),
        video_title: "CurveFoley".into(),
        cartridge_name: "top15_docu".into(),
        nodes: vec![SolvedNode {
            node: n1,
            chosen_atom_id: Some("v1".into()),
            speed_profile: SpeedProfile::ImpactSlowMo,
            best_in_offset_ms: 500,
            ..Default::default()
        }],
        ..Default::default()
    };
    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![atom],
        ..Default::default()
    };
    let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
    let res = export_capcut_v9_studio(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("CurveFoleyDraft"),
        false,
        true,
        None,
        None,
        &CapCutExportOptions::default(),
    )
    .unwrap();

    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let speeds = dc["materials"]["speeds"].as_array().unwrap();
    assert!(speeds.iter().any(|s| {
        s["mode"] == 1
            && s["curve_speed"]["name"] == "ImpactSlowMo"
            && s["curve_speed"]["speed_points"]
                .as_array()
                .map(|p| p.len() == 4)
                .unwrap_or(false)
    }));
    let tracks = dc["tracks"].as_array().unwrap();
    let a3 = tracks
        .iter()
        .find(|t| t["name"] == "A3_TransitionSFX")
        .unwrap()["segments"]
        .as_array()
        .unwrap();
    assert!(
        !a3.is_empty(),
        "Expected diegetic foley cue on A3_TransitionSFX"
    );
    assert!(base
        .join("overlays")
        .join("foley_pack")
        .join("foley_radar_sonar.wav")
        .is_file());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn registering_drafts_preserves_existing_store_and_counter() {
    let root = env::temp_dir().join(format!("cc-reg-{}",new_id()));
    fs::create_dir_all(&root).unwrap();
    let idx = root.join("root_meta_info.json");
    let prior = json!({"draft_id":"existing","draft_name":"Local","custom":123});
    fs::write(&idx, json!({"draft_ids":10,"all_draft_store":[prior.clone()],"unknown":[4,7]}).to_string()).unwrap();
    let mut threads = Vec::new();
    for i in 0..3 {
        let r = root.clone();
        threads.push(std::thread::spawn(move || {
            let (name,d) = reserve_draft(&r,"Local").unwrap();
            write_metadata(&d,&r,&name,&format!("new-{i}"),11,123,&[],&[],true).unwrap();
        }));
    }
    for t in threads { t.join().unwrap(); }
    let info:Value=serde_json::from_slice(&fs::read(idx).unwrap()).unwrap();
    assert_eq!(info["draft_ids"],13);
    assert_eq!(info["all_draft_store"][3],prior);
    assert_eq!(info["unknown"],json!([4,7]));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn test_v9_pro_overlays_and_shorts_canvas() {
    let base = env::temp_dir().join(format!("cinecore_export_v9_shorts_{}", new_id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let vid = base.join("vert.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
            "color=c=0x1e293b:s=720x1280:d=3", "-c:v", "libx264", "-pix_fmt", "yuv420p"
        ])
        .arg(&vid)
        .status()
        .unwrap()
        .success());

    let atom = MediaAtom {
        atom_id: "v1".into(),
        source_id: "v1".into(),
        source_title: "vertical test".into(),
        uri: vid.to_string_lossy().to_string(),
        kind: "video".into(),
        phase: "now".into(),
        start_ms: 0,
        end_ms: 3000,
        width: 720,
        height: 1280,
        shot_size: ShotSize::MS,
        clean: true,
        ..Default::default()
    };
    let n1 = StoryNode {
        id: 1,
        start_ms: 0,
        end_ms: 1400,
        narration: "Luật đầu tiên trong thị trấn.".into(),
        lower_third_label: "QUY TẮC 01".into(),
        overlay_elements: vec![cinecore_ir::OverlayElementSpec {
            template: "counter_ticker".into(),
            data: serde_json::json!({ "label": "SỐ NGƯỜI", "from": 0, "to": 100 }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "Shorts916".into(),
        video_title: "Shorts916".into(),
        cartridge_name: "top15_docu".into(),
        aspect_ratio: "9:16".into(),
        nodes: vec![SolvedNode {
            node: n1,
            chosen_atom_id: Some("v1".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let vault = VaultStore {
        topic: "t".into(),
        model_id: "m".into(),
        atoms: vec![atom],
        ..Default::default()
    };
    let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
    let res = export_capcut_v9_studio(
        &tl,
        &vault,
        &spec,
        &base.join("overlays"),
        Some(&base.join("drafts")),
        Some("Shorts916Draft"),
        false,
        true,
        None,
        None,
        &CapCutExportOptions {
            aspect_ratio: "9:16".into(),
            theme: "high_energy".into(),
            pro_overlays: true,
            kinetic_captions: true,
            ..Default::default()
        },
    )
    .unwrap();

    let dc: Value = serde_json::from_str(
        &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(dc["canvas_config"]["width"], 1080);
    assert_eq!(dc["canvas_config"]["height"], 1920);
    assert_eq!(dc["canvas_config"]["ratio"], "9:16");
    let tracks = dc["tracks"].as_array().unwrap();
    let v5 = tracks.iter().find(|t| t["name"] == "V5_MotionGfxOverlay").unwrap()["segments"]
        .as_array()
        .unwrap();
    let v6 = tracks.iter().find(|t| t["name"] == "V6_KineticCaptions").unwrap()["segments"]
        .as_array()
        .unwrap();
    assert!(!v5.is_empty(), "Expected pro overlay WebM on V5_MotionGfxOverlay");
    assert!(!v6.is_empty(), "Expected kinetic caption WebM on V6_KineticCaptions");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn safe_zoom_directional_pan_emits_clamped_capcut_transform_and_keeps_punch_in_scale() {
    use super::tracks_video::make_video_segment_with_offset;
    let seg = make_video_segment_with_offset(
        "mat1",
        0,
        4_000_000,
        0,
        4_000_000,
        0.0,
        1.0,
        1.48,
        0.15,
        -0.90, // Should clamp strictly to -(1.48 - 1.0) = -0.48 so black edges are impossible
        Vec::new(),
        Vec::new(),
    );
    assert!((seg["clip"]["scale"]["x"].as_f64().unwrap() - 1.48).abs() < 1e-6);
    assert!((seg["clip"]["transform"]["x"].as_f64().unwrap() - 0.15).abs() < 1e-6);
    assert!((seg["clip"]["transform"]["y"].as_f64().unwrap() + 0.48).abs() < 1e-6);

    // Punch-in starting from 1.48x smart-cropped clip must not clamp back down to 1.34x
    let kf = make_punch_in_keyframes(3_000_000, 1.48, 1.05, 500_000);
    let s0 = kf[0]["keyframe_list"][0]["values"][0].as_f64().unwrap();
    let s1 = kf[0]["keyframe_list"][1]["values"][0].as_f64().unwrap();
    assert!(s0 >= 1.479, "Punch-in s0={s0} must preserve >=1.48x safe crop");
    assert!(s1 > s0, "Punch-in s1={s1} should exceed s0={s0}");
}

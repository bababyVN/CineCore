use super::*;
use cinecore_ir::{BeatTier, MediaAtom, MediaMode, Mood, ShotSize, StoryNode};

fn dummy_atom(
    id: &str,
    size: ShotSize,
    lip_flap: bool,
    sim_vec: Vec<f32>,
    motion: f32,
) -> MediaAtom {
    MediaAtom {
        atom_id: id.into(),
        source_id: format!("src_{id}"),
        source_title: id.into(),
        uri: format!("dummy_{id}"),
        kind: "video".into(),
        phase: "then".into(),
        start_ms: 0,
        end_ms: 4000,
        width: 1920,
        height: 1080,
        luma: 0.45,
        motion_energy: motion,
        shot_size: size,
        has_lip_flap: lip_flap,
        transcript: "".into(),
        action_caption: "".into(),
        phash: format!("{:016x}", id.len() as u64 + 100),
        clean: true,
        tags: vec![],
        embedding: sim_vec,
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
    }
}

fn mk_story_node(
    id: usize,
    start_ms: u64,
    end_ms: u64,
    narration: &str,
    visual_cue: &str,
    tier: BeatTier,
    media_mode: MediaMode,
    mood: Mood,
) -> StoryNode {
    StoryNode {
        id,
        start_ms,
        end_ms,
        narration: narration.into(),
        visual_cue: visual_cue.into(),
        tier,
        media_mode,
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
    }
}

#[test]
fn test_beam_avoids_lip_flap_on_broll_and_picks_speech_on_quote() {
    let mut a1 = dummy_atom("talker", ShotSize::CU, true, vec![1.0, 0.0], 0.05);
    a1.phash = "0000000000000001".into();
    let mut a2 = dummy_atom("silent_broll", ShotSize::MS, false, vec![0.95, 0.1], 0.05);
    a2.phash = "ffffffffffffffff".into();

    let vault = VaultStore {
        topic: "test".into(),
        model_id: "test".into(),
        atoms: vec![a1, a2],
        ..Default::default()
    };
    let bp = DirectorBlueprint {
        project_name: "p".into(),
        video_title: "t".into(),
        watermark_label: "W".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        nodes: vec![
            mk_story_node(
                1,
                0,
                3000,
                "Narrator line",
                "quiet room",
                BeatTier::Broll,
                MediaMode::Film,
                Mood::Reflective,
            ),
            mk_story_node(
                2,
                3000,
                6000,
                "Movie quote",
                "actor talking",
                BeatTier::Quote,
                MediaMode::Film,
                Mood::Neutral,
            ),
        ],
        ..Default::default()
    };
    let spec = CartridgeSpec {
        narration_media: MediaMode::Film,
        name: "docu".into(),
        description: "".into(),
        min_width: 640,
        min_clip_ms: 1800,
        max_clip_ms: 4500,
        hero_max_clip_ms: 6000,
        forbid_lip_flap_on_broll: true,
        chronological_weight: 0.0,
        semantic_weight: 20.0,
        transcript_weight: 1.0,
        motion_match_weight: 3.0,
        shot_variety_penalty: 2.5,
        luma_jump_penalty: 2.0,
        same_source_penalty: 2.0,
        dissolve_on_section: true,
        dissolve_on_photo_shift: true,
        dissolve_all: false,
        dissolve_ms: 400,
        show_section_titles: true,
        show_lower_thirds: true,
        grain_opacity: 0.2,
        vignette_opacity: 0.8,
        bgm_volume: 0.14,
        quote_volume: 0.9,
        watermark_opacity: 0.35,
        max_continuous_source_ms: 0,
        max_original_audio_ms: 0,
        enable_macro_pacing: false,
    };
    let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
    let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
    assert_eq!(
        solved.nodes[0].chosen_atom_id.as_deref(),
        Some("silent_broll")
    );
    assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("talker"));
}

#[test]
fn test_hero_strict_source_and_zero_repeat() {
    let mut a1 = dummy_atom("a1", ShotSize::WS, false, vec![1.0, 0.0], 0.05);
    a1.source_id = "exact_hero_src".into();
    a1.phash = "0000000000000000".into();
    let mut a2 = dummy_atom("a2", ShotSize::MS, false, vec![1.0, 0.0], 0.05);
    a2.source_id = "other_src".into();
    a2.phash = "ffffffffffffffff".into();

    let vault = VaultStore {
        topic: "test".into(),
        model_id: "test".into(),
        atoms: vec![a1, a2],
        ..Default::default()
    };
    let bp = DirectorBlueprint {
        project_name: "p".into(),
        video_title: "t".into(),
        watermark_label: "W".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        nodes: vec![
            StoryNode {
                required_source_id: Some("exact_hero_src".into()),
                ..mk_story_node(
                    1,
                    0,
                    3500,
                    "Hero",
                    "hero",
                    BeatTier::Hero,
                    MediaMode::Film,
                    Mood::Nostalgic,
                )
            },
            mk_story_node(
                2,
                3500,
                7000,
                "Broll",
                "broll",
                BeatTier::Broll,
                MediaMode::Film,
                Mood::Neutral,
            ),
        ],
        ..Default::default()
    };
    let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
    let solved = solve_sequence(&bp, &vault, &spec, None, 4).unwrap();
    assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("a1"));
    assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("a2"));
}

#[test]
fn test_srt_blueprint_compiler_sections_now_quotes_and_zero_gaps() {
    let tmp = std::env::temp_dir().join("cinecore_test_srt_1.srt");
    std::fs::write(
        &tmp,
        "\
1
00:00:00,200 --> 00:00:03,000
In 1990 this classic holiday film surprised everyone.

2
00:00:03,400 --> 00:00:07,000
Number 1. The Battle Plan was improvised quickly.

3
00:00:07,500 --> 00:00:11,000
He screamed in shock after slapping on aftershave.

4
00:00:11,500 --> 00:00:15,500
Today in 2026 Macaulay Culkin still celebrates at his reunion.

5
00:00:16,000 --> 00:00:19,100
He screamed “Get out!”

6
00:00:19,600 --> 00:00:23,100
Then and now portraits of the cast.
",
    )
    .unwrap();
    let spec: CartridgeSpec = toml::from_str("name = \"top15_docu\"\n").unwrap();
    let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(bp.nodes.len(), 6);
    assert_eq!(bp.nodes[0].start_ms, 0);
    for w in bp.nodes.windows(2) {
        assert_eq!(w[0].end_ms, w[1].start_ms, "0ms gap invariant violated");
    }
    assert!(bp.nodes[1].is_section_start);
    assert_eq!(bp.nodes[1].section_number, Some(1));
    // Reported speech and a calendar year cannot authorize original dialogue or a still.
    assert_eq!(bp.nodes[2].tier, BeatTier::Broll);
    assert_eq!(bp.nodes[3].media_mode, MediaMode::Film);
    assert_eq!(bp.nodes[3].tier, BeatTier::Broll);
    assert_eq!(bp.nodes[4].tier, BeatTier::Quote);
    assert_eq!(bp.nodes[5].media_mode, MediaMode::Photo);
    assert_eq!(bp.nodes[5].tier, BeatTier::Hero);
}

#[test]
fn test_blueprint_inline_visual_tag_parsing() {
    let tmp = std::env::temp_dir().join("cinecore_test_srt_2.srt");
    std::fs::write(
        &tmp,
        "\
1
00:00:00,000 --> 00:00:04,000
Behind every hit stands grit. [VISUAL: Snowy brick house glowing at night] [HERO: src_house]
",
    )
    .unwrap();
    let spec: CartridgeSpec = toml::from_str("name = \"tstudio\"\n").unwrap();
    let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(bp.nodes[0].narration, "Behind every hit stands grit.");
    assert_eq!(bp.nodes[0].visual_cue, "Snowy brick house glowing at night");
    assert_eq!(bp.nodes[0].required_source_id.as_deref(), Some("src_house"));
    assert_eq!(bp.nodes[0].tier, BeatTier::Hero);
}

#[test]
fn test_solver_penalizes_corner_bug_tiebreaker() {
    let mut dirty = dummy_atom("dirty_logo", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
    dirty.has_corner_bug = true;
    dirty.crop_zoom = 1.12;
    dirty.phash = "0000000000000001".into();

    let mut clean = dummy_atom("clean_frame", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
    clean.has_corner_bug = false;
    clean.phash = "ffffffffffffffff".into();

    let vault = VaultStore {
        topic: "t".into(),
        model_id: "t".into(),
        atoms: vec![dirty, clean],
        ..Default::default()
    };
    let bp = DirectorBlueprint {
        project_name: "p".into(),
        video_title: "t".into(),
        watermark_label: "W".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        nodes: vec![mk_story_node(
            1,
            0,
            3000,
            "Scene",
            "Scene",
            BeatTier::Broll,
            MediaMode::Film,
            Mood::Neutral,
        )],
        ..Default::default()
    };
    let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
    let embs = vec![vec![1.0, 0.0]];
    let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
    assert_eq!(
        solved.nodes[0].chosen_atom_id.as_deref(),
        Some("clean_frame")
    );
}

#[test]
fn test_export_applies_ken_burns_crop_zoom_and_quote_bgm_ducking() {
    let base = std::env::temp_dir().join("cinecore_export_test_unit");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let dummy_img = base.join("pic.jpg");
    let dummy_bgm = base.join("bgm.wav");
    // Write 1x1 JPEG-like header & simple WAV via existing test files isn't even needed if probe falls back,
    // wait validate_solved_timeline checks is_file(), so let's generate real tiny image & wav via ffmpeg
    let st1 = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=320x180:d=1",
            "-frames:v",
            "1",
        ])
        .arg(&dummy_img)
        .status()
        .unwrap();
    assert!(st1.success());
    let st2 = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=mono:d=6",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&dummy_bgm)
        .status()
        .unwrap();
    assert!(st2.success());

    let mut a_vid = dummy_atom("vid_bug", ShotSize::WS, true, vec![1.0, 0.0], 0.02);
    // A dialogue fixture must actually contain sound. The old JPEG disguised
    // as a movie allowed a silent quote to pass strict validation.
    let video = base.join("dialogue.mp4");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi",
        "-i", "color=blue:s=320x180:d=4", "-f", "lavfi", "-i", "sine=f=640:d=4",
        "-c:v", "libx264", "-c:a", "aac"]).arg(&video).status().unwrap().success());
    a_vid.uri = video.to_string_lossy().to_string();
    a_vid.kind = "video".into();
    a_vid.crop_zoom = 1.18;

    let mut a_pho = dummy_atom("pho_now", ShotSize::CU, false, vec![1.0, 0.0], 0.0);
    a_pho.uri = dummy_img.to_string_lossy().to_string();
    a_pho.kind = "photo".into();
    a_pho.phase = "now".into();
    a_pho.phash = "1234567890abcdef".into();

    let vault = VaultStore {
        topic: "t".into(),
        model_id: "t".into(),
        atoms: vec![a_vid, a_pho],
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "TestProj".into(),
        video_title: "Test".into(),
        cartridge_name: "tstudio_tribute".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: dummy_bgm.to_string_lossy().to_string(),
        watermark_label: "CC".into(),
        nodes: vec![
            cinecore_ir::SolvedNode {
                node: mk_story_node(
                    1,
                    0,
                    2500,
                    "Quote!",
                    "",
                    BeatTier::Quote,
                    MediaMode::Film,
                    Mood::Neutral,
                ),
                chosen_atom_id: Some("vid_bug".into()),
                top_candidates: vec![],
                ..Default::default()
            },
            cinecore_ir::SolvedNode {
                node: mk_story_node(
                    2,
                    2500,
                    5000,
                    "Today look.",
                    "",
                    BeatTier::Hero,
                    MediaMode::Photo,
                    Mood::Reflective,
                ),
                chosen_atom_id: Some("pho_now".into()),
                top_candidates: vec![],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let spec: CartridgeSpec =
        toml::from_str("name = \"tstudio_tribute\"\nbgm_volume = 0.20\n").unwrap();
    let drafts_root = base.join("drafts");
    let ov_dir = base.join("overlays");
    let mut silent = vault.clone();
    silent.atoms[0].uri = dummy_img.to_string_lossy().into_owned();
    assert!(validate_solved_timeline(&tl, &silent, true).unwrap_err().to_string().contains("no audio stream"));
    let res = export_capcut_v9(
        &tl,
        &vault,
        &spec,
        &ov_dir,
        Some(&drafts_root),
        Some("UnitDraft"),
        false,
        true,
    )
    .unwrap();

    let dc: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
    )
    .unwrap();
    let tracks = dc["tracks"].as_array().unwrap();
    let v1_segs = tracks[0]["segments"].as_array().unwrap();
    assert!((v1_segs[0]["clip"]["scale"]["x"].as_f64().unwrap() - 1.18).abs() < 0.01);
    assert_eq!(v1_segs[1]["common_keyframes"].as_array().unwrap().len(), 4);

    let a2_segs = tracks[7]["segments"].as_array().unwrap();
    // The duck extends past the quote by 220ms. Verify the envelope and A2
    // coverage, regardless of how many segments CapCut uses to encode it.
    let mut cursor = 0;
    let mut recovered = false;
    for seg in a2_segs {
        let span = &seg["target_timerange"];
        let gain = seg["volume"].as_f64().unwrap();
        assert_eq!(span["start"], cursor);
        assert_eq!(seg["source_timerange"]["start"], cursor);
        if cursor < 2_720_000 {
            assert!(gain <= 0.080001);
        } else {
            recovered |= gain > 0.08;
        }
        cursor += span["duration"].as_u64().unwrap();
    }
    assert_eq!(cursor, 5_000_000);
    assert!(recovered);

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_adaptive_max_shots_for_full_movie_vs_short_clip() {
    use cinecore_vault::adaptive_max_shots;
    assert_eq!(adaptive_max_shots(120_000, 0), 48);
    assert_eq!(adaptive_max_shots(900_000, 0), 320);
    assert_eq!(adaptive_max_shots(5_400_000, 0), 1500);
    assert_eq!(adaptive_max_shots(5_400_000, 50), 50);
}

#[test]
fn test_apply_director_lock_marks_rejected_unclean_and_updates_pick() {
    let mut a1 = dummy_atom("old_bad", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
    a1.clean = true;
    let a2 = dummy_atom("good_pick", ShotSize::MS, false, vec![1.0, 0.0], 0.02);
    let mut vault = VaultStore {
        topic: "t".into(),
        model_id: "t".into(),
        atoms: vec![a1, a2],
        ..Default::default()
    };
    let mut tl = SolvedTimeline {
        project_name: "LockTest".into(),
        video_title: "LockTest".into(),
        cartridge_name: "top15_docu".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        watermark_label: "CC".into(),
        nodes: vec![cinecore_ir::SolvedNode {
            node: mk_story_node(
                8,
                0,
                3000,
                "Kevin eats ice cream",
                "Boy eating big ice cream",
                BeatTier::Broll,
                MediaMode::Film,
                Mood::Nostalgic,
            ),
            chosen_atom_id: Some("old_bad".into()),
            top_candidates: vec![],
            ..Default::default()
        }],
        ..Default::default()
    };
    let lock_json = serde_json::json!({
        "picks": { "8": "good_pick" },
        "reject_atoms": ["old_bad"],
        "missing_notes": { "8": "Need 1990 ice cream scene" }
    });
    let (picked, rejected, notes) =
        apply_director_lock_impl(&mut tl, &mut vault, &lock_json).unwrap();
    assert_eq!(picked, 1);
    assert_eq!(rejected, 1);
    assert!(!vault.atoms[0].clean);
    assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("good_pick"));
    let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
    assert_eq!(weak_cnt, 1);
    assert!(md.contains("Need 1990 ice cream scene"));
}

#[test]
fn test_scope_isolation_prevents_cross_actor_leak() {
    let mut wrong_star = dummy_atom("culkin_high_sim", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
    wrong_star.tags = vec!["char_35".into()];
    wrong_star.phash = "0000000000000001".into();

    let mut right_star = dummy_atom("mara_then_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
    right_star.tags = vec!["char_34".into()];
    right_star.phase = "then".into();
    right_star.phash = "1111111111111111".into();

    let mut right_now = dummy_atom("mara_now_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
    right_now.tags = vec!["char_34".into()];
    right_now.phase = "now".into();
    right_now.phash = "ffffffffffffffff".into();

    let vault = VaultStore {
        topic: "t".into(),
        model_id: "t".into(),
        atoms: vec![wrong_star, right_star, right_now],
        ..Default::default()
    };
    let bp = DirectorBlueprint {
        project_name: "p".into(),
        video_title: "t".into(),
        watermark_label: "W".into(),
        voice_path: "".into(),
        srt_path: "".into(),
        bgm_path: "".into(),
        nodes: vec![
            StoryNode {
                section_number: Some(34),
                section_title: "Mara Wilson".into(),
                is_section_start: true,
                required_scope: Some("char_34".into()),
                required_phase: Some("then".into()),
                ..mk_story_node(
                    1,
                    0,
                    3000,
                    "Mara in Matilda 1996",
                    "Matilda",
                    BeatTier::Broll,
                    MediaMode::Film,
                    Mood::Nostalgic,
                )
            },
            StoryNode {
                section_number: Some(34),
                section_title: "Mara Wilson".into(),
                required_scope: Some("char_34".into()),
                required_phase: Some("now".into()),
                ..mk_story_node(
                    2,
                    3000,
                    6000,
                    "In 2026 Mara narrates books",
                    "Mara 2026",
                    BeatTier::Broll,
                    MediaMode::Film,
                    Mood::Reflective,
                )
            },
        ],
        ..Default::default()
    };
    let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
    let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
    let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
    assert_eq!(
        solved.nodes[0].chosen_atom_id.as_deref(),
        Some("mara_then_clip")
    );
    assert_eq!(
        solved.nodes[1].chosen_atom_id.as_deref(),
        Some("mara_now_clip")
    );
}

#[test]
fn test_init_and_audit_verbs_produce_blueprint_and_rough_cut_reel() {
    let base = std::env::temp_dir().join("cinecore_5_verbs_unit");
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("demo_proj");
    let pdir = if Path::new("plugins").is_dir() {
        Path::new("plugins")
    } else {
        Path::new("../../plugins")
    };
    let bp_path = run_init_verb(
        &proj,
        "Flying Cow",
        "Why Did This Cow Fly?",
        "top15_docu",
        pdir,
        None,
        "",
        "",
    )
    .unwrap();
    assert!(bp_path.is_file());
    assert!(proj.join("sources.json").is_file());
    assert!(proj.join("gfx").is_dir());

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
            "testsrc2=s=320x180:d=1",
            "-frames:v",
            "1"
        ])
        .arg(&img)
        .status()
        .unwrap()
        .success());

    let mut a1 = dummy_atom("a_hero", ShotSize::WS, false, vec![1.0, 0.0], 0.04);
    a1.uri = img.to_string_lossy().to_string();
    a1.thumb_path = img.to_string_lossy().to_string();
    let vs = VaultStore {
        topic: "t".into(),
        model_id: "t".into(),
        atoms: vec![a1],
        ..Default::default()
    };
    let tl = SolvedTimeline {
        project_name: "Demo5".into(),
        video_title: "Demo5".into(),
        cartridge_name: "top15_docu".into(),
        nodes: vec![cinecore_ir::SolvedNode {
            node: mk_story_node(
                1,
                0,
                3500,
                "Look at this.",
                "Cow flying",
                BeatTier::Hero,
                MediaMode::Film,
                Mood::Curious,
            ),
            chosen_atom_id: Some("a_hero".into()),
            top_candidates: vec![],
            ..Default::default()
        }],
        ..Default::default()
    };
    let solved_p = proj.join("solved.json");
    let vault_p = proj.join("vault").join("vault.json");
    tl.save(&solved_p).unwrap();
    vs.save(&vault_p).unwrap();

    let (rep, reel) = run_audit_verb(
        &solved_p,
        &vault_p,
        "top15_docu",
        pdir,
        &proj.join("audit"),
        None,
        None,
        8.5,
    )
    .unwrap();
    assert_eq!(rep.total_beats, 1);
    assert!(reel.is_file());
    assert!(std::fs::metadata(&reel).unwrap().len() > 2_000);
    assert!(proj.join("audit").join("audit_report.json").is_file());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_refill_collects_flagged_non_gfx_beats_and_renders_report() {
    let mut weak_route = mk_story_node(
        1,
        0,
        3000,
        "Từ Hà Nội vượt biên giới qua cửa khẩu Bavet",
        "Border crossing map",
        BeatTier::Broll,
        MediaMode::Film,
        Mood::Tense,
    );
    weak_route.channel = "footage".into();

    let mut gfx_beat = mk_story_node(
        2,
        3000,
        6000,
        "Số liệu 95% nạn nhân mất tích",
        "Stat bar graphic",
        BeatTier::Hero,
        MediaMode::Photo,
        Mood::Neutral,
    );
    gfx_beat.channel = "gfx".into();

    let mut strong_beat = mk_story_node(
        3,
        6000,
        9000,
        "Cuộc điều tra của cảnh sát công bố báo cáo mới",
        "Police press briefing",
        BeatTier::Broll,
        MediaMode::Film,
        Mood::Neutral,
    );
    strong_beat.channel = "footage".into();

    let mut missing_news = mk_story_node(
        4,
        9000,
        12000,
        "Tờ báo điều tra công bố cáo buộc tại tòa án",
        "Investigative report evidence",
        BeatTier::Hero,
        MediaMode::Photo,
        Mood::Tense,
    );
    missing_news.channel = "photo".into();

    let bp = DirectorBlueprint {
        project_name: "RefillTest".into(),
        video_title: "RefillTest".into(),
        nodes: vec![
            weak_route.clone(),
            gfx_beat.clone(),
            strong_beat.clone(),
            missing_news.clone(),
        ],
        ..Default::default()
    };

    let solved = SolvedTimeline {
        project_name: "RefillTest".into(),
        video_title: "RefillTest".into(),
        cartridge_name: "top15_docu".into(),
        nodes: vec![
            cinecore_ir::SolvedNode {
                node: weak_route,
                chosen_atom_id: Some("a1".into()),
                top_candidates: vec![],
                needs_refill: true,
                refill_reason: "below_match_floor (SigLIP=0.052 < 0.085)".into(),
                ..Default::default()
            },
            cinecore_ir::SolvedNode {
                node: gfx_beat,
                chosen_atom_id: None,
                top_candidates: vec![],
                needs_refill: true, // even if mistakenly set, channel=gfx must be skipped
                refill_reason: "".into(),
                ..Default::default()
            },
            cinecore_ir::SolvedNode {
                node: strong_beat,
                chosen_atom_id: Some("a3".into()),
                top_candidates: vec![cinecore_ir::CandidatePick {
                window: None, visual_similarity: None,
                    atom_id: "a3".into(),
                    score: 9.2,
                    reason: "SigLIP=0.210 | clean".into(),
                }],
                needs_refill: false,
                refill_reason: "".into(),
                ..Default::default()
            },
            cinecore_ir::SolvedNode {
                node: missing_news,
                chosen_atom_id: None,
                top_candidates: vec![],
                needs_refill: false, // chosen_atom_id=None still triggers refill
                refill_reason: "".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let (focused_bp, items) = collect_refill_beats(&solved, &bp, 0.085);
    assert_eq!(focused_bp.nodes.len(), 2);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].beat_id, 1);
    assert_eq!(items[0].suggested_gfx, "map_route");
    assert_eq!(items[0].siglip,None,"A refill note cannot establish a current measurement");
    assert_eq!(items[1].beat_id, 4);
    assert_eq!(items[1].suggested_gfx, "headline_card");

    let md = render_refill_report_md(
        solved.nodes.len(),
        &items,
        &["Bavet border crossing".into()],
        4,
        1,
    );
    assert!(md.contains("Total timeline beats: **4**"));
    assert!(md.contains("Newly ingested clean atoms: **4**"));
    assert!(md.contains("Fallback GFX: `map_route`"));
    assert!(md.contains("Fallback GFX: `headline_card`"));
}

#[test]
fn test_tried_queries_log_escalates_refill_passes() {
    let mut node = mk_story_node(
        1,
        0,
        4000,
        "Sihanoukville compound",
        "Wide shot compound",
        BeatTier::Broll,
        MediaMode::Film,
        Mood::Tense,
    );
    node.search_queries = vec![
        "Sihanoukville cyber scam compound raid".into(),
        "dark barbed wire fence security camera".into(),
    ];
    let bp = DirectorBlueprint {
        project_name: "EscTest".into(),
        video_title: "EscTest".into(),
        nodes: vec![node],
        ..Default::default()
    };

    let tmp = std::env::temp_dir().join("cinecore_tried_queries_test.json");
    let _ = std::fs::remove_file(&tmp);

    let mut log = TriedQueriesLog::default();
    let pass1 = cinecore_hunter::plan_queries_from_blueprint_with_history(
        &bp,
        None,
        0.088,
        5,
        &log.tried_set(),
    );
    assert_eq!(pass1.len(), 1);
    assert_eq!(pass1[0].query, "Sihanoukville cyber scam compound raid");

    log.pass_count += 1;
    log.tried_queries.push(norm_query_key(&pass1[0].query));
    log.save(&tmp).unwrap();

    let reloaded = TriedQueriesLog::load_or_default(&tmp);
    assert_eq!(reloaded.pass_count, 1);
    let pass2 = cinecore_hunter::plan_queries_from_blueprint_with_history(
        &bp,
        None,
        0.088,
        5,
        &reloaded.tried_set(),
    );
    assert_eq!(pass2.len(), 1);
    assert_eq!(pass2[0].query, "dark barbed wire fence security camera");

    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn test_edit_pack_context_envelope_diversity_and_smart_skip() {
    let mut a_prev = dummy_atom("a_prev", ShotSize::WS, false, vec![0.1, 0.9], 0.05);
    a_prev.source_id = "film_nmb".into();
    a_prev.start_ms = 5_000;
    a_prev.end_ms = 9_000;
    a_prev.phash = "1111111111111111".into();
    a_prev.transcript = "Khách bước lên máy bay tại sân bay quốc tế".into();

    let mut a_cur = dummy_atom("a_cur", ShotSize::MS, false, vec![0.95, 0.05], 0.08);
    a_cur.source_id = "film_nmb".into();
    a_cur.start_ms = 10_000;
    a_cur.end_ms = 14_000;
    a_cur.phash = "2222222222222222".into();
    a_cur.transcript = "Tiếp viên phát thẻ nhập cảnh".into();

    let mut a_too_close = dummy_atom("a_close", ShotSize::CU, false, vec![0.94, 0.06], 0.07);
    a_too_close.source_id = "film_nmb".into();
    a_too_close.start_ms = 12_000; // within 6s of a_cur -> must be deduped!
    a_too_close.end_ms = 15_000;
    a_too_close.phash = "4444444444444444".into();

    let mut a_ctx = dummy_atom("a_ctx", ShotSize::WS, false, vec![0.0, 1.0], 0.04);
    a_ctx.source_id = "web_doc".into();
    a_ctx.phash = "ffffffffffffffff".into();
    a_ctx.source_title = "Cambodia Sihanoukville compound crackdown".into();
    a_ctx.action_caption = "police raid barbed wire compound border".into();

    let mut vs = VaultStore {
        topic: "scam".into(),
        model_id: "m".into(),
        atoms: vec![a_prev, a_cur, a_too_close, a_ctx],
        ..Default::default()
    };
    vs.video_digests.insert(
        "web_doc".into(),
        VideoDigest {
            source_id: "web_doc".into(),
            summary_transcript: "Cambodian police raided Sihanoukville scam compound.".into(),
            ..Default::default()
        },
    );

    let atom_map: HashMap<&str, &MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut by_source: HashMap<&str, Vec<&MediaAtom>> = HashMap::new();
    for a in &vs.atoms {
        by_source.entry(a.source_id.as_str()).or_default().push(a);
    }
    for l in by_source.values_mut() {
        l.sort_by_key(|a| a.start_ms);
    }

    // Check 3-layer SRT context envelope
    let (prev_srt, in_srt, _, _) =
        build_atom_context_envelope(atom_map["a_cur"], &by_source, &vs.video_digests);
    assert!(prev_srt.contains("sân bay quốc tế"));
    assert!(in_srt.contains("nhập cảnh"));

    // Check diversity dedup + context recall
    let mut node = mk_story_node(
        1,
        0,
        4000,
        "Cảnh sát Campuchia đột kích trại lừa đảo Sihanoukville",
        "Cambodian police raid Sihanoukville compound",
        BeatTier::Broll,
        MediaMode::Film,
        Mood::Tense,
    );
    let sn = SolvedNode {
        node: node.clone(),
        chosen_atom_id: Some("a_cur".into()),
        top_candidates: vec![
            cinecore_ir::CandidatePick {
                window: None, visual_similarity: None,
                atom_id: "a_cur".into(),
                score: 30.0,
                reason: "SigLIP=0.200 | MS".into(),
            },
            cinecore_ir::CandidatePick {
                window: None, visual_similarity: None,
                atom_id: "a_close".into(),
                score: 29.0,
                reason: "SigLIP=0.195 | CU".into(),
            },
        ],
        ..Default::default()
    };
    let cands = collect_diverse_candidates_for_beat(&sn, &vs, &by_source, &atom_map, 3);
    assert!(cands.iter().any(|c| c.atom_id == "a_cur"));
    assert!(!cands.iter().any(|c| c.atom_id == "a_close"));
    assert!(cands
        .iter()
        .any(|c| c.atom_id == "a_ctx" && c.recall_source == "context"));

    // Check Smart Skip rules
    let mut sn_strong_broll = sn.clone();
    sn_strong_broll.top_candidates[1].reason = "SigLIP=0.140 | CU".into();
    assert!(should_auto_accept_beat(&sn_strong_broll, true, 0.175));
    assert!(!should_auto_accept_beat(&sn_strong_broll, false, 0.175));

    node.tier = BeatTier::Hero;
    let sn_hero = SolvedNode {
        node,
        ..sn_strong_broll.clone()
    };
    assert!(!should_auto_accept_beat(&sn_hero, true, 0.175));
}

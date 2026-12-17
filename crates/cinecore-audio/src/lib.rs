pub mod beats;
pub mod foley;
pub mod master;
pub mod planner;
pub mod prosody;
pub mod voice_plan;
pub use voice_plan::VoicePlan;
pub mod sfx_pack;
pub mod stem;
pub mod stems_bgm;

pub use beats::{detect_bgm_downbeats, detect_pcm_beats, snap_time_to_downbeat, BgmBeatGrid, MusicStructureMap};
pub use foley::{ensure_foley_pack, match_diegetic_foley, FoleyCue, FoleyKind, FoleyPack};
pub use master::{carve_bgm_dynamic_eq, extract_room_tone_wav};
pub use planner::{
    build_sound_design_plan, build_sound_design_plan_with_grid, is_twist_or_reveal_beat,
    AudioMixStats, BgmCue, MusicDrop, SfxCue, SoundDesignPlan,
};
pub use prosody::{
    analyze_pcm_s16le, analyze_voice_prosody, apply_breathing_pauses,
    compute_breathing_voice_slices, snap_blueprint_to_prosody, EmphasisPeak, PauseWindow,
    VoiceProsodyProfile, VoiceSlice,
};
pub use sfx_pack::{ensure_sfx_pack, SfxKind, SfxPack};
pub use stem::separate_quote_vocal_stem;
pub use stems_bgm::{arrange_four_stem_bgm, build_stem_volume_expr};

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{
        BeatTier, CartridgeSpec, DirectorBlueprint, MediaAtom, MediaMode, Mood, ShotSize,
        SolvedNode, SolvedTimeline, StoryNode, VaultStore,
    };
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("cinecore_audio_{tag}_{uniq}"))
    }

    #[test]
    fn sfx_pack_generates_all_8_valid_wavs_and_respects_custom_override() {
        let dir = tmp_dir("sfx_pack");
        fs::create_dir_all(&dir).unwrap();
        let custom_whoosh = dir.join("whoosh_fast.mp3");
        let custom_bytes = vec![0x49u8; 2048];
        fs::write(&custom_whoosh, &custom_bytes).unwrap();

        let pack = ensure_sfx_pack(&dir).unwrap();
        assert_eq!(pack.files.len(), 11);
        assert_eq!(pack.path_for(SfxKind::WhooshFast).unwrap(), custom_whoosh.as_path());
        assert_eq!(fs::read(&custom_whoosh).unwrap(), custom_bytes);

        for &kind in &SfxKind::ALL {
            let p = pack.path_for(kind).unwrap();
            assert!(p.is_file());
            let data = fs::read(p).unwrap();
            assert!(data.len() > 2000);
            if p.extension().and_then(|e| e.to_str()) == Some("wav") {
                assert_eq!(&data[0..4], b"RIFF");
                assert_eq!(&data[8..12], b"WAVE");
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prosody_analyzer_detects_pauses_and_emphasis_peaks() {
        let sr = 16_000u32;
        let mut pcm: Vec<i16> = Vec::with_capacity((sr * 4) as usize);
        // 0.0 - 1.2s normal speech (~ -16 dBFS -> amplitude ~5200)
        for i in 0..(sr * 12 / 10) {
            let s = ((2.0 * std::f64::consts::PI * 220.0 * (i as f64 / sr as f64)).sin() * 5200.0) as i16;
            pcm.push(s);
        }
        // 1.2 - 1.7s silence pause (500ms)
        pcm.extend(std::iter::repeat(5i16).take((sr / 2) as usize));
        // 1.7 - 2.3s strong emphasis peak (~ -3 dBFS -> amplitude ~22000)
        for i in 0..(sr * 6 / 10) {
            let s = ((2.0 * std::f64::consts::PI * 260.0 * (i as f64 / sr as f64)).sin() * 22_000.0) as i16;
            pcm.push(s);
        }
        // 2.3 - 3.6s normal speech (~ -16 dBFS)
        for i in 0..(sr * 13 / 10) {
            let s = ((2.0 * std::f64::consts::PI * 220.0 * (i as f64 / sr as f64)).sin() * 5200.0) as i16;
            pcm.push(s);
        }

        let prof = analyze_pcm_s16le(&pcm, sr, 20, "synthetic.wav");
        assert!(!prof.pauses.is_empty(), "expected natural breath pause around 1450ms");
        let pw = &prof.pauses[0];
        assert!(pw.mid_ms >= 1300 && pw.mid_ms <= 1650);
        assert!(pw.duration_ms >= 400);
        assert!(!prof.emphasis_peaks.is_empty(), "expected emphasis peak around 1700-2300ms");
        assert!(prof.emphasis_peaks.iter().any(|p| p.time_ms >= 1680 && p.time_ms <= 2350));
    }

    #[test]
    fn prosody_snap_aligns_cuts_with_zero_gap_invariant() {
        let mut bp = DirectorBlueprint {
            project_name: "p".into(),
            video_title: "t".into(),
            watermark_label: "CC".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    id: 1, start_ms: 0, end_ms: 3000, narration: "One".into(), visual_cue: "".into(),
                    tier: BeatTier::Broll, media_mode: MediaMode::Auto, mood: Mood::Neutral,
                    section_number: None, section_title: "".into(), is_hook: false, is_title_card: false,
                    is_section_start: false, lower_third_label: "".into(), required_source_id: None,
                    required_scope: None, required_phase: None, quote_keywords: vec![],
                    required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
                    dense_2fps_action: false, narrative_arc: None, ..Default::default()
                },
                StoryNode {
                    id: 2, start_ms: 3000, end_ms: 6000, narration: "Two".into(), visual_cue: "".into(),
                    tier: BeatTier::Broll, media_mode: MediaMode::Auto, mood: Mood::Neutral,
                    section_number: None, section_title: "".into(), is_hook: false, is_title_card: false,
                    is_section_start: false, lower_third_label: "".into(), required_source_id: None,
                    required_scope: None, required_phase: None, quote_keywords: vec![],
                    required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
                    dense_2fps_action: false, narrative_arc: None, ..Default::default()
                },
            ],
            ..Default::default()
        };
        let prof = VoiceProsodyProfile {
            voice_path: "v.wav".into(),
            duration_ms: 6000,
            frame_ms: 20,
            median_speech_db: -18.0,
            pauses: vec![PauseWindow {
                start_ms: 3050,
                end_ms: 3330,
                mid_ms: 3190,
                duration_ms: 280,
                avg_db: -55.0,
            }],
            emphasis_peaks: vec![],
        };

        let snapped = snap_blueprint_to_prosody(&mut bp, &prof, 280, 1500);
        assert_eq!(snapped, 1);
        assert_eq!(bp.nodes[0].end_ms, 3190);
        assert_eq!(bp.nodes[1].start_ms, 3190);
        assert_eq!(bp.nodes[0].end_ms, bp.nodes[1].start_ms);
    }

    #[test]
    fn sound_plan_adds_music_drops_risers_booms_shutters_with_cooldown() {
        let mk_node = |id, start_ms, end_ms, narr: &str, tier, mood, sec_start| StoryNode {
            id, start_ms, end_ms, narration: narr.into(), visual_cue: "".into(),
            tier, media_mode: MediaMode::Auto, mood,
            section_number: if sec_start { Some(1) } else { None },
            section_title: if sec_start { "Act I".into() } else { "".into() },
            is_hook: false, is_title_card: id == 1, is_section_start: sec_start,
            lower_third_label: "".into(), required_source_id: None, required_scope: None,
            required_phase: None, quote_keywords: vec![], required_scene_id: None,
            preferred_scene_ids: vec![], required_characters: vec![], dense_2fps_action: false,
            narrative_arc: None, ..Default::default()
        };
        let mk_atom = |id: &str, kind: &str, phase: &str| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(), uri: "x".into(),
            kind: kind.into(), phase: phase.into(), start_ms: 0, end_ms: 3000, width: 1920, height: 1080,
            luma: 0.5, motion_energy: 0.1, shot_size: ShotSize::MS, has_lip_flap: false,
            transcript: "".into(), action_caption: "".into(), phash: "0".into(), clean: true,
            tags: vec![], embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0,
            has_corner_bug: false, letterbox_ratio: 0.0, scene_id: "".into(), characters: vec![],
            dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_atom("a1", "video", "then"),
                mk_atom("a2", "photo", "now"),
                mk_atom("a3", "video", "then"),
                mk_atom("a4", "photo", "now"),
            ],
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "p".into(), video_title: "t".into(), cartridge_name: "docu".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(), watermark_label: "CC".into(),
            nodes: vec![
                SolvedNode { node: mk_node(1, 0, 3500, "Intro film story", BeatTier::Broll, Mood::Nostalgic, false), chosen_atom_id: Some("a1".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(2, 3500, 7000, "However the truth was shocking.", BeatTier::Hero, Mood::Tense, false), chosen_atom_id: Some("a2".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(3, 7000, 10500, "Everything fell quiet again.", BeatTier::Broll, Mood::Reflective, false), chosen_atom_id: Some("a3".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(4, 10500, 14000, "Today in 2026 look at this.", BeatTier::Broll, Mood::Neutral, false), chosen_atom_id: Some("a4".into()), top_candidates: vec![], ..Default::default() },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu","bgm_volume":0.20,"show_section_titles":true}"#).unwrap();
        let plan = build_sound_design_plan(&tl, &vault, &spec, None);

        assert_eq!(plan.music_drops.len(), 1);
        assert_eq!(plan.music_drops[0].target_beat_id, 2);
        assert!(plan.bgm_segments.iter().any(|b| b.volume == 0.0));
        assert!(plan.sfx_cues.iter().any(|c| c.kind == SfxKind::RiserTension));
        assert!(plan.sfx_cues.iter().any(|c| c.kind == SfxKind::SubBoom && c.start_ms == 3500));
        assert!(plan.sfx_cues.iter().any(|c| c.kind == SfxKind::CameraShutter && c.beat_id == 4));
    }

    #[test]
    fn comedy_punchline_triggers_silence_and_scratch_while_breathe_stays_quiet() {
        use cinecore_ir::DirectorIntent;
        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![],
            ..Default::default()
        };
        let mut n1 = StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            narration: "Calm setup".into(),
            mood: Mood::Neutral,
            ..Default::default()
        };
        n1.intent = DirectorIntent::HookCuriosity;
        let mut n2 = StoryNode {
            id: 2,
            start_ms: 3000,
            end_ms: 6000,
            narration: "And then the cow stared right back!".into(),
            mood: Mood::Funny,
            ..Default::default()
        };
        n2.intent = DirectorIntent::ComedyPunchline;
        n2.comedy_silence_ms = 550;

        let mut n3 = StoryNode {
            id: 3,
            start_ms: 6000,
            end_ms: 11000,
            narration: "Quiet reflection.".into(),
            mood: Mood::Sad,
            tier: BeatTier::Hero,
            is_section_start: true,
            ..Default::default()
        };
        n3.intent = DirectorIntent::EmotionalBreathe;

        let tl = SolvedTimeline {
            project_name: "p".into(),
            video_title: "v".into(),
            cartridge_name: "c".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: "".into(),
            watermark_label: "W".into(),
            nodes: vec![
                SolvedNode { node: n1, chosen_atom_id: None, top_candidates: vec![], ..Default::default() },
                SolvedNode { node: n2, chosen_atom_id: None, top_candidates: vec![], ..Default::default() },
                SolvedNode { node: n3, chosen_atom_id: None, top_candidates: vec![], ..Default::default() },
            ],
            ..Default::default()
        };
        let cart: CartridgeSpec = serde_json::from_str(r#"{"name":"c","show_section_titles":true}"#).unwrap();
        let plan = build_sound_design_plan(&tl, &vault, &cart, None);

        assert!(plan.music_drops.iter().any(|d| d.target_beat_id == 2 && d.trigger_reason == "comedy_punchline_silence"));
        assert!(plan.sfx_cues.iter().any(|s| s.beat_id == 1 && s.kind == SfxKind::CuriosityDing));
        assert!(plan.sfx_cues.iter().any(|s| s.beat_id == 2 && s.kind == SfxKind::RecordScratch));
        assert!(plan.sfx_cues.iter().all(|s| s.beat_id != 3));
    }

    #[test]
    fn breathing_voice_slices_preserve_zero_pause_and_expand_hero_pauses() {
        let mut bp = DirectorBlueprint {
            nodes: vec![
                StoryNode { id: 1, start_ms: 0, end_ms: 3000, ..Default::default() },
                StoryNode {
                    id: 2, start_ms: 3000, end_ms: 7000,
                    pre_pause_ms: 800, post_pause_ms: 400, ..Default::default()
                },
                StoryNode { id: 3, start_ms: 7000, end_ms: 10000, ..Default::default() },
            ],
            ..Default::default()
        };

        let zero_pause_nodes = vec![
            StoryNode { id: 1, start_ms: 0, end_ms: 3000, ..Default::default() },
            StoryNode { id: 2, start_ms: 3000, end_ms: 7000, ..Default::default() },
        ];
        let single = compute_breathing_voice_slices(&zero_pause_nodes, 10_000);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0], VoiceSlice { source_start_ms: 0, duration_ms: 10_000, timeline_start_ms: 0 });

        let added = apply_breathing_pauses(&mut bp);
        assert_eq!(added, 1200);
        assert_eq!(bp.nodes[1].start_ms, 3000);
        assert_eq!(bp.nodes[1].end_ms, 8200);
        assert_eq!(bp.nodes[2].start_ms, 8200);
        assert_eq!(bp.nodes[2].end_ms, 11200);

        let slices = compute_breathing_voice_slices(&bp.nodes, 10_000);
        assert_eq!(slices.len(), 3);
        assert_eq!(slices[0], VoiceSlice { source_start_ms: 0, duration_ms: 3000, timeline_start_ms: 0 });
        assert_eq!(slices[1], VoiceSlice { source_start_ms: 3000, duration_ms: 4000, timeline_start_ms: 3800 });
        assert_eq!(slices[2], VoiceSlice { source_start_ms: 7000, duration_ms: 3000, timeline_start_ms: 8200 });
    }

    #[test]
    fn test_extract_room_tone_and_carve_bgm_dynamic_eq() {
        let base = tmp_dir("master_v7");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let voice_wav = base.join("voice.wav");
        let bgm_wav = base.join("bgm.wav");
        let room_wav = base.join("room_tone.wav");
        let carved_wav = base.join("bgm_carved.wav");

        // Build 3.0s synthetic voice: [0..1s] 440Hz tone, [1..2s] quiet -54dB 120Hz room tone, [2..3s] 440Hz tone
        let v_ok = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=16000:duration=1",
                "-f", "lavfi", "-i", "sine=frequency=120:sample_rate=16000:duration=1",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=16000:duration=1",
                "-filter_complex", "[1:a]volume=0.002[q];[0:a][q][2:a]concat=n=3:v=0:a=1[out]",
                "-map", "[out]", "-c:a", "pcm_s16le",
            ])
            .arg(&voice_wav)
            .status()
            .unwrap()
            .success();
        assert!(v_ok, "ffmpeg failed creating synthetic voice.wav");

        let b_ok = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:duration=3",
                "-ac", "2", "-c:a", "pcm_s16le",
            ])
            .arg(&bgm_wav)
            .status()
            .unwrap()
            .success();
        assert!(b_ok, "ffmpeg failed creating synthetic bgm.wav");

        let extracted = extract_room_tone_wav(&voice_wav, None, &room_wav).unwrap();
        assert!(extracted, "expected extract_room_tone_wav to find middle 1s quiet pause");
        let room_bytes = fs::read(&room_wav).unwrap();
        assert!(room_bytes.len() > 44 && &room_bytes[0..4] == b"RIFF");

        carve_bgm_dynamic_eq(&bgm_wav, &voice_wav, &carved_wav, -16.0).unwrap();
        let carved_bytes = fs::read(&carved_wav).unwrap();
        assert!(carved_bytes.len() > 44 && &carved_bytes[0..4] == b"RIFF");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_detect_pcm_beats_and_snap_downbeat() {
        // Synthesize 10 seconds @ 16kHz with crisp drum-like impulses every 500ms (120 BPM)
        let sr = 16_000usize;
        let dur_s = 10usize;
        let mut samples = vec![0i16; sr * dur_s];
        for beat in 0..(dur_s * 2) {
            let start = beat * (sr / 2);
            for k in 0..800 {
                if start + k < samples.len() {
                    let decay = (-(k as f64) / 220.0).exp();
                    let val = ((k as f64 * 0.25).sin() * decay * 22000.0) as i16;
                    samples[start + k] = val;
                }
            }
        }
        let grid = detect_pcm_beats(&samples, sr as u32);
        assert!(
            (grid.bpm - 120.0).abs() <= 8.0 || (grid.bpm - 60.0).abs() <= 6.0,
            "Expected ~120 BPM (or half-time 60 BPM), got {:.2}",
            grid.bpm
        );
        assert!(!grid.downbeats_ms.is_empty());
        let first_db = grid.downbeats_ms[0];
        let snapped = snap_time_to_downbeat(first_db.saturating_add(90), &grid, 180);
        assert_eq!(snapped, Some(first_db));
    }

    #[test]
    fn test_foley_pack_synthesis_and_diegetic_matching() {
        let base = tmp_dir("foley_v7");
        let _ = fs::remove_dir_all(&base);
        let pack = ensure_foley_pack(&base).unwrap();
        assert_eq!(pack.files.len(), 8);
        for kind in FoleyKind::ALL {
            let p = pack.path_for(kind).unwrap();
            let bytes = fs::read(p).unwrap();
            assert!(bytes.len() > 44 && &bytes[0..4] == b"RIFF");
        }

        let broll = StoryNode {
            id: 1,
            tier: BeatTier::Broll,
            visual_cue: "empty ocean waves off distant island".into(),
            narration: "Tiếng sóng đại dương vỗ bờ cát".into(),
            ..Default::default()
        };
        let hit = match_diegetic_foley(&broll, None);
        assert!(matches!(hit, Some((FoleyKind::OceanWind, _, _))));

        let doc_node = StoryNode {
            id: 2,
            tier: BeatTier::Hero,
            visual_cue: "leaked classified dossier report on table".into(),
            ..Default::default()
        };
        assert!(matches!(
            match_diegetic_foley(&doc_node, None),
            Some((FoleyKind::PaperRustle, _, _))
        ));

        let quote = StoryNode {
            id: 3,
            tier: BeatTier::Quote,
            visual_cue: "ocean radar screen".into(),
            ..Default::default()
        };
        assert!(match_diegetic_foley(&quote, None).is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn bgm_holds_dominant_mood_per_section_and_merges_contiguous_cues() {
        use cinecore_ir::DirectorIntent;
        let vault = VaultStore::default();
        let mk = |id: usize, st: u64, en: u64, sec: u32, mood: Mood, hook: bool| {
            let mut n = StoryNode {
                id,
                start_ms: st,
                end_ms: en,
                section_number: Some(sec),
                mood,
                is_hook: hook,
                narration: "Narration beat".into(),
                ..Default::default()
            };
            if hook {
                n.intent = DirectorIntent::HookCuriosity;
            }
            SolvedNode { node: n, ..Default::default() }
        };
        // Section 1 is dominated by Tense (18s Tense vs 4s Curious); Section 2 by Warm (12s Warm vs 3s Tense)
        let mut bgm_map = std::collections::HashMap::new();
        bgm_map.insert("tense".into(), "tracks/tense.wav".into());
        bgm_map.insert("curious".into(), "tracks/curious.wav".into());
        bgm_map.insert("warm".into(), "tracks/warm.wav".into());

        let tl = SolvedTimeline {
            project_name: "p".into(),
            video_title: "t".into(),
            cartridge_name: "docu".into(),
            bgm_path: "tracks/tense.wav".into(),
            bgm_by_mood: bgm_map,
            nodes: vec![
                mk(1, 0, 9_000, 1, Mood::Tense, true),
                mk(2, 9_000, 13_000, 1, Mood::Curious, true),
                mk(3, 13_000, 22_000, 1, Mood::Tense, true),
                mk(4, 22_000, 25_000, 2, Mood::Tense, false),
                mk(5, 25_000, 37_000, 2, Mood::Warm, false),
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu","bgm_volume":0.16}"#).unwrap();
        let plan = build_sound_design_plan(&tl, &vault, &spec, None);

        assert_eq!(plan.bgm_segments.len(), 2, "Expected 2 merged section beds, got {:?}", plan.bgm_segments);
        assert_eq!(plan.bgm_segments[0].mood_key, "tense");
        assert_eq!((plan.bgm_segments[0].start_ms, plan.bgm_segments[0].end_ms), (0, 22_000));
        assert_eq!(plan.bgm_segments[1].mood_key, "warm");
        assert_eq!((plan.bgm_segments[1].start_ms, plan.bgm_segments[1].end_ms), (22_000, 37_000));

        // Only opening beat 1 (idx==0) may trigger CuriosityDing even though beats 1..3 all have is_hook=true
        let dings: Vec<_> = plan.sfx_cues.iter().filter(|c| c.kind == SfxKind::CuriosityDing).collect();
        assert_eq!(dings.len(), 1);
        assert_eq!(dings[0].beat_id, 1);
        assert!(dings[0].volume <= 0.20);
    }

    #[test]
    fn audiomap_hard_stops_skip_different_mood_tracks() {
        use cinecore_ir::music::{Interval, MusicStructureMap};
        let vault = VaultStore::default();
        let mut bgm_map = std::collections::HashMap::new();
        bgm_map.insert("tense".into(), r"C:\music\tension.wav".into());
        bgm_map.insert("curious".into(), r"C:\music\investigative.wav".into());

        let tl = SolvedTimeline {
            project_name: "p".into(),
            video_title: "t".into(),
            cartridge_name: "docu".into(),
            bgm_path: r"C:\music\tension.wav".into(),
            bgm_by_mood: bgm_map,
            music_structure: Some(MusicStructureMap {
                path: r"C:\music\investigative.wav".into(),
                hard_stops: vec![Interval { start_ms: 4_000, end_ms: 5_500 }],
                drop_ms: Some(12_000),
                ..Default::default()
            }),
            nodes: vec![
                SolvedNode {
                    node: StoryNode { id: 1, start_ms: 0, end_ms: 10_000, section_number: Some(1), mood: Mood::Tense, ..Default::default() },
                    ..Default::default()
                },
                SolvedNode {
                    node: StoryNode { id: 2, start_ms: 10_000, end_ms: 20_000, section_number: Some(2), mood: Mood::Curious, ..Default::default() },
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu","bgm_volume":0.16}"#).unwrap();
        let plan = build_sound_design_plan(&tl, &vault, &spec, None);

        // Hard stop at 4000..5500 belongs to investigative.wav, NOT tension.wav playing at 0..10s
        assert!(
            plan.bgm_segments.iter().all(|c| c.reason != "music_map_hard_stop" && c.volume > 0.0),
            "Unexpected hard stop on unrelated track: {:?}", plan.bgm_segments
        );
        // Drop at 12_000 DOES overlap curious/investigative.wav at 10..20s -> allowed
        assert!(plan.sfx_cues.iter().any(|c| c.reason == "audiomap_drop" && c.start_ms == 12_000));
    }
}

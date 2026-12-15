pub mod batch;
pub mod html_renderer;
pub mod keyframes;
pub mod planner;
pub mod pro_overlays;
pub mod renderer;
pub mod saliency;
pub mod templates;
pub mod theme_tokens;

pub use html_renderer::{
    complete_video, decode_base64, render_html_preview_strip, render_html_to_video,
    resolve_chrome_bin, HtmlRenderOptions, HtmlRenderReport, WordEvent,
};
pub use keyframes::{make_punch_in_keyframes, make_smart_ken_burns_keyframes};
pub use planner::{
    build_motion_gfx_plan, GfxStats, HtmlGfxCue, KineticCallout, MotionGfxPlan, NewspaperCardCue,
    PunchInCue, SplitScreenCue,
};
pub use renderer::{
    render_gfx_plan_assets, render_newspaper_evidence_card, render_then_now_split_screen,
};
pub use saliency::{detect_image_focal_point, FocalPoint};
pub use templates::render_template_html;
pub use theme_tokens::{resolve_theme_name, theme_tokens, ThemeTokens};

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_audio::{EmphasisPeak, VoiceProsodyProfile};
    use cinecore_hunter::{ArticleEvidence, UniversalHuntIndex};
    use cinecore_ir::{
        BeatTier, CartridgeSpec, MediaAtom, MediaMode, Mood, ShotSize, SolvedNode,
        SolvedTimeline, StoryNode, VaultStore,
    };
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn planner_builds_split_screens_newspaper_cards_callouts_and_punch_ins() {
        let base = std::env::temp_dir().join("cinecore_gfx_planner_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let f_then = base.join("then.jpg");
        let f_now = base.join("now.jpg");
        fs::write(&f_then, b"then").unwrap();
        fs::write(&f_now, b"now").unwrap();

        let mk_atom = |id: &str, phase: &str, uri: &std::path::Path| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(),
            uri: uri.to_string_lossy().to_string(), kind: "photo".into(), phase: phase.into(),
            start_ms: 0, end_ms: 0, width: 1280, height: 720, luma: 0.5, motion_energy: 0.0,
            shot_size: ShotSize::MS, has_lip_flap: false, transcript: "".into(),
            action_caption: "".into(), phash: "0".into(), clean: true, tags: vec!["char_01".into()],
            embedding: vec![1.0], thumb_path: "".into(), crop_zoom: 1.0, has_corner_bug: false,
            letterbox_ratio: 0.0, scene_id: "".into(), characters: vec![], dense_labels: vec![],
            virtual_url: None,
            scene_card: None,
            ..Default::default()
        };
        let mk_node = |id, start_ms, end_ms, narr: &str, phase: &str, tier, mood| StoryNode {
            id, start_ms, end_ms, narration: narr.into(), visual_cue: "".into(),
            tier, media_mode: MediaMode::Photo, mood,
            section_number: Some(1), section_title: "Christian Bale".into(), is_hook: false,
            is_title_card: false, is_section_start: false, lower_third_label: "".into(),
            required_source_id: None, required_scope: Some("char_01".into()),
            required_phase: Some(phase.into()), quote_keywords: vec![], required_scene_id: None,
            preferred_scene_ids: vec![], required_characters: vec![], dense_2fps_action: false,
            narrative_arc: None, ..Default::default()
        };

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_atom("a_then", "then", &f_then),
                mk_atom("a_now", "now", &f_now),
                mk_atom("a_stat", "then", &f_then),
                mk_atom("a_news", "then", &f_then),
            ],
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "GfxTest".into(), video_title: "GfxTest".into(),
            cartridge_name: "top15_docu".into(), voice_path: "".into(), srt_path: "".into(),
            bgm_path: "".into(), watermark_label: "CC".into(),
            nodes: vec![
                SolvedNode { node: mk_node(1, 0, 3000, "In his early days.", "then", BeatTier::Broll, Mood::Nostalgic), chosen_atom_id: Some("a_then".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(2, 3000, 6500, "Today look at Christian Bale.", "now", BeatTier::Hero, Mood::Reflective), chosen_atom_id: Some("a_now".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(3, 6500, 10000, "He dropped 62 pounds for that intense film role.", "then", BeatTier::Hero, Mood::Tense), chosen_atom_id: Some("a_stat".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(4, 10000, 13500, "Reports about Bale Machinist transformation stunned critics.", "then", BeatTier::Broll, Mood::Neutral), chosen_atom_id: Some("a_news".into()), top_candidates: vec![], ..Default::default() },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
        let prosody = VoiceProsodyProfile {
            voice_path: "v.wav".into(), duration_ms: 13500, frame_ms: 20, median_speech_db: -20.0,
            pauses: vec![],
            emphasis_peaks: vec![EmphasisPeak { time_ms: 7200, peak_db: -12.0, delta_db: 8.0 }],
        };
        let hunt = UniversalHuntIndex {
            mode: "zero_key".into(), active_providers: vec![], queries: vec![],
            evidences: vec![ArticleEvidence {
                url: "https://news.example.org/bale".into(),
                domain: "news.example.org".into(),
                headline: "Bale Machinist transformation stunned audiences".into(),
                published_date: "2026-11-01".into(),
                snippet: "Critics praised his dedication.".into(),
                lead_image_url: "".into(), extra_images: vec![], video_urls: vec![],
            }],
            candidates: vec![],
        };

        let plan = build_motion_gfx_plan(&tl, &vault, &spec, Some(&prosody), Some(&hunt));
        assert_eq!(plan.split_screens.len(), 1);
        assert_eq!(plan.split_screens[0].beat_id, 2);
        assert_eq!(plan.newspaper_cards.len(), 1);
        assert_eq!(plan.newspaper_cards[0].beat_id, 4);
        assert_eq!(plan.kinetic_callouts.len(), 1);
        assert_eq!(plan.kinetic_callouts[0].text, "62 POUNDS");
        assert_eq!(plan.punch_ins.len(), 1);
        assert_eq!(plan.punch_ins[0].beat_id, 3);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn renderer_outputs_valid_1080p_split_screen_and_newspaper_card_mp4s() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_gfx_render_{uniq}"));
        fs::create_dir_all(&dir).unwrap();
        let left = dir.join("left.jpg");
        let right = dir.join("right.jpg");

        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:d=1", "-frames:v", "1"])
            .arg(&left).status().unwrap().success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "mandelbrot=s=640x360", "-frames:v", "1"])
            .arg(&right).status().unwrap().success());

        let split_mp4 = dir.join("split.mp4");
        render_then_now_split_screen(
            &SplitScreenCue {
                beat_id: 2, start_ms: 3000, duration_ms: 2200,
                subject_label: "Christian Bale".into(),
                then_uri: left.to_string_lossy().to_string(), then_start_ms: 0,
                now_uri: right.to_string_lossy().to_string(), now_start_ms: 0,
                left_badge: "THEN".into(), right_badge: "NOW".into(),
                rendered_path: String::new(),
            },
            &split_mp4,
        ).unwrap();
        assert!(fs::metadata(&split_mp4).unwrap().len() > 15_000);

        let card_mp4 = dir.join("card.mp4");
        render_newspaper_evidence_card(
            &NewspaperCardCue {
                beat_id: 4, start_ms: 10000, duration_ms: 2200,
                domain: "bbc.co.uk".into(),
                headline: "Court Documents Reveal Major New Testimony in Shocking Case".into(),
                published_date: "2026-10-15".into(),
                snippet: "Verified investigative coverage.".into(),
                highlight_phrase: "Major New Testimony".into(),
                rendered_path: String::new(),
            },
            &card_mp4,
        ).unwrap();
        assert!(fs::metadata(&card_mp4).unwrap().len() > 15_000);

        for f in [&split_mp4, &card_mp4] {
            let probe = Command::new("ffprobe")
                .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0"])
                .arg(f)
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "1920,1080");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_renderer_renders_1080p_stat_bar_mp4_via_pure_rust_cdp() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_html_gfx_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let data = serde_json::json!({
            "title": "PURE RUST HTML5 ENGINE",
            "subtitle": "Headless CDP + FFmpeg Pipe",
            "source": "CINECORE 5.0 TEST",
            "unit": "%",
            "bars": [
                { "label": "Legacy B-Roll", "value": 42, "accent": false },
                { "label": "CineCore 5.0 GFX", "value": 98, "accent": true }
            ]
        });
        let html = render_template_html("stat_bar", &data, false).unwrap();
        let html_path = dir.join("stat_bar.html");
        fs::write(&html_path, html).unwrap();

        let out_mp4 = dir.join("stat_bar.mp4");
        let rep = render_html_to_video(
            &html_path,
            &out_mp4,
            &HtmlRenderOptions {
                width: 1920,
                height: 1080,
                fps: 30,
                duration_s: 1.0,
                transparent: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.frames, 30);
        assert!(complete_video(&out_mp4, 1.0, 30));
        assert!(!complete_video(&out_mp4, 1.25, 30));
        assert!(fs::metadata(&out_mp4).unwrap().len() > 20_000);

        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(&out_mp4)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "1920,1080");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn templates_generate_valid_unicode_html_for_all_7_templates() {
        let cases: Vec<(&str, serde_json::Value)> = vec![
            (
                "stat_bar",
                serde_json::json!({
                    "title": "THỐNG KÊ CHUYỂN ĐỔI",
                    "bars": [{"label": "2024", "value": 42}, {"label": "2026", "value": 95}]
                }),
            ),
            (
                "timeline",
                serde_json::json!({
                    "title": "DÒNG THỜI GIAN",
                    "events": [{"year": "2022", "label": "Khởi phát"}, {"year": "2025", "label": "Bùng nổ"}]
                }),
            ),
            (
                "quote_card",
                serde_json::json!({"quote": "Sự thật không thể che giấu.", "author": "Nhân chứng", "outlet": "HỒ SƠ"}),
            ),
            (
                "comparison",
                serde_json::json!({"title": "SO SÁNH", "left_label": "Trước", "left_value": "10%", "right_label": "Sau", "right_value": "90%"}),
            ),
            (
                "map_route",
                serde_json::json!({
                    "title": "TUYẾN ĐƯỜNG BIÊN GIỚI",
                    "stops": [
                        {"label": "Hà Nội", "sub": "Khởi hành", "x": 18, "y": 60, "accent": false},
                        {"label": "Bavet / 東京", "sub": "Trung chuyển", "x": 54, "y": 30, "accent": false},
                        {"label": "Myawaddy", "sub": "Điểm cuối", "x": 85, "y": 58, "accent": true}
                    ]
                }),
            ),
            (
                "headline_card",
                serde_json::json!({
                    "outlet": "BÁO ĐIỀU TRA",
                    "date": "12/2026",
                    "headline": "Phanh phui ĐƯỜNG DÂY LỪA ĐẢO xuyên biên giới",
                    "snippet": "Nhiều nạn nhân được giải cứu tại cửa khẩu.",
                    "highlight": "đường dây lừa đảo"
                }),
            ),
            (
                "kinetic_metaphor",
                serde_json::json!({
                    "kicker": "THÔNG ĐIỆP CỐT LÕI",
                    "lines": ["Khi niềm tin bị lợi dụng,", "mỗi cú nhấp chuột", "đều là cái bẫy."],
                    "emphasis_index": 2,
                    "subtext": "الدليل الرقمي — 証拠"
                }),
            ),
        ];

        for (tpl, payload) in cases {
            let html = render_template_html(tpl, &payload, false).unwrap();
            assert!(html.contains("window.renderFrame"), "missing renderFrame in {tpl}");
            assert!(html.contains("<!DOCTYPE html>"), "invalid html in {tpl}");
        }

        let hl_html = render_template_html(
            "evidence",
            &serde_json::json!({
                "headline": "Phanh phui ĐƯỜNG DÂY LỪA ĐẢO xuyên biên giới",
                "highlight": "đường dây lừa đảo"
            }),
            true,
        )
        .unwrap();
        assert!(hl_html.contains("<span class=\"hl-sweep\">ĐƯỜNG DÂY LỪA ĐẢO</span>"));
        assert!(hl_html.contains("background: transparent;"));

        let map_alias = render_template_html(
            "route",
            &serde_json::json!({"title": "Hà Nội -> Bavet / 東京 / القاهرة"}),
            false,
        )
        .unwrap();
        assert!(map_alias.contains("Hà Nội -&gt; Bavet / 東京 / القاهرة"));
    }
}

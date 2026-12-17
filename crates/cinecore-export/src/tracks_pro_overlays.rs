use super::*;
use cinecore_gfx::{
    render_html_to_video, render_template_html, HtmlRenderOptions, WordEvent,
};
use cinecore_ir::StoryNode;

pub(super) struct AspectCanvas {
    pub eff_aspect: &'static str,
    pub width: u32,
    pub height: u32,
    pub ratio_tag: &'static str,
}

pub(super) fn resolve_canvas_aspect(opt_aspect: &str, tl_aspect: &str) -> AspectCanvas {
    let raw = if !opt_aspect.trim().is_empty() {
        opt_aspect.trim()
    } else {
        tl_aspect.trim()
    };
    let is_vertical = matches!(
        raw.to_ascii_lowercase().as_str(),
        "9:16" | "vertical" | "shorts" | "portrait"
    );
    if is_vertical {
        AspectCanvas {
            eff_aspect: "9:16",
            width: 1080,
            height: 1920,
            ratio_tag: "9:16",
        }
    } else {
        AspectCanvas {
            eff_aspect: "16:9",
            width: 1920,
            height: 1080,
            ratio_tag: "original",
        }
    }
}

pub(super) fn render_pro_2d_cached(
    pro_overlays_dir: &Path,
    canvas: &AspectCanvas,
    eff_theme: &str,
    tpl: &str,
    mut data: Value,
    custom_theme: Option<&str>,
    dur_ms: u64,
    word_events: Vec<WordEvent>,
    tag: &str,
) -> Option<String> {
    if let Some(obj) = data.as_object_mut() {
        if !obj.contains_key("aspect") {
            obj.insert("aspect".into(), json!(canvas.eff_aspect));
        }
        let th = custom_theme
            .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("auto"))
            .unwrap_or(eff_theme);
        if !obj.contains_key("theme") {
            obj.insert("theme".into(), json!(th));
        }
    }
    let key_blob = format!(
        "word-clock-v2:{}:{}:{}:{}:{}x{}:{}:{}",
        tpl,
        data,
        dur_ms,
        canvas.eff_aspect,
        canvas.width,
        canvas.height,
        serde_json::to_string(&word_events).ok()?,
        tag
    );
    let kh = stable_hash_str(&key_blob);
    let out_webm = pro_overlays_dir.join(format!("{tag}_{kh:016x}.webm"));
    if out_webm.is_file() {
        return Some(out_webm.to_string_lossy().to_string());
    }
    let html = render_template_html(tpl, &data, true).ok()?;
    let _ = fs::create_dir_all(pro_overlays_dir);
    let html_p = pro_overlays_dir.join(format!("{tag}_{kh:016x}.html"));
    if fs::write(&html_p, html).is_err() {
        return None;
    }
    render_html_to_video(
        &html_p,
        &out_webm,
        &HtmlRenderOptions {
            width: canvas.width,
            height: canvas.height,
            fps: 24,
            duration_s: (dur_ms as f64 / 1000.0).clamp(0.8, 20.0),
            transparent: true,
            word_events,
        },
    )
    .ok()
    .filter(|_| out_webm.is_file())
    .map(|_| out_webm.to_string_lossy().to_string())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_node_pro_overlays(
    n: &StoryNode,
    cartridge: &CartridgeSpec,
    opts: &CapCutExportOptions,
    canvas: &AspectCanvas,
    eff_theme: &str,
    pro_overlays_dir: &Path,
    pending_sam2_overlays: &mut Vec<(u64, u64, String)>,
    pending_kinetic_captions: &mut Vec<(u64, u64, String)>,
    upgraded_l3_beats: &mut HashSet<usize>,
    animate_caption: bool,
) -> bool {
    let words_current=n.word_clock_current();
    let we: Vec<WordEvent> = n.words.iter().filter(|_|words_current)
        .map(|w| WordEvent {
            word: w.word.clone(),
            start_ms: w.start_ms,
            end_ms: w.end_ms,
        })
        .collect();

    if opts.pro_overlays && !n.channel.eq_ignore_ascii_case("gfx") {
        for (o_idx, oe) in n.overlay_elements.iter().enumerate() {
            if oe.template.trim().is_empty() {
                continue;
            }
            let st_ms = n.start_ms.saturating_add(oe.start_offset_ms);
            let room=n.end_ms.saturating_sub(st_ms);
            let du_ms=oe.duration_ms.unwrap_or(room).min(room);
            if du_ms==0{continue;}
            let data_val = if oe.data.is_object() {
                oe.data.clone()
            } else {
                json!({})
            };
            if let Some(p_webm) = render_pro_2d_cached(
                pro_overlays_dir,
                canvas,
                eff_theme,
                &oe.template,
                data_val,
                oe.theme.as_deref(),
                du_ms,
                we.iter().filter_map(|w| {
                    let lo = w.start_ms.saturating_sub(oe.start_offset_ms).min(du_ms);
                    let hi = w.end_ms.saturating_sub(oe.start_offset_ms).min(du_ms);
                    (hi > lo).then(|| WordEvent { word: w.word.clone(), start_ms: lo, end_ms: hi })
                }).collect(),
                &format!("b{:03}_oe{}", n.id, o_idx),
            ) {
                pending_sam2_overlays.push((st_ms, du_ms, p_webm));
            }
        }
        if cartridge.show_lower_thirds
            && !n.lower_third_label.is_empty()
            && !n.is_section_start
            && !n.reserves_picture() && !opts.kinetic_captions
        {
            let l3_dur = n.duration_ms().min(3200);
            if let Some(l3_webm) = render_pro_2d_cached(
                pro_overlays_dir,
                canvas,
                eff_theme,
                "lower_third_pro",
                json!({
                    "badge": if n.section_title.is_empty() { "BRIEF" } else { n.section_title.as_str() },
                    "title": n.lower_third_label,
                    "subtitle": "",
                }),
                None,
                l3_dur,
                Vec::new(),
                &format!("b{:03}_l3", n.id),
            ) {
                pending_sam2_overlays.push((n.start_ms, l3_dur, l3_webm));
                upgraded_l3_beats.insert(n.id);
            }
        }
    }

    if animate_caption && n.duration_ms()<=20_000 {
        let cap_dur=n.duration_ms();
        if let Some(cap_webm) = render_pro_2d_cached(
            pro_overlays_dir,
            canvas,
            eff_theme,
            "kinetic_caption",
            json!({
                "text": n.narration,
            }),
            None,
            cap_dur,
            we,
            &format!("b{:03}_cap", n.id),
        ) {
            pending_kinetic_captions.push((n.start_ms, cap_dur, cap_webm));
            return true;
        }
    }
    false
}

pub(super) fn build_v6_caption_segments<F>(
    pending_kinetic_captions: Vec<(u64, u64, String)>,
    total_end_us: u64,
    get_or_add_visual: &mut F,
    mut attach_refs: impl FnMut() -> Vec<String>,
) -> Result<Vec<Value>>
where
    F: FnMut(&Path, bool) -> Result<(String, u64, u32, u32, bool)>,
{
    let mut segs = Vec::new();
    let mut prev_v6_end_us = 0u64;
    for (st_ms, du_ms, path_str) in pending_kinetic_captions {
        let st_us = st_ms * MS_TO_US;
        if st_us >= total_end_us || st_us < prev_v6_end_us || !Path::new(&path_str).is_file() {
            continue;
        }
        let (cid, cdur_us, _, _, _) = get_or_add_visual(Path::new(&path_str), false)?;
        let td = (du_ms * MS_TO_US).min(cdur_us).min(total_end_us - st_us);
        if td == 0 {
            continue;
        }
        let refs = attach_refs();
        segs.push(make_video_segment(
            &cid,
            st_us,
            td,
            0,
            td,
            0.0,
            1.0,
            1.0,
            Vec::new(),
            refs,
        ));
        prev_v6_end_us = st_us + td;
    }
    Ok(segs)
}

use super::*;

pub(super) fn make_video_material(
    path: &Path,
    width: u32,
    height: u32,
    duration_us: u64,
    is_photo: bool,
    has_audio: bool,
) -> Value {
    let mid = new_id();
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let abs_str = abs.to_string_lossy().replace("\\\\?\\", "");
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("media")
        .to_string();
    json!({
        "id": mid,
        "unique_id": "",
        "type": if is_photo { "photo" } else { "video" },
        "duration": duration_us,
        "path": abs_str,
        "media_path": "",
        "local_id": "",
        "has_audio": has_audio && !is_photo,
        "width": width.max(64),
        "height": height.max(64),
        "category_id": "",
        "category_name": "local",
        "material_id": mid,
        "material_name": name,
        "material_url": "",
        "crop": { "upper_left_x": 0.0, "upper_left_y": 0.0, "upper_right_x": 1.0, "upper_right_y": 0.0, "lower_left_x": 0.0, "lower_left_y": 1.0, "lower_right_x": 1.0, "lower_right_y": 1.0 },
        "crop_ratio": "free",
        "audio_fade": null,
        "crop_scale": 1.0,
        "extra_type_option": 0,
        "source": 0,
        "source_platform": 0,
        "formula_id": "",
        "check_flag": 63487,
        "aigc_type": "none",
        "is_copyright": false
    })
}

pub(super) fn make_dissolve_transition(duration_us: u64) -> Value {
    json!({
        "id": new_id(),
        "name": "叠化",
        "type": "transition",
        "effect_id": "6724722130396647949",
        "resource_id": "6724722130396647949",
        "duration": duration_us,
        "is_overlap": true,
        "category_id": "",
        "category_name": "叠化"
    })
}

pub(super) fn make_scm() -> Value {
    json!({ "id": new_id(), "type": "", "audio_channel_mapping": 0, "is_config_open": false })
}
pub(super) fn make_vocal() -> Value {
    json!({ "id": new_id(), "type": "vocal_separation", "choice": 0, "production_path": "", "time_range": null })
}
pub(super) fn make_color() -> Value {
    json!({ "id": new_id(), "type": "material_color", "gradient_angle": 90.0, "gradient_colors": [], "gradient_percents": [], "gradient_type": "", "is_color_gradient": false, "solid_color": "" })
}
pub(super) fn make_canvas(blur: Option<f64>) -> Value {
    match blur {
        Some(b) => {
            json!({ "id": new_id(), "type": "canvas_blur", "blur": b, "color": "", "image": "", "image_name": "", "source_platform": 0 })
        }
        None => {
            json!({ "id": new_id(), "type": "canvas_color", "blur": 0.0, "color": "#00000000", "image": "", "image_name": "", "source_platform": 0 })
        }
    }
}

pub(super) fn make_video_segment(
    mat_id: &str,
    ts: u64,
    td: u64,
    ss: u64,
    sd: u64,
    vol: f64,
    alpha: f64,
    scale: f64,
    common_keyframes: Vec<Value>,
    refs: Vec<String>,
) -> Value {
    make_video_segment_with_offset(
        mat_id, ts, td, ss, sd, vol, alpha, scale, 0.0, 0.0, common_keyframes, refs,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_video_segment_with_offset(
    mat_id: &str,
    ts: u64,
    td: u64,
    ss: u64,
    sd: u64,
    vol: f64,
    alpha: f64,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    common_keyframes: Vec<Value>,
    refs: Vec<String>,
) -> Value {
    let safe_scale = if scale.is_finite() { scale.clamp(1.0, 1.85) } else { 1.0 };
    let max_shift = (safe_scale - 1.0).max(0.0);
    let ox = if offset_x.is_finite() { offset_x.clamp(-max_shift, max_shift) } else { 0.0 };
    let oy = if offset_y.is_finite() { offset_y.clamp(-max_shift, max_shift) } else { 0.0 };
    let has_scale_kf = common_keyframes.iter().any(|k| {
        k.get("property_type")
            .and_then(|v| v.as_str())
            .map(|s| s.starts_with("KFTypeScale"))
            .unwrap_or(false)
    });
    let uniform_scale = if has_scale_kf {
        json!({ "on": false, "value": 1.0 })
    } else {
        json!({ "on": true, "value": safe_scale })
    };
    json!({
        "id": new_id(), "material_id": mat_id,
        "source_timerange": { "start": ss, "duration": sd },
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "desc": "", "state": 0, "speed": 1.0, "is_loop": false, "is_tone_modify": false, "reverse": false,
        "intensifies_audio": false, "cartoon": false, "volume": vol, "last_nonzero_volume": 1.0,
        "clip": { "scale": { "x": safe_scale, "y": safe_scale }, "rotation": 0.0, "transform": { "x": ox, "y": oy }, "flip": { "vertical": false, "horizontal": false }, "alpha": alpha },
        "uniform_scale": uniform_scale, "extra_material_refs": refs, "render_index": 0,
        "keyframe_refs": [], "enable_lut": true, "enable_adjust": true, "enable_hsl": true, "visible": true,
        "group_id": "", "track_render_index": 0, "track_attribute": 0, "is_placeholder": false,
        "template_id": "", "template_scene": "default", "common_keyframes": common_keyframes, "source": "segmentsourcenormal"
    })
}

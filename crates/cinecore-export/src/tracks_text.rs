use super::*;

pub(super) fn make_text_material(
    text: &str,
    font_size: f64,
    color_rgb: [f64; 3],
    bold: bool,
    align: i32,
) -> Value {
    let mid = new_id();
    let content_json = json!({
        "styles": [{
            "fill": { "alpha": 1.0, "content": { "render_type": "solid", "solid": { "alpha": 1.0, "color": color_rgb } } },
            "font": { "id": "", "path": "" },
            "size": font_size,
            "bold": bold,
            "range": [0, text.chars().count()]
        }],
        "text": text
    });
    json!({
        "id": mid,
        "type": "text",
        "content": content_json.to_string(),
        "alignment": align,
        "bold_width": if bold { 0.008 } else { 0.0 },
        "font_size": font_size,
        "global_alpha": 1.0,
        "check_flag": 7
    })
}

pub(super) fn make_text_segment(mat_id: &str, ts: u64, td: u64, x: f64, y: f64) -> Value {
    json!({
        "id": new_id(), "material_id": mat_id,
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "clip": { "scale": { "x": 1.0, "y": 1.0 }, "rotation": 0.0, "transform": { "x": x, "y": y }, "flip": { "vertical": false, "horizontal": false }, "alpha": 1.0 },
        "uniform_scale": { "on": true, "value": 1.0 }, "extra_material_refs": [], "visible": true,
        "render_index": 14000, "track_render_index": 0, "track_attribute": 0, "is_placeholder": false, "common_keyframes": []
    })
}

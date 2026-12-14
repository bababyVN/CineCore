use super::*;

pub(super) fn make_audio_material(path: &Path, duration_us: u64) -> Value {
    let mid = new_id();
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let abs_str = abs.to_string_lossy().replace("\\\\?\\", "");
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio")
        .to_string();
    json!({
        "id": mid,
        "type": "extract_music",
        "path": abs_str,
        "name": name,
        "duration": duration_us,
        "category_id": "",
        "category_name": "local",
        "music_id": mid,
        "source_platform": 0,
        "check_flag": 1
    })
}

pub(super) fn make_audio_segment(
    mat_id: &str,
    ts: u64,
    td: u64,
    ss: u64,
    vol: f64,
    refs: Vec<String>,
) -> Value {
    json!({
        "id": new_id(), "material_id": mat_id,
        "source_timerange": { "start": ss, "duration": td },
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "speed": 1.0, "volume": vol, "last_nonzero_volume": 1.0, "extra_material_refs": refs,
        "visible": true, "render_index": 0, "track_render_index": 0, "track_attribute": 0,
        "is_placeholder": false, "common_keyframes": [], "source": "segmentsourcenormal"
    })
}

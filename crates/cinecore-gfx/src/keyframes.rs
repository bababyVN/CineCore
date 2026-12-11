use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static KF_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_hex32() -> String {
    let n = KF_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("cc30000000000000{:016x}", n)
}

/// Build smooth CapCut KFTypeScaleX + KFTypeScaleY emphasis punch-in keyframes.
/// Quickly ramps up over 180ms to `base_scale * peak_scale`, holds, then eases toward rest.
pub fn make_punch_in_keyframes(
    dur_us: u64,
    base_scale: f64,
    peak_scale: f64,
    hold_us: u64,
) -> Vec<Value> {
    let safe_dur = dur_us.max(600_000);
    let t_peak = 180_000u64.min(safe_dur / 3);
    let t_hold = (t_peak + hold_us).min((safe_dur * 4) / 5);
    let s0 = base_scale;
    let s_peak = (base_scale * peak_scale).clamp(1.01, 1.45);
    let s_tail = base_scale * (1.0 + (peak_scale - 1.0) * 0.42);

    let build_axis = |prop: &str| {
        json!({
            "id": next_hex32(),
            "property_type": prop,
            "keyframe_list": [
                {
                    "id": next_hex32(), "time_offset": 0, "values": [s0],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                },
                {
                    "id": next_hex32(), "time_offset": t_peak, "values": [s_peak],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                },
                {
                    "id": next_hex32(), "time_offset": t_hold, "values": [s_peak],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                },
                {
                    "id": next_hex32(), "time_offset": safe_dur, "values": [s_tail],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                }
            ]
        })
    };

    vec![build_axis("KFTypeScaleX"), build_axis("KFTypeScaleY")]
}

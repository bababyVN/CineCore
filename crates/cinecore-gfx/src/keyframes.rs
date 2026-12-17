use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static KF_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_hex32() -> String {
    let n = KF_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("cc30000000000000{:016x}", n)
}

fn snap_kf_end_us(safe_dur: u64) -> u64 {
    let frame = 33_333u64;
    if safe_dur > frame * 2 {
        ((safe_dur / frame).saturating_sub(1)) * frame
    } else {
        safe_dur
    }
}

/// Build smooth CapCut KFTypeScaleX + KFTypeScaleY subtle slow push-in keyframes.
/// Gently pushes from `base_scale` to `base_scale * peak_scale.min(1.06)` without jarring snap/shrink jumps.
pub fn make_punch_in_keyframes(
    dur_us: u64,
    base_scale: f64,
    peak_scale: f64,
    hold_us: u64,
) -> Vec<Value> {
    if dur_us<100_000{return Vec::new();}
    let end_t=snap_kf_end_us(dur_us).min(dur_us.saturating_sub(hold_us).max(100_000));
    let s0 = base_scale.clamp(1.0, 1.85);
    let factor = peak_scale.clamp(1.02, 1.06);
    let s1 = (s0 * factor).clamp(1.02, 1.96);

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
                    "id": next_hex32(), "time_offset": end_t, "values": [s1],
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

/// Build smooth face/subject-aware Ken Burns keyframes (ScaleX/ScaleY + PositionX/PositionY)
/// that zoom/pan toward `(focal_x, focal_y)` in normalized `[0..1]` image coordinates while
/// guaranteeing zero exposed borders inside the CapCut viewport.
pub fn make_smart_ken_burns_keyframes(
    dur_us: u64,
    zoom_in: bool,
    base_scale: f64,
    focal_x: f64,
    focal_y: f64,
) -> Vec<Value> {
    let safe_dur = dur_us.max(600_000);
    let end_t = snap_kf_end_us(safe_dur);
    let safe_base = base_scale.clamp(1.0, 1.85);
    let s_lo = (safe_base * 1.03).clamp(1.03, 1.88);
    let s_hi = (safe_base * 1.12).clamp(s_lo + 0.03, 1.98);
    let (s0, s1) = if zoom_in { (s_lo, s_hi) } else { (s_hi, s_lo) };

    let fx = focal_x.clamp(0.15, 0.85);
    let fy = focal_y.clamp(0.15, 0.85);

    // CapCut coords: +X moves image right (reveals left subject), +Y moves image up; -Y moves image down (reveals top face).
    let raw_tx = (0.5 - fx) * 0.90;
    let raw_ty = (fy - 0.5) * 0.90;

    let max_shift_lo = ((s_lo - 1.0) * 0.45).clamp(0.0, 0.16);
    let max_shift_hi = ((s_hi - 1.0) * 0.45).clamp(0.0, 0.22);

    let (tx0, ty0, tx1, ty1) = if zoom_in {
        (
            (raw_tx * 0.35).clamp(-max_shift_lo, max_shift_lo),
            (raw_ty * 0.35).clamp(-max_shift_lo, max_shift_lo),
            raw_tx.clamp(-max_shift_hi, max_shift_hi),
            raw_ty.clamp(-max_shift_hi, max_shift_hi),
        )
    } else {
        (
            raw_tx.clamp(-max_shift_hi, max_shift_hi),
            raw_ty.clamp(-max_shift_hi, max_shift_hi),
            (raw_tx * 0.35).clamp(-max_shift_lo, max_shift_lo),
            (raw_ty * 0.35).clamp(-max_shift_lo, max_shift_lo),
        )
    };

    let build_track = |prop: &str, v0: f64, v1: f64| {
        json!({
            "id": next_hex32(),
            "property_type": prop,
            "keyframe_list": [
                {
                    "id": next_hex32(), "time_offset": 0, "values": [v0],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                },
                {
                    "id": next_hex32(), "time_offset": end_t, "values": [v1],
                    "curveType": "Line",
                    "left_control": { "x": 0.0, "y": 0.0 },
                    "right_control": { "x": 0.0, "y": 0.0 },
                    "string_value": ""
                }
            ]
        })
    };

    vec![
        build_track("KFTypeScaleX", s0, s1),
        build_track("KFTypeScaleY", s0, s1),
        build_track("KFTypePositionX", tx0, tx1),
        build_track("KFTypePositionY", ty0, ty1),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editorial_push_arrives_on_emphasis_and_holds(){
        let axes=make_punch_in_keyframes(3200000,1.,1.04,1700000);
        assert_eq!(axes.len(),2);
        for axis in axes{assert_eq!(axis["keyframe_list"][1]["time_offset"],1500000);}
    }

    #[test]
    fn smart_ken_burns_keeps_top_face_framed_within_safe_margin() {
        let kfs = make_smart_ken_burns_keyframes(4_000_000, true, 1.0, 0.50, 0.25);
        assert_eq!(kfs.len(), 4);
        let props: Vec<&str> = kfs
            .iter()
            .filter_map(|v| v["property_type"].as_str())
            .collect();
        assert_eq!(
            props,
            vec!["KFTypeScaleX", "KFTypeScaleY", "KFTypePositionX", "KFTypePositionY"]
        );
        let pos_y_end = kfs[3]["keyframe_list"][1]["values"][0].as_f64().unwrap();
        assert!(pos_y_end < -0.02 && pos_y_end >= -0.22, "Expected negative Y shift within safe bound, got {pos_y_end}");
    }
}

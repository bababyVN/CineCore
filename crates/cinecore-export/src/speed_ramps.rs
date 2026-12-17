use super::*;

pub(super) fn make_speed_with(speed: f64) -> Value {
    json!({ "id": new_id(), "type": "speed", "mode": 0, "speed": speed, "curve_speed": null })
}

pub(super) fn make_speed_with_profile(
    profile: SpeedProfile,
    speed_override: Option<f64>,
) -> (Value, f64) {
    if let Some(spd) = speed_override {
        return (make_speed_with(spd), spd);
    }
    match profile {
        SpeedProfile::RampIn => {
            let eff = profile.rate();
            let val = json!({
                "id": new_id(),
                "type": "speed",
                "mode": 1,
                "speed": eff,
                "curve_speed": {
                    "id": new_id(),
                    "name": "RampIn",
                    "type": "curve_speed",
                    "speed_points": [
                        { "x": 0.0, "y": 1.8 },
                        { "x": 0.35, "y": 1.0 },
                        { "x": 1.0, "y": 1.0 }
                    ]
                }
            });
            (val, eff)
        }
        SpeedProfile::ImpactSlowMo => {
            let eff = profile.rate();
            let val = json!({
                "id": new_id(),
                "type": "speed",
                "mode": 1,
                "speed": eff,
                "curve_speed": {
                    "id": new_id(),
                    "name": "ImpactSlowMo",
                    "type": "curve_speed",
                    "speed_points": [
                        { "x": 0.0, "y": 1.5 },
                        { "x": 0.35, "y": 0.65 },
                        { "x": 0.75, "y": 0.65 },
                        { "x": 1.0, "y": 1.0 }
                    ]
                }
            });
            (val, eff)
        }
        SpeedProfile::FastMontage => {
            let eff = profile.rate();
            (make_speed_with(eff), eff)
        }
        SpeedProfile::Normal => (make_speed_with(1.0), 1.0),
    }
}
pub(super) fn make_speed() -> Value {
    make_speed_with(1.0)
}

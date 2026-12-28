"""Validate the voice and text/GFX contract before a render.

This is a small planning gate. It does not render or score aesthetics.
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path


def _number(value, name, lo=0.0, hi=86400.0):
    if type(value) not in (int, float) or not math.isfinite(float(value)) or not lo <= float(value) <= hi:
        raise ValueError(f"{name} must be between {lo} and {hi}")
    return float(value)


def validate(data: dict) -> dict:
    if not isinstance(data, dict) or data.get("schema") != 1:
        raise ValueError("expected schema 1")
    duration = _number(data.get("duration_s"), "duration_s", .01)
    text_policy = data.get("text_policy", "optional")
    if text_policy not in {"optional", "required_for_beat"}:
        raise ValueError("text_policy must be optional or required_for_beat")
    captions_allowed = data.get("captions_allowed", False)
    if type(captions_allowed) is not bool:
        raise ValueError("captions_allowed must be boolean")
    voice = data.get("voice")
    errors, warnings = [], []
    if not isinstance(voice, dict) or not voice.get("clock"):
        errors.append("voice clock is required")
    layers = data.get("text_layers", [])
    if not isinstance(layers, list) or len(layers) > 10000:
        raise ValueError("text_layers must be a list")
    for index, layer in enumerate(layers):
        if not isinstance(layer, dict):
            errors.append(f"text layer {index} is not an object")
            continue
        try:
            start = _number(layer.get("start_s"), f"text layer {index} start", 0, duration)
            end = _number(layer.get("end_s"), f"text layer {index} end", start, duration)
            if end <= start:
                errors.append(f"text layer {index} is empty")
        except ValueError as exc:
            errors.append(str(exc))
            continue
        if not str(layer.get("text", "")).strip():
            errors.append(f"text layer {index} has no text")
        if not str(layer.get("editorial_reason", "")).strip():
            errors.append(f"text layer {index} needs an editorial_reason")
        track_kind = layer.get("track_kind", "graphics")
        if track_kind not in {"graphics", "captions"}:
            errors.append(f"text layer {index} track_kind must be graphics or captions")
        elif track_kind == "captions" and not captions_allowed:
            errors.append(f"text layer {index} captions require captions_allowed=true")
        render_mode = layer.get("render_mode", "overlay")
        if render_mode not in {"overlay", "full_frame"}:
            errors.append(f"text layer {index} render_mode must be overlay or full_frame")
        elif render_mode == "full_frame" and not str(layer.get("full_frame_reason", "")).strip():
            errors.append(f"text layer {index} full_frame needs a beat reason")
        safe = layer.get("safe_area", [0.08, 0.08, 0.08, 0.08])
        if not isinstance(safe, list) or len(safe) != 4:
            errors.append(f"text layer {index} safe_area must be [left, top, right, bottom]")
        else:
            try:
                values = [_number(x, "safe_area", 0, 1) for x in safe]
                if min(values) < .05:
                    warnings.append(f"text layer {index} is close to the edge")
            except ValueError as exc:
                errors.append(str(exc))
        contrast = layer.get("contrast_ratio", 4.5)
        try:
            if _number(contrast, f"text layer {index} contrast", 0) < 4.5:
                errors.append(f"text layer {index} contrast is below 4.5")
        except ValueError as exc:
            errors.append(str(exc))
        events = layer.get("word_events", [])
        if events:
            if not isinstance(events, list):
                errors.append(f"text layer {index} word_events must be a list")
            else:
                cursor = 0
                for event in events:
                    if not isinstance(event, dict) or not str(event.get("word", "")).strip():
                        errors.append(f"text layer {index} has an invalid word event")
                        continue
                    try:
                        a = _number(event.get("start_ms"), "word start", 0, (end-start)*1000)
                        b = _number(event.get("end_ms"), "word end", a, (end-start)*1000)
                        if a < cursor or b <= a:
                            errors.append(f"text layer {index} word events are not sorted")
                        cursor = b
                    except ValueError as exc:
                        errors.append(str(exc))
        elif layer.get("kinetic", False):
            errors.append(f"text layer {index} kinetic text needs word_events")
        if layer.get("animated", False) and not str(layer.get("motion_reason", "")).strip():
            errors.append(f"text layer {index} animated motion needs motion_reason")
    return {
        "schema": 1,
        "status": "PASS" if not errors else "REVIEW",
        "duration_s": duration,
        "text_policy": text_policy,
        "captions_allowed": captions_allowed,
        "voice_clock": bool(isinstance(voice, dict) and voice.get("clock")),
        "text_layers": len(layers),
        "graphics_layers": sum(1 for layer in layers if isinstance(layer, dict) and layer.get("track_kind", "graphics") == "graphics"),
        "caption_layers": sum(1 for layer in layers if isinstance(layer, dict) and layer.get("track_kind", "graphics") == "captions"),
        "overlay_layers": sum(1 for layer in layers if isinstance(layer, dict) and layer.get("render_mode", "overlay") == "overlay"),
        "full_frame_layers": sum(1 for layer in layers if isinstance(layer, dict) and layer.get("render_mode", "overlay") == "full_frame"),
        "errors": errors,
        "warnings": warnings,
        "checks": {
            "voice_clock": not any("voice clock" in e for e in errors),
            "word_events": not any("word" in e for e in errors),
            "safe_area": not any("safe_area" in e or "edge" in e for e in errors),
            "contrast": not any("contrast" in e for e in errors),
            "motion_reason": not any("motion_reason" in e for e in errors),
            "overlay_first": not any("render_mode" in e or "full_frame" in e for e in errors),
            "editorial_reason": not any("editorial_reason" in e for e in errors),
            "captions_opt_in": not any("captions_allowed" in e for e in errors),
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    result = validate(json.loads(args.input.read_text("utf-8-sig")))
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False))
    raise SystemExit(0 if result["status"] == "PASS" else 2)


if __name__ == "__main__":
    main()

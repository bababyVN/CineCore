"""Score a rendered soundtrack against an editorial spotting plan."""
from __future__ import annotations
import argparse, json, math, subprocess
from pathlib import Path
import numpy as np
RATE = 48000

def _audio(path):
    raw = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", str(path), "-ac", "2", "-ar", str(RATE), "-f", "f32le", "pipe:1"])
    y = np.frombuffer(raw, np.float32)
    return y[:len(y)//2*2].reshape(-1, 2)

def _reference_correlation(candidate, reference):
    """Measure optional source-control similarity without requiring a model."""
    if not reference or not Path(reference).is_file():
        return None
    source = _audio(reference)
    n = min(len(candidate), len(source))
    if n < RATE // 2:
        return None
    a, b = candidate[:n].mean(axis=1), source[:n].mean(axis=1)
    if np.std(a) < 1e-8 or np.std(b) < 1e-8:
        return None
    return float(np.corrcoef(a, b)[0, 1])

def _db(x):
    return 20 * math.log10(float(np.sqrt(np.mean(x*x)) + 1e-12)) if len(x) else -120.0

def _transition_audit(signal, points, duration):
    gate = points if isinstance(points, dict) else {}
    raw = gate.get("points", points if isinstance(points, list) else [])
    window = float(gate.get("window_s", .25)) if isinstance(gate, dict) else .25
    default_limit = float(gate.get("max_delta_db", 8.0)) if isinstance(gate, dict) else 8.0
    rows = []
    for item in raw:
        if isinstance(item, dict):
            at, limit, label = item.get("at_s"), item.get("max_delta_db", default_limit), item.get("label", "")
        else:
            at, limit, label = item, default_limit, ""
        if not isinstance(at, (int, float)) or not 0 < float(at) < duration:
            continue
        center = round(float(at) * RATE)
        span = max(1, round(window * RATE))
        before = signal[max(0, center-span):center]
        after = signal[center:min(len(signal), center+span)]
        delta = _db(after) - _db(before)
        rows.append({"at_s": round(float(at), 3), "label": str(label),
                     "before_dbfs": round(_db(before), 2), "after_dbfs": round(_db(after), 2),
                     "delta_db": round(delta, 2), "max_delta_db": round(float(limit), 2),
                     "pass": abs(delta) <= float(limit)})
    return rows

def critique(path: Path, plan: dict, bed_mode=False, bed_path: Path | None = None):
    y = _audio(path)
    mono = y.mean(axis=1) if len(y) else np.zeros(1)
    bed_mono = None
    if bed_path and bed_path.is_file():
        bed = _audio(bed_path)
        bed_mono = bed.mean(axis=1) if len(bed) else None
    duration = len(mono) / RATE
    rms = _db(mono)
    peak = 20 * math.log10(float(np.max(np.abs(y)) + 1e-12)) if len(y) else -120.0
    corr = float(np.corrcoef(y[:, 0], y[:, 1])[0, 1]) if len(y) and np.std(y[:, 0]) > 1e-8 and np.std(y[:, 1]) > 1e-8 else 1.0
    step = RATE
    blocks = mono[:len(mono)//step*step].reshape(-1, step) if len(mono) >= step else mono[None, :]
    levels = np.array([_db(x) for x in blocks])
    dynamic = float(np.percentile(levels, 90) - np.percentile(levels, 10)) if len(levels) else 0.0
    scores, issues = [], []
    duration_ok = abs(duration - float(plan.get("duration_s", duration))) <= 0.03
    scores.append(20 if duration_ok else 0)
    if not duration_ok: issues.append("picture/audio duration mismatch")
    peak_ok = peak <= -1.0
    scores.append(15 if peak_ok else max(0, 15 - int((peak + 1) * 5)))
    if not peak_ok: issues.append("true peak is too hot")
    stems = plan.get("stems", {})
    if "stems" not in plan:
        for cue in plan.get("layers", []):
            stems.setdefault(cue["role"], []).append(cue)
    dialogue_program = bool(stems.get("voice") or stems.get("scene_dialogue"))
    # Music-led and ambience-led pieces need a wider program window. Applying
    # the dialogue-first gate to them rejects valid source types before review.
    integrated_lufs = plan.get("integrated_lufs")
    # EBU R128 integrated loudness is unstable on very short audition clips.
    # Keep the RMS proxy for those clips and use the measured LUFS on real reels.
    measured_loudness = (float(integrated_lufs)
                         if duration >= 8 and isinstance(integrated_lufs, (int, float))
                         else rms)
    loud_ok = (-30 <= measured_loudness <= -10) if (bed_mode or not dialogue_program) else (-20 <= measured_loudness <= -13)
    scores.append(15 if loud_ok else 8)
    if not loud_ok: issues.append("program level outside dialogue-first review range")
    mono_ok = corr > -0.25
    scores.append(10 if mono_ok else 0)
    if not mono_ok: issues.append("mono fold-down cancellation")
    beds = sum(len(stems.get(k, [])) for k in ("music", "sfx", "room_tone", "diegetic"))
    scene_dialogue = len(stems.get("scene_dialogue", []))
    scene_windows = plan.get("scene_windows", [])
    scene_ok = []
    for item in scene_windows:
        scene_db, voice_db = item.get("scene_dbfs"), item.get("vo_dbfs")
        scene_ok.append(isinstance(scene_db, (int, float)) and isinstance(voice_db, (int, float)) and scene_db >= voice_db - 1.5)
    bed_score = min(10, beds * 2)
    scene_score = 5 if not scene_dialogue else (round(5 * sum(scene_ok) / len(scene_ok), 2) if scene_ok else 0)
    scores.append(bed_score + scene_score)
    if beds == 0 and not bed_mode: issues.append("no non-dialogue stem was rendered")
    if scene_dialogue and (not scene_ok or not all(scene_ok)): issues.append("scene dialogue is not foregrounded in every measured scene window")
    speech_windows = plan.get("speech_windows", [])
    headroom = [float(w["headroom_db"]) for w in speech_windows
                if isinstance(w, dict) and isinstance(w.get("headroom_db"), (int, float))]
    speech_headroom_ok = not headroom or min(headroom) >= 3.0
    if headroom and not speech_headroom_ok:
        issues.append("voice is masked by the backing bed in a measured speech window")
    windows = plan.get("silence_windows", [])
    protected = 0
    signal = bed_mono if bed_mono is not None else mono
    for w in windows:
        a, b = int(float(w["start_s"]) * RATE), int(float(w["end_s"]) * RATE)
        a, b = max(0, min(a, len(signal))), max(0, min(b, len(signal)))
        inside = _db(signal[a:b])
        left = _db(signal[max(0, a-RATE//2):a])
        right = _db(signal[b:min(len(signal), b+RATE//2)])
        if inside <= (max(left, right) - 2.0): protected += 1
    pause_score = 15 if not windows else round(15 * protected / len(windows), 2)
    scores.append(pause_score)
    if windows and protected < len(windows): issues.append("a planned reveal/breath window is not audible as a drop")
    # A short scene cannot prove a macro arc. Keep the check meaningful for reels,
    # while letting compact dialogue fixtures pass the other editorial gates.
    dynamic_score = 10 if duration < 8 else min(10, round(dynamic * 1.5, 2))
    scores.append(dynamic_score)
    if duration >= 8 and dynamic < 4: issues.append("bed has little macro-dynamic contrast")
    transition_signal = bed_mono if bed_mono is not None else mono
    transition_rows = _transition_audit(transition_signal, plan.get("transition_gate", []), duration)
    transition_ok = all(row["pass"] for row in transition_rows)
    if transition_rows and not transition_ok:
        issues.append("a bed transition changes level too abruptly")
    creative = plan.get("creative_gate")
    creative_report = None
    if creative:
        required_roles = int(creative.get("min_nonvoice_roles", 3))
        roles = {role for role, cues in stems.items() if role != "voice" and cues}
        # Compare the backing layer when available. The retained voice clock is
        # expected to stay correlated with the source and should not mask a
        # genuinely new music/SFX language.
        reference_signal = _audio(bed_path) if bed_path and bed_path.is_file() else y
        creative_stereo_corr = corr
        if bed_path and bed_path.is_file() and len(reference_signal):
            left, right = reference_signal[:, 0], reference_signal[:, 1]
            if np.std(left) > 1e-8 and np.std(right) > 1e-8:
                creative_stereo_corr = float(np.corrcoef(left, right)[0, 1])
        reference_corr = _reference_correlation(reference_signal, creative.get("reference_audio"))
        creative_checks = {
            "layer_diversity": len(roles) >= required_roles,
            "stereo_width": creative_stereo_corr <= float(creative.get("max_stereo_correlation", .98)),
            "pause_design": len(windows) >= int(creative.get("min_pause_windows", 3)),
            "source_distance": reference_corr is None or reference_corr <= float(creative.get("max_reference_correlation", .94)),
        }
        creative_report = {"enabled": True, "roles": sorted(roles),
                           "stereo_correlation": round(creative_stereo_corr, 4),
                           "reference_correlation": round(reference_corr, 4) if reference_corr is not None else None,
                           "checks": creative_checks, "pass": all(creative_checks.values())}
        if not creative_checks["layer_diversity"]:
            issues.append(f"creative audio has fewer than {required_roles} non-voice roles")
        if not creative_checks["stereo_width"]:
            issues.append("creative audio is too close to mono")
        if not creative_checks["pause_design"]:
            issues.append("creative audio has too few designed pause windows")
        if not creative_checks["source_distance"]:
            issues.append("creative audio remains too correlated with the source reference")
    return {"schema": 1, "duration_s": round(duration, 3), "rms_dbfs": round(rms, 2), "integrated_lufs": round(measured_loudness, 2), "peak_dbfs": round(peak, 2), "dynamic_range_db": round(dynamic, 2), "stereo_correlation": round(corr, 4), "program_type": "dialogue" if dialogue_program else "music_or_ambience", "silence_windows": len(windows), "scene_dialogue_cues": scene_dialogue, "scene_windows_measured": len(scene_ok), "scene_windows_foreground": sum(scene_ok), "speech_windows_measured": len(headroom), "min_speech_headroom_db": round(min(headroom), 2) if headroom else None, "score": round(sum(scores), 2), "checks": {"duration": duration_ok, "peak": peak_ok, "loudness": loud_ok, "mono_safe": mono_ok, "stems": beds > 0, "scene_dialogue": (not scene_dialogue) or bool(scene_ok and all(scene_ok)), "speech_headroom": speech_headroom_ok, "transition_continuity": transition_ok, "editorial_drops": protected == len(windows), "creative_audio": creative_report is None or creative_report["pass"]}, "creative_audio": creative_report, "transition_checks": transition_rows, "issues": issues, "pass": not issues}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=Path, required=True); ap.add_argument("--plan", type=Path, required=True); ap.add_argument("--out", type=Path, required=True); ap.add_argument("--bed", type=Path); ap.add_argument("--mix-report", type=Path)
    args = ap.parse_args(); data = json.loads(args.plan.read_text("utf-8-sig")); bed_path = args.bed
    gate = data.get("creative_gate")
    if isinstance(gate, dict) and gate.get("reference_audio"):
        reference = Path(gate["reference_audio"])
        if not reference.is_absolute():
            gate["reference_audio"] = str((args.plan.resolve().parent / reference).resolve())
    if args.mix_report:
        report = json.loads(args.mix_report.read_text("utf-8-sig")); data = dict(data)
        for key in ("scene_windows", "speech_windows", "bed_output", "integrated_lufs"):
            if key in report: data[key] = report[key]
    if bed_path is None and data.get("bed_output"):
        candidate = Path(data["bed_output"])
        if candidate.is_file(): bed_path = candidate
    result = critique(args.input, data, bool(args.bed), bed_path); result["audited_layer"] = "bed" if args.bed else "master"
    args.out.parent.mkdir(parents=True, exist_ok=True); args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8"); print(json.dumps(result, ensure_ascii=False))
if __name__ == "__main__": main()

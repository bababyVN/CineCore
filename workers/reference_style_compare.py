"""Compare a candidate cut with a local reference Style DNA report.

This is an audit gate, not a renderer. It turns measurable drift into a small
patch queue so the agent can spend the next render on the largest mismatch.
"""
from __future__ import annotations

import argparse
import json
import math
import re
import subprocess
from pathlib import Path
from statistics import median

try:
    from .style_dna import extract_style_dna
except ImportError:
    from style_dna import extract_style_dna

MODE_LIMITS = {"low": 1, "medium": 3, "high": 6}


def _ratio_delta(candidate: dict, reference: dict, key: str) -> float:
    return float(candidate.get(key, 0.0)) - float(reference.get(key, 0.0))


def extract_audio_dna(video: Path, windows: list[dict] | None = None) -> dict:
    """Measure the release-critical audio properties without an AI listener."""
    probe = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-protocol_whitelist", "file,pipe", "-select_streams", "a:0",
        "-show_entries", "stream=sample_rate,channels,duration",
        "-of", "json", str(video)
    ], text=True, timeout=30))
    streams = probe.get("streams", [])
    if not streams:
        return {"has_audio": False}
    stream = streams[0]
    proc = subprocess.run([
        "ffmpeg", "-nostdin", "-hide_banner", "-nostats", "-protocol_whitelist", "file,pipe",
        "-i", str(video), "-map", "0:a:0", "-af",
        r"ebur128=peak=true:framelog=verbose:metadata=1,aselect=not(mod(n\,10)),"
        "ametadata=mode=print:key=lavfi.r128.S:file=-",
        "-f", "null", "-"
    ], capture_output=True, check=True, timeout=max(180, float(stream.get("duration") or 0)))
    summary = proc.stderr.decode("utf-8", "replace").rsplit("Summary:", 1)[-1]
    if windows:
        levels = [[] for _ in windows]
        for timestamp, level in re.findall(rb"pts_time:(\S+)\s+lavfi\.r128\.S=([-.\d]+)", proc.stdout):
            # The first complete 3 s measurement is available at t=3.
            t = float(timestamp)
            if 3 <= t < 60 * len(levels):
                levels[int(t // 60)].append(float(level))
        for window, values in zip(windows, levels):
            # ebur128 may omit finite readings on digital silence.
            expected = (window["end_ms"] - window["start_ms"]) / 1000
            if values and len(values) >= expected / 2:
                window["median_short_term_lufs"] = round(median(values), 1)

    def metric(label: str, fallback: float) -> float:
        match = re.search(rf"{re.escape(label)}:\s*(-?[0-9.]+)", summary)
        return round(float(match.group(1)), 3) if match else fallback

    return {
        "has_audio": True,
        "duration_s": round(float(stream.get("duration") or 0.0), 3),
        "sample_rate": int(stream.get("sample_rate") or 0),
        "channels": int(stream.get("channels") or 0),
        "integrated_lufs": metric("I", -120.0),
        "true_peak_dbtp": metric("Peak", -120.0),
        "lra_lu": metric("LRA", 0.0),
    }


def _same_sequence(a: dict, b: dict) -> bool:
    x, y = a.get("frame_hashes", []), b.get("frame_hashes", [])
    return len(x) == len(y) == 8 and sum(
        (int(i, 16) ^ int(j, 16)).bit_count() <= 6 for i, j in zip(x, y)
    ) >= 7


def _local_issues(reference: dict, candidate: dict) -> list[dict]:
    """Find local outliers without requiring aligned films or a fixed cutting rate."""
    windows = candidate.get("minute_windows", [])
    if not windows:
        return []
    source = reference.get("minute_windows", [])
    full = [w for w in source if w["end_ms"] - w["start_ms"] == 60000]
    issues = []
    for key, floor, action in [
        ("silence", 4000, "listen for lost dialogue, ambience or a deliberate pause"),
        ("freeze", 8000, "inspect the held frame and verify its editorial purpose"),
    ]:
        field = key + "_intervals_ms"
        longest = max((b - a for a, b in reference.get(field, [])), default=0)
        for a, b in candidate.get(field, []):
            if b - a > max(floor, longest * 1.25):
                issues.append({"metric": key, "start_ms": a, "end_ms": b, "action": action})

    levels = [w["median_short_term_lufs"] for w in full if "median_short_term_lufs" in w]
    cuts = [w["cuts"] for w in full]
    # A different production may have a different structure. Only check a re-order
    # against the source when most of the workprint demonstrably shares its timeline.
    aligned = (len(source) == len(windows) >= 4 and
               sum(_same_sequence(a, b) for a, b in zip(source, windows)) > len(windows) / 2)
    for index, w in enumerate(windows):
        span = w["end_ms"] - w["start_ms"]
        def flag(metric, action):
            issues.append({"metric": metric, "start_ms": w["start_ms"], "end_ms": w["end_ms"],
                           "action": action})

        if span >= 5000 and not w["visual_samples"]:
            flag("missing_samples", "check that the workprint can be decoded on this machine")
        prior = next((i + 1 for i in range(index) if _same_sequence(w, windows[i])), None)
        if prior:
            flag("loop", f"compare the repeated sequence with minute {prior}")
        if aligned and not _same_sequence(w, source[index]):
            moved = next((i + 1 for i, src in enumerate(source) if _same_sequence(src, w)), None)
            if moved:
                flag("order", f"check the picture from reference minute {moved} against the current dialogue")
        if span < 15000:
            continue
        if w["visual_repetition_ratio"] > max(0.35, max((v["visual_repetition_ratio"] for v in full), default=0) + 0.1):
            flag("repetition", "check whether a repeated image advances the narration")
        if span == 60000 and cuts and (w["cuts"] < min(cuts) * 0.5 or w["cuts"] > max(cuts) * 1.75):
            flag("pace", "check the change of pace against the argument and reaction shots")
        level = w.get("median_short_term_lufs")
        if levels and level is not None and not min(levels) - 6 <= level <= max(levels) + 6:
            flag("level", "audition the level change against both neighbouring passages")
    return issues


def _picture_lock_gate(drift: dict) -> dict:
    """Protect an approved picture baseline during sound-only iterations."""
    issues = []
    if drift["shot_size_cu"] < -0.15:
        issues.append("close-up emphasis fell by more than 15 percentage points")
    if drift["climax_avg_shot_ms"] < -500:
        issues.append("climax shots became more than 500 ms shorter on average")
    if drift["cuts_per_min"] < -6:
        issues.append("picture rhythm lost more than six cuts per minute")
    return {"status": "BLOCK" if issues else "PASS", "issues": issues}


def compare_dna(reference: dict, candidate: dict, mode: str = "medium", picture_lock: bool = False) -> dict:
    mode = str(mode).strip().lower()
    if mode not in MODE_LIMITS:
        raise ValueError("mode must be low, medium or high")
    drift = {
        "cuts_per_min": round(_ratio_delta(candidate, reference, "cuts_per_min"), 3),
        "hook_avg_shot_ms": round(_ratio_delta(candidate, reference, "hook_avg_shot_ms"), 3),
        "body_avg_shot_ms": round(_ratio_delta(candidate, reference, "body_avg_shot_ms"), 3),
        "climax_avg_shot_ms": round(_ratio_delta(candidate, reference, "climax_avg_shot_ms"), 3),
        "avg_luma": round(_ratio_delta(candidate, reference, "avg_luma"), 4),
        "avg_saturation": round(_ratio_delta(candidate, reference, "avg_saturation"), 4),
        "warmth_score": round(_ratio_delta(candidate, reference, "warmth_score"), 4),
        "silence_ratio": round(_ratio_delta(candidate, reference, "silence_ratio"), 4),
        "visual_repetition_ratio": round(_ratio_delta(candidate, reference, "visual_repetition_ratio"), 4),
    }
    for key in ("ws", "ms", "cu"):
        drift[f"shot_size_{key}"] = round(
            float(candidate.get("shot_size_ratios", {}).get(key, 0.0))
            - float(reference.get("shot_size_ratios", {}).get(key, 0.0)), 4
        )

    ref_audio = reference.get("audio") or {}
    cand_audio = candidate.get("audio") or {}
    audio_drift = {}
    if ref_audio.get("has_audio") and cand_audio.get("has_audio"):
        for key in ("integrated_lufs", "true_peak_dbtp", "lra_lu", "duration_s"):
            audio_drift[key] = round(float(cand_audio.get(key, 0.0)) - float(ref_audio.get(key, 0.0)), 3)
    elif bool(ref_audio.get("has_audio")) != bool(cand_audio.get("has_audio")):
        audio_drift["has_audio"] = 1
    drift["audio"] = audio_drift
    picture_gate = _picture_lock_gate(drift) if picture_lock else {"status": "OFF", "issues": []}

    recommendations = []
    def add(priority: str, metric: str, message: str, action: str) -> None:
        recommendations.append({"priority": priority, "metric": metric, "message": message, "action": action})

    local = _local_issues(reference, candidate)
    minutes = sorted({m for i in local for m in range(i["start_ms"] // 60000 + 1, (i["end_ms"] - 1) // 60000 + 2)})
    for issue in local:
        add("high", "minute." + issue["metric"], "local outlier, verify intent before repair", issue["action"])
        recommendations[-1].update(start_ms=issue["start_ms"], end_ms=issue["end_ms"])
    if abs(drift["cuts_per_min"]) > 8:
        add("high", "cuts_per_min", "pacing drift is large", "revisit shot boundaries before adding motion effects")
    elif abs(drift["cuts_per_min"]) > 4:
        add("medium", "cuts_per_min", "pacing drift is visible", "trim or hold the next three weak beats")
    if drift["hook_avg_shot_ms"] > 350:
        add("high", "hook_avg_shot_ms", "the hook holds too long", "replace the weakest hook hold with observed action footage")
    elif drift["hook_avg_shot_ms"] < -350:
        add("medium", "hook_avg_shot_ms", "the hook cuts too fast", "restore a hold before the first reveal")
    if drift["shot_size_cu"] < -0.15:
        add("high", "shot_size_cu", "the candidate lacks close-up emphasis", "prefer reviewed close-ups for faces, objects and reactions")
    if drift["shot_size_ws"] > 0.15:
        add("medium", "shot_size_ws", "the candidate is too wide", "swap a decorative wide for a purposeful reaction or detail")
    if drift["warmth_score"] > 0.08:
        add("medium", "warmth_score", "the candidate is warmer than the reference", "try a cooler grade before changing the edit")
    elif drift["warmth_score"] < -0.08:
        add("medium", "warmth_score", "the candidate is cooler than the reference", "restore skin and practical-light warmth selectively")
    if abs(drift["avg_luma"]) > 0.10:
        add("medium", "avg_luma", "overall exposure differs from the reference", "match exposure in the master look pass")
    if abs(drift["silence_ratio"]) > 0.08:
        add("low", "silence_ratio", "silence architecture differs", "protect or restore intentional breath and reveal windows")
    if drift["visual_repetition_ratio"] > 0.10:
        add("medium", "visual_repetition_ratio", "the candidate repeats visual motifs too often", "replace one repeated motif with a distinct observed action or purposeful hold")
    if audio_drift.get("integrated_lufs", 0.0) > 1.5 or audio_drift.get("integrated_lufs", 0.0) < -1.5:
        add("high", "audio.integrated_lufs", "program loudness drifts from the reference", "rebalance the master before changing the picture")
    if audio_drift.get("true_peak_dbtp", 0.0) > 0.5:
        add("high", "audio.true_peak_dbtp", "the candidate peaks hotter than the reference", "true-peak limit the master and rerun audio QC")
    if abs(audio_drift.get("lra_lu", 0.0)) >= 1.5:
        add("medium", "audio.lra_lu", "the dynamic range differs from the reference", "restore phrase-level contrast and intentional drops")
    if audio_drift.get("has_audio"):
        add("high", "audio.has_audio", "the candidate lost its soundtrack", "restore an approved source-control or production mix")
    if picture_gate["status"] == "BLOCK":
        for issue in picture_gate["issues"]:
            add("high", "picture_lock", issue, "restore the approved picture plan before changing sound")

    score = 100.0
    score -= min(25.0, abs(drift["cuts_per_min"]) * 1.5)
    score -= min(20.0, abs(drift["hook_avg_shot_ms"]) / 35.0)
    score -= min(15.0, abs(drift["shot_size_cu"]) * 45.0)
    score -= min(12.0, abs(drift["warmth_score"]) * 80.0)
    score -= min(10.0, abs(drift["avg_luma"]) * 60.0)
    score -= min(8.0, abs(drift["silence_ratio"]) * 50.0)
    score -= min(8.0, max(0.0, drift["visual_repetition_ratio"]) * 40.0)
    score -= min(10.0, abs(audio_drift.get("integrated_lufs", 0.0)) * 3.0)
    score -= min(8.0, max(0.0, audio_drift.get("true_peak_dbtp", 0.0)) * 8.0)
    score -= min(6.0, abs(audio_drift.get("lra_lu", 0.0)) * 1.5)
    if audio_drift.get("has_audio"):
        score -= 25.0
    score = round(max(0.0, score), 2)
    status = "BLOCK" if picture_gate["status"] == "BLOCK" else ("PASS" if not recommendations and score >= 85 else "REVIEW")
    return {
        "schema": 1,
        "status": status,
        "mode": mode,
        "iteration_ceiling": MODE_LIMITS[mode],
        "minutes_checked": len(candidate.get("minute_windows", [])),
        "minutes_to_review": minutes,
        "score": score,
        "reference": reference,
        "candidate": candidate,
        "drift": drift,
        "picture_lock": picture_gate,
        "recommendations": recommendations,
        "next": recommendations[0] if recommendations else {"action": "review scene meaning, transitions and sound before release"},
    }


def run(reference_video: Path, candidate_video: Path, out: Path, mode: str = "medium",
        picture_lock: bool = False) -> dict:
    reference_video = reference_video.resolve(strict=True)
    candidate_video = candidate_video.resolve(strict=True)
    if any(out.resolve() == path or (out.exists() and out.samefile(path)) for path in (reference_video, candidate_video)):
        raise ValueError("Choose an output different from both input videos")
    if reference_video.samefile(candidate_video):
        raise ValueError("reference and candidate must be different videos")
    reference_dna = extract_style_dna(reference_video)
    candidate_dna = extract_style_dna(candidate_video)
    reference_dna["audio"] = extract_audio_dna(reference_video, reference_dna["minute_windows"])
    candidate_dna["audio"] = extract_audio_dna(candidate_video, candidate_dna["minute_windows"])
    result = compare_dna(reference_dna, candidate_dna, mode, picture_lock)
    result["reference_video"] = str(reference_video)
    result["candidate_video"] = str(candidate_video)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf-8")
    return result


def main() -> int:
    ap = argparse.ArgumentParser(description="Compare a candidate cut with a local reference Style DNA report")
    ap.add_argument("--reference", type=Path, required=True)
    ap.add_argument("--candidate", type=Path, required=True)
    ap.add_argument("--out", "--out-json", dest="out", type=Path, required=True)
    ap.add_argument("--mode", choices=tuple(MODE_LIMITS), default="medium")
    ap.add_argument("--picture-lock", action="store_true", help="Block visual regression against the approved picture baseline")
    args = ap.parse_args()
    result = run(args.reference, args.candidate, args.out, args.mode, args.picture_lock)
    print(json.dumps({"out": str(args.out), **{k: result[k] for k in
                      ("status", "score", "minutes_checked", "minutes_to_review", "next")}}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

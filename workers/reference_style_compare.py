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

try:
    from .style_dna import extract_style_dna
except ImportError:
    from style_dna import extract_style_dna

MODE_LIMITS = {"low": 1, "medium": 3, "high": 6}


def _ratio_delta(candidate: dict, reference: dict, key: str) -> float:
    return float(candidate.get(key, 0.0)) - float(reference.get(key, 0.0))


def extract_audio_dna(video: Path) -> dict:
    """Measure the release-critical audio properties without an AI listener."""
    probe = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "a:0",
        "-show_entries", "stream=sample_rate,channels,duration",
        "-of", "json", str(video)
    ], text=True, timeout=30))
    streams = probe.get("streams", [])
    if not streams:
        return {"has_audio": False}
    stream = streams[0]
    log = subprocess.run([
        "ffmpeg", "-nostdin", "-hide_banner", "-nostats", "-i", str(video),
        "-map", "0:a:0", "-af", "ebur128=peak=true:framelog=verbose",
        "-f", "null", "-"
    ], capture_output=True, text=True, check=True, timeout=180).stderr
    summary = log.rsplit("Summary:", 1)[-1]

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


def compare_dna(reference: dict, candidate: dict, mode: str = "medium") -> dict:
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

    recommendations = []
    def add(priority: str, metric: str, message: str, action: str) -> None:
        recommendations.append({"priority": priority, "metric": metric, "message": message, "action": action})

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
    return {
        "schema": 1,
        "status": "PASS" if not recommendations and score >= 85 else "REVIEW",
        "mode": mode,
        "iteration_ceiling": MODE_LIMITS[mode],
        "score": score,
        "reference": reference,
        "candidate": candidate,
        "drift": drift,
        "recommendations": recommendations,
        "next": recommendations[0] if recommendations else {"action": "release or run a human creative review"},
    }


def run(reference_video: Path, candidate_video: Path, out: Path, mode: str = "medium") -> dict:
    reference_video = reference_video.resolve(strict=True)
    candidate_video = candidate_video.resolve(strict=True)
    if reference_video == candidate_video:
        raise ValueError("reference and candidate must be different videos")
    reference_dna = extract_style_dna(reference_video)
    candidate_dna = extract_style_dna(candidate_video)
    reference_dna["audio"] = extract_audio_dna(reference_video)
    candidate_dna["audio"] = extract_audio_dna(candidate_video)
    result = compare_dna(reference_dna, candidate_dna, mode)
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
    args = ap.parse_args()
    result = run(args.reference, args.candidate, args.out, args.mode)
    print(json.dumps({"out": str(args.out), "status": result["status"], "score": result["score"]}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

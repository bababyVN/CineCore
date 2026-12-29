"""Extract Style DNA metrics (shot pacing curves, shot size ratios, color warmth & audio dynamics)
from any reference video using FFmpeg + OpenCV (0 AI tokens).
"""
from __future__ import annotations

import argparse
from bisect import bisect_left
import json
import re
import subprocess
from pathlib import Path

import cv2
import numpy as np


def _intervals(log: bytes, kind: bytes, duration: int) -> list[tuple[int, int]]:
    # A freeze that lasts to EOF has no corresponding end event.
    start = None
    intervals = []
    for event, value in re.findall(kind + rb"_(start|end):\s*([0-9.eE+-]+)", log):
        t = max(0, min(duration, round(float(value) * 1000)))
        if event == b"start":
            start = t
        elif start is not None:
            if t > start:
                intervals.append((start, t))
            start = None
    if start is not None and start < duration:
        intervals.append((start, duration))
    return intervals


def _measure(video: Path) -> tuple:
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-protocol_whitelist", "file,pipe", "-show_entries",
        "format=duration:stream=codec_type,duration,start_time", "-of", "json", str(video)
    ], timeout=30))
    streams = info["streams"]
    picture = next((s for s in streams if s["codec_type"] == "video"), None)
    if not picture:
        raise ValueError("No video stream")
    duration_ms = round(1000 * float(picture.get("duration") or info["format"]["duration"]))
    if duration_ms <= 0:
        raise ValueError("No measurable picture duration")
    # scdet scores use percent. pts_time is printed on every frame, even on a still.
    # Use the same scale and threshold as the vault, and read only scene events.
    proc = subprocess.run(
        [
            "ffmpeg", "-hide_banner", "-nostats", "-nostdin", "-xerror", "-protocol_whitelist",
            "file,pipe", "-i", str(video), "-map", "0:V:0", "-map", "0:a:0?",
            "-vf", "setpts=PTS-STARTPTS,scale=320:-2,freezedetect=n=-50dB:d=2,"
                   "scdet=threshold=7.5:sc_pass=1,"
                   "metadata=print:key=lavfi.scd.time:file=-",
            "-af", "asetpts=PTS-STARTPTS,silencedetect=n=-35dB:d=0.4",
            "-f", "null", "-",
        ],
        capture_output=True, check=True, timeout=max(180, duration_ms / 1000),
    )
    times = {round(float(t) * 1000) for t in re.findall(rb"(?m)^lavfi\.scd\.time=(\S+)", proc.stdout)}
    cuts = sorted(t for t in times if 0 < t < duration_ms)
    freezes = _intervals(proc.stderr, b"freeze", duration_ms)
    audio = next((s for s in streams if s["codec_type"] == "audio"), None)
    silences = []
    if audio:
        offset = round(1000 * (float(audio.get("start_time") or 0) - float(picture.get("start_time") or 0)))
        length = round(float(audio["duration"]) * 1000) if audio.get("duration") else duration_ms - offset
        spans = _intervals(proc.stderr, b"silence", length)
        # Include missing head/tail audio even if silencedetect never saw samples there.
        for a, b in [(-offset, 0), *spans, (length, duration_ms - offset)]:
            a, b = max(0, a + offset), min(duration_ms, b + offset)
            if b <= a:
                continue
            if silences and a <= silences[-1][1]:
                a = silences.pop()[0]
            silences.append((a, b))
    return duration_ms, cuts, freezes, silences, bool(audio)


def _repetition(frames):
    hits = sum(np.mean(np.abs(a - b)) < 0.035 for i, a in enumerate(frames) for b in frames[:i])
    return round(float(hits) * 2 / (len(frames) * (len(frames) - 1)), 3) if len(frames) > 1 else 0.0


def _sample_visual_dna(video: Path, duration_ms: int, windows: list[dict]) -> dict:
    cap = cv2.VideoCapture(str(video))
    cascade = None
    if hasattr(cv2, "CascadeClassifier") and hasattr(cv2, "data"):
        try:
            c = cv2.CascadeClassifier(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
            if not c.empty():
                cascade = c
        except Exception:
            cascade = None
    lumas, sats, warms, thumbs = [], [], [], []
    counts = {"ws": 0, "ms": 0, "cu": 0}
    buckets = [[] for _ in windows]
    # Keep 16 samples on short workprints. Always visit the final partial minute.
    try:
        times = []
        for window in windows:
            length = window["end_ms"] - window["start_ms"]
            samples = 16 if len(windows) == 1 else (length + 7499) // 7500
            times.extend(window["start_ms"] + int((i + 0.5) * length / samples) for i in range(samples))
        for t_ms in times:
            cap.set(cv2.CAP_PROP_POS_MSEC, t_ms)
            ok, frame = cap.read()
            if not ok or frame is None:
                continue
            small = cv2.resize(frame, (320, 180), interpolation=cv2.INTER_AREA)
            thumbs.append(cv2.resize(cv2.cvtColor(small, cv2.COLOR_BGR2GRAY), (32, 18), interpolation=cv2.INTER_AREA).astype(np.float32) / 255.0)
            buckets[t_ms // 60000].append(thumbs[-1])
            hsv = cv2.cvtColor(small, cv2.COLOR_BGR2HSV)
            lumas.append(float(hsv[:, :, 2].mean()) / 255.0)
            sats.append(float(hsv[:, :, 1].mean()) / 255.0)
            b_m, _, r_m = cv2.mean(small)[:3]
            warms.append((r_m - b_m) / 255.0)
            faces = ()
            if cascade is not None:
                gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
                faces = cascade.detectMultiScale(gray, 1.15, 4, minSize=(20, 20))
            if len(faces) == 0:
                center_lap = float(cv2.Laplacian(small[36:144, 80:240], cv2.CV_32F).var())
                edge_lap = float(cv2.Laplacian(small, cv2.CV_32F).var()) + 1e-6
                ratio = center_lap / edge_lap
                if ratio >= 1.45:
                    counts["cu"] += 1
                elif ratio >= 1.05:
                    counts["ms"] += 1
                else:
                    counts["ws"] += 1
            else:
                max_h = max(int(f[3]) for f in faces) / float(small.shape[0])
                if max_h >= 0.34:
                    counts["cu"] += 1
                elif max_h >= 0.16:
                    counts["ms"] += 1
                else:
                    counts["ws"] += 1
    finally:
        cap.release()
    total = max(1, sum(counts.values()))
    avg_luma = float(np.mean(lumas)) if lumas else 0.45
    avg_sat = float(np.mean(sats)) if sats else 0.35
    warmth = float(np.mean(warms)) if warms else 0.0
    for window, frames in zip(windows, buckets):
        # Compact per-frame difference hashes survive ordinary re-encoding.
        hashes = []
        for frame in frames:
            grid = cv2.resize(frame, (9, 8), interpolation=cv2.INTER_AREA)
            hashes.append(np.packbits(grid[:, 1:] > grid[:, :-1]).tobytes().hex())
        window["frame_hashes"] = hashes
        window["visual_samples"] = len(frames)
        window["visual_repetition_ratio"] = _repetition(frames)
    # Bound cross-film pair comparisons while retaining every local check.
    repetition = _repetition([thumbs[i] for i in np.linspace(0, len(thumbs) - 1, min(32, len(thumbs)), dtype=int)])
    if warmth >= 0.06 and avg_sat >= 0.32:
        look = "cinematic_warm"
    elif warmth <= -0.03 or avg_luma < 0.32:
        look = "investigative_cold"
    elif avg_sat < 0.28:
        look = "tribute_film"
    else:
        look = "neutral"
    return {
        "shot_size_ratios": {k: round(v / total, 3) for k, v in counts.items()},
        "avg_luma": round(avg_luma, 3),
        "avg_saturation": round(avg_sat, 3),
        "warmth_score": round(warmth, 3),
        "visual_repetition_ratio": repetition,
        "recommended_master_look": look,
    }


def extract_style_dna(video: Path) -> dict:
    video = video.resolve(strict=True)
    duration_ms, cuts, freezes, silences, has_audio = _measure(video)
    sil = round(sum(b - a for a, b in silences) / duration_ms, 3)
    windows = []
    for start in range(0, duration_ms, 60000):
        end = min(duration_ms, start + 60000)
        local = cuts[bisect_left(cuts, start):bisect_left(cuts, end)]
        windows.append({
            "minute": len(windows) + 1, "start_ms": start, "end_ms": end,
            "cuts": len(local), "longest_hold_ms": max(b - a for a, b in zip([start, *local], [*local, end])),
            "frozen_ms": sum(max(0, min(b, end) - max(a, start)) for a, b in freezes),
            "silent_ms": sum(max(0, min(b, end) - max(a, start)) for a, b in silences),
        })
    shots = [(t, end - t) for t, end in zip([0, *cuts], [*cuts, duration_ms])]

    hook_shots = [d for t, d in shots if t < min(duration_ms * 0.25, 30000)] or [shots[0][1]]
    climax_shots = [d for t, d in shots if duration_ms * 0.65 <= t <= duration_ms * 0.90] or [d for _, d in shots]
    body_shots = [d for t, d in shots if min(duration_ms * 0.25, 30000) <= t < duration_ms * 0.65] or [d for _, d in shots]

    vis = _sample_visual_dna(video, duration_ms, windows)
    return {
        "source_video": str(video),
        "duration_ms": duration_ms,
        "hook_avg_shot_ms": int(round(np.mean(hook_shots))),
        "body_avg_shot_ms": int(round(np.mean(body_shots))),
        "climax_avg_shot_ms": int(round(np.mean(climax_shots))),
        "cuts_per_min": round(len(cuts) * 60000 / duration_ms, 2),
        "detected_cuts_ms": cuts,
        "shot_p10_p50_p90_ms": np.rint(np.percentile([d for _, d in shots], [10, 50, 90])).astype(int).tolist(),
        **vis,
        "minute_windows": windows,
        "freeze_intervals_ms": freezes,
        "silence_intervals_ms": silences,
        "has_audio": has_audio,
        "silence_ratio": sil,
        "recommended_bgm_volume": 0.0 if not has_audio else 0.22 if sil >= 0.20 else 0.16,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Zero-Token Style DNA Extractor")
    ap.add_argument("--video", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    if args.video.resolve() == args.out.resolve() or (args.out.exists() and args.out.samefile(args.video)):
        ap.error("Choose an output different from the input video")
    dna = extract_style_dna(args.video)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(dna, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({"out": str(args.out), "cuts_per_min": dna["cuts_per_min"], "look": dna["recommended_master_look"]}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""Offline music catalogue. Mood comes from directory names or a .music.json sidecar."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

import numpy as np

RATE = 16000
STEP = 100
AUDIO = {".wav", ".flac", ".m4a", ".mp3", ".ogg", ".aac", ".opus"}
TARGET = {"low": [5500, 7500], "rolling": [900, 1600], "climax": [700, 1400]}


def save(path: Path, value):
    path.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, delete=False) as f:
        json.dump(value, f, ensure_ascii=False, indent=2, allow_nan=False)
    Path(f.name).replace(path)


def ranges(labels):
    start = 0
    for end in range(1, len(labels) + 1):
        if end == len(labels) or labels[start] != labels[end]:
            yield start, end, labels[start]
            start = end


def structure(samples, *, use_librosa=False):
    """100ms RMS, local energy transitions and an independent, optional beat tracker."""
    if len(samples) < RATE // 2 or not np.isfinite(samples).all():
        raise ValueError("Audio is too short or contains non-finite samples")
    duration = round(1000 * len(samples) / RATE)
    hop = RATE * STEP // 1000
    blocks = np.pad(samples, (0, -len(samples) % hop)).reshape(-1, hop)
    rms = np.sqrt(np.mean(blocks ** 2, axis=1))
    if np.max(rms) < 1e-6:
        raise ValueError("Silent track")
    scale = max(float(np.percentile(rms, 95)), float(np.max(rms)) * .15)
    curve = np.clip(rms / scale, 0, 1)
    quiet = curve < .065
    stops = []
    for i, j, low in ranges(quiet):
        if low and j-i >= 3 and i > 0 and np.mean(curve[max(0, i-5):i]) > .25:
            stops.append(dict(start_ms=i*STEP, end_ms=min(duration, j*STEP)))
    smooth = np.convolve(np.pad(curve, (4, 4), mode="edge"), np.ones(9)/9, mode="valid")
    labels = np.where(smooth < .39, "low", np.where(smooth < .78, "rolling", "climax"))
    labels = labels.astype("<U10")
    for a, b, level in list(ranges(labels)):
        if b-a < 6 and a:
            labels[a:b] = labels[a-1]
    for stop in stops:
        labels[stop["start_ms"]//STEP:(stop["end_ms"]+STEP-1)//STEP] = "hard_stop"
    phases, rolls = [], []
    for i, j, level in ranges(labels):
        end = min(j*STEP, duration)
        if i*STEP >= end:
            continue
        span = dict(start_ms=i*STEP, end_ms=end)
        length = end - i*STEP
        phases.append(dict(**span, level=str(level), target_shot_ms=TARGET.get(level, [length, length])))
        if level == "rolling" and j-i >= 8 and (curve[j-4:j].mean() - curve[i:i+4].mean() > .06
                                                 or (j < len(curve) and labels[j] in ("climax", "hard_stop"))):
            rolls.append(span)
    gains = [(float(curve[i:i+5].mean() - curve[max(0, i-5):i].mean()), i)
             for i in range(4, len(curve)-2) if curve[i:i+5].mean() > .45]
    gain, drop = max(gains, default=(0, 0))
    drop_ms = int(drop*STEP) if gain >= .18 else None
    beats, bpm = [], 0.
    if use_librosa:
        try:
            import librosa
            tempo, seconds = librosa.beat.beat_track(y=samples, sr=RATE, units="time")
            bpm = float(np.asarray(tempo).reshape(-1)[0])
            beats = [round(t * 1000) for t in seconds if t * 1000 < duration]
        except Exception:
            use_librosa = False
    if not use_librosa:
        env = np.maximum(0, np.diff(curve, prepend=curve[0]))
        if len(env) >= 40 and np.dot(env, env) > .02:
            ac = np.correlate(env, env, mode="full")[len(env)-1:]
            lag = 3 + int(np.argmax(ac[3:11]))
            if ac[lag] > .25 * ac[0]:
                bpm = 60000 / (lag*STEP)
                beats = list(range(int(np.argmax(env[:lag]))*STEP, duration, lag*STEP))
    boundaries = {0, *(p["start_ms"] for p in phases), *beats[::16]}
    if drop_ms is not None:
        boundaries.add(drop_ms)
    if not beats:
        boundaries.update(range(8000, duration, 8000))
    return dict(duration_ms=duration, bpm=round(bpm, 3), is_rhythmic=len(beats) >= 4,
                beats_ms=beats, downbeats_ms=beats[::4], energy_step_ms=STEP,
                energy_curve=[round(float(x), 4) for x in curve], phrases_ms=sorted(boundaries),
                hard_stops=stops, rolls=rolls, drop_ms=drop_ms, energy_phases=phases)


def index(root: Path, output: Path, use_librosa=False):
    root, output = root.resolve(strict=True), output.resolve()
    if not root.is_dir():
        raise ValueError("Expected a music directory")
    old = json.loads(output.read_text(encoding="utf-8")) if output.exists() else {}
    cache = {t["path"]: t for t in old.get("tracks", [])}
    tracks, errors, reused = [], [], 0
    for path in sorted(root.rglob("*")):
        if not path.is_file() or path.suffix.lower() not in AUDIO or "stems" in path.relative_to(root).parts:
            continue
        try:
            sidecar = path.with_suffix(".music.json")
            meta = json.loads(sidecar.read_text(encoding="utf-8-sig")) if sidecar.exists() else {}
            stat = path.stat()
            key = [1, stat.st_size, stat.st_mtime_ns, use_librosa, meta]
            t = cache.get(str(path))
            if t and t.get("fingerprint") == key:
                reused += 1
            else:
                pcm = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-vn", "-ar",
                                      str(RATE), "-ac", "1", "-f", "f32le", "-"],
                                     capture_output=True, check=True, timeout=180).stdout
                t = structure(np.frombuffer(pcm, dtype="<f4"), use_librosa=use_librosa)
                uid = hashlib.sha256(str(path.relative_to(root)).encode()).hexdigest()[:16]
                t.update(track_id=uid, path=str(path), fingerprint=key, stems=meta.get("stems", {}),
                         mood=meta.get("mood", path.parent.name if path.parent != root else "neutral"),
                         license=meta.get("license", "unverified"), credit=meta.get("credit", ""))
                for field in ("drop_ms", "phrases_ms", "rolls", "hard_stops", "energy_phases"):
                    if field in meta:
                        t[field] = meta[field]
                if t["drop_ms"] is not None and not 0 <= t["drop_ms"] < t["duration_ms"]:
                    raise ValueError("Invalid drop_ms")
            save(output.parent / "maps" / t["track_id"] / "audiomap.json", t)
            tracks.append(t)
        except (OSError, TypeError, ValueError, subprocess.SubprocessError) as e:
            errors.append({"file": str(path), "reason": str(e)})
    save(output, {"schema": 1, "tracks": tracks, "errors": errors})
    return dict(index=str(output), tracks=len(tracks), reused=reused, errors=errors)


def select(index_file, mood, climax_ms=None, limit=3):
    path = Path(index_file)
    if not path.is_file():
        raise FileNotFoundError(f"Run python workers/music_index.py {path.parent} --out {path} first")
    tracks = json.loads(path.read_text(encoding="utf-8-sig"))["tracks"]
    available = []
    for t in tracks:
        source = Path(t["path"])
        if not source.is_absolute():
            source = path.parent / source
        if not source.is_file() or t["mood"].casefold() != mood.casefold():
            continue
        drop = t.get("drop_ms")
        offset = drop - climax_ms if drop is not None and climax_ms is not None else None
        available.append(dict(path=str(source.resolve()), title=source.stem, track_id=t["track_id"],
                              license=t.get("license", "unverified"), credit=t.get("credit", ""),
                              drop_ms=drop, offset_ms=offset, duration_ms=t["duration_ms"],
                              audiomap=str((path.parent/"maps"/t["track_id"]/"audiomap.json").resolve())))
    available.sort(key=lambda a: (abs(a["offset_ms"]) if a["offset_ms"] is not None else float("inf"), a["track_id"]))
    return available[:limit]


def index_single_track(track_path: Path, output: Path, use_librosa=False):
    track_path = track_path.resolve(strict=True)
    if track_path.suffix.lower() not in AUDIO:
        raise ValueError(f"Unsupported audio format: {track_path}")
    pcm = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", str(track_path), "-vn", "-ar", str(RATE), "-ac", "1", "-f", "f32le", "-"],
        capture_output=True, check=True, timeout=180
    ).stdout
    t = structure(np.frombuffer(pcm, dtype="<f4"), use_librosa=use_librosa)
    uid = hashlib.sha256(str(track_path).encode()).hexdigest()[:16]
    t.update(track_id=uid, path=str(track_path), mood=track_path.parent.name or "neutral")
    save(output, t)
    return t


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--librosa", action="store_true", help="Use librosa for beat tracking")
    options = parser.parse_args()
    if options.folder.is_file():
        out_p = options.out or options.folder.with_suffix(".audiomap.json")
        res = index_single_track(options.folder, out_p, options.librosa)
        print(json.dumps({"audiomap": str(out_p), "duration_ms": res["duration_ms"], "bpm": res["bpm"]}, ensure_ascii=False))
        raise SystemExit(0)
    result = index(options.folder, options.out or options.folder / "music_vault.json", options.librosa)
    print(json.dumps(result, ensure_ascii=False))
    raise SystemExit(1 if result["errors"] or not result["tracks"] else 0)

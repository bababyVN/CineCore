"""Score a rendered soundtrack against an editorial spotting plan.

The score is a revision signal, not a claim of artistic judgment. It catches
the cheap failures that made the old production mix feel synthetic.
"""
from __future__ import annotations
import argparse, json, math, subprocess
from pathlib import Path
import numpy as np

RATE = 48000

def _audio(path):
    raw = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", str(path),
                                   "-ac", "2", "-ar", str(RATE), "-f", "f32le", "pipe:1"])
    y = np.frombuffer(raw, np.float32)
    return y[:len(y)//2*2].reshape(-1, 2)

def _db(x):
    return 20 * math.log10(float(np.sqrt(np.mean(x*x)) + 1e-12)) if len(x) else -120.0

def critique(path: Path, plan: dict, bed_mode=False):
    y = _audio(path)
    mono = y.mean(axis=1) if len(y) else np.zeros(1)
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
    loud_ok = (-30 <= rms <= -10) if bed_mode else (-20 <= rms <= -13)
    scores.append(15 if loud_ok else 8)
    if not loud_ok: issues.append("program level outside dialogue-first review range")
    mono_ok = corr > -0.25
    scores.append(10 if mono_ok else 0)
    if not mono_ok: issues.append("mono fold-down cancellation")
    beds = sum(len(plan.get("stems", {}).get(k, [])) for k in ("music", "sfx", "room_tone", "diegetic"))
    scores.append(min(15, beds * 3))
    if beds == 0 and not bed_mode: issues.append("no non-dialogue stem was rendered")
    windows = plan.get("silence_windows", [])
    protected = 0
    for w in windows:
        a, b = int(float(w["start_s"]) * RATE), int(float(w["end_s"]) * RATE)
        a, b = max(0, a), min(len(mono), b)
        inside = _db(mono[a:b])
        left = _db(mono[max(0, a-RATE//2):a])
        right = _db(mono[b:min(len(mono), b+RATE//2)])
        if inside <= (max(left, right) - 2.0):
            protected += 1
    pause_score = 15 if not windows else round(15 * protected / len(windows), 2)
    scores.append(pause_score)
    if windows and protected < len(windows): issues.append("a planned reveal/breath window is not audible as a drop")
    scores.append(min(10, round(dynamic * 1.5, 2)))
    if dynamic < 4: issues.append("bed has little macro-dynamic contrast")
    return {"schema": 1, "duration_s": round(duration, 3), "rms_dbfs": round(rms, 2),
            "peak_dbfs": round(peak, 2), "dynamic_range_db": round(dynamic, 2),
            "stereo_correlation": round(corr, 4), "silence_windows": len(windows),
            "protected_windows": protected, "score": round(sum(scores), 2),
            "checks": {"duration": duration_ok, "peak": peak_ok, "loudness": loud_ok,
                       "mono_safe": mono_ok, "stems": beds > 0,
                       "editorial_drops": protected == len(windows)},
            "issues": issues, "pass": not issues}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=Path, required=True)
    ap.add_argument("--plan", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--bed", type=Path)
    args = ap.parse_args()
    data = json.loads(args.plan.read_text("utf-8-sig"))
    result = critique(args.bed if args.bed else args.input, data, bool(args.bed))
    result["audited_layer"] = "bed" if args.bed else "master"
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False))

if __name__ == "__main__":
    main()

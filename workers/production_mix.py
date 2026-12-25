"""Build a portable dialogue-first master from explicit local audio layers.

The worker deliberately keeps the edit decision in JSON and the signal work in
ffmpeg. It is deterministic, works without a model, and leaves a machine
readable QC report for the next self-review pass.
"""
from __future__ import annotations
import argparse, json, math, subprocess
from pathlib import Path

RATE = 48000
ROLES = {"voice", "music", "sfx", "room_tone", "diegetic"}

def _resolve_path(raw, anchor):
    p = Path(raw)
    if p.is_absolute() and p.is_file():
        return str(p)
    anchor = Path(anchor).resolve()
    for root in (Path.cwd(), anchor, *anchor.parents):
        candidate = (root / p).resolve()
        if candidate.is_file():
            return str(candidate)
    return str(p)

def _run(cmd):
    return subprocess.run(cmd, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

def _probe(path: Path):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries",
        "format=duration:stream=codec_type,sample_rate,channels",
        "-of", "json", str(path)
    ], text=True))

def _safe_gain(value):
    if not isinstance(value, (int, float)) or not math.isfinite(value) or not -48 <= value <= 12:
        raise ValueError("gain_db must be between -48 and 12")
    return float(value)

def _validate(data):
    if data.get("schema") != 1:
        raise ValueError("expected schema 1")
    duration = data.get("duration_s")
    if not isinstance(duration, (int, float)) or not 0 < duration <= 86400:
        raise ValueError("duration_s must be positive")
    layers = data.get("layers")
    if not isinstance(layers, list) or not layers or len(layers) > 128:
        raise ValueError("layers must contain 1..128 entries")
    for layer in layers:
        if not isinstance(layer, dict) or layer.get("role") not in ROLES:
            raise ValueError("each layer needs role voice/music/sfx/room_tone")
        path = Path(layer.get("path", ""))
        if not path.is_file():
            raise ValueError(f"missing audio layer: {path}")
        start = layer.get("start_s", 0)
        if not isinstance(start, (int, float)) or not 0 <= start < duration:
            raise ValueError("start_s outside timeline")
        layer["start_s"] = float(start)
        end = layer.get("end_s", duration)
        if not isinstance(end, (int, float)) or not start < float(end) <= duration + 0.02:
            raise ValueError("end_s outside timeline")
        layer["end_s"] = min(float(end), duration)
        layer["gain_db"] = _safe_gain(layer.get("gain_db", 0))
        layer["loop"] = bool(layer.get("loop", layer["role"] == "room_tone"))
    if not any(x["role"] == "voice" for x in layers):
        raise ValueError("at least one voice layer is required")
    return float(duration), layers

def _editorial_to_layers(data, anchor=Path.cwd()):
    """Expand a four-stem spotting plan and apply intentional bed drop windows."""
    duration = float(data["duration_s"])
    windows = [(float(w["start_s"]), float(w["end_s"]), w.get("scope", "music_and_sfx"))
               for w in data.get("silence_windows", [])]
    layers = []
    for role, cues in data.get("stems", {}).items():
        for cue in cues:
            start, end = float(cue["start_s"]), float(cue.get("end_s", duration))
            spans = [(start, end)]
            if role not in ("voice", "room_tone"):
                for wa, wb, scope in windows:
                    if scope not in ("all_beds", "music_and_sfx") and role != scope:
                        continue
                    next_spans = []
                    for a, b in spans:
                        if wb <= a or wa >= b:
                            next_spans.append((a, b))
                            continue
                        if a < wa:
                            next_spans.append((a, wa))
                        if wb < b:
                            next_spans.append((wb, b))
                    spans = next_spans
            for a, b in spans:
                if b - a > 0.01:
                    layers.append({"path": _resolve_path(cue["path"], anchor), "role": role, "start_s": a, "end_s": b,
                                   "gain_db": cue.get("gain_db", 0), "loop": role == "room_tone",
                                   "fade_in_s": cue.get("fade_in_s", 0), "fade_out_s": cue.get("fade_out_s", 0)})
    return {"schema": 1, "duration_s": duration, "layers": layers}

def mix(data, out: Path):
    duration, layers = _validate(data)
    inputs, filters = [], []
    buses = {role: [] for role in ROLES}
    for i, layer in enumerate(layers):
        path = str(Path(layer["path"]).resolve())
        if layer["loop"]:
            inputs += ["-stream_loop", "-1"]
        inputs += ["-i", path]
        clip_duration = max(0.01, float(layer.get("end_s", duration)) - float(layer["start_s"]))
        trim = f"atrim=duration={clip_duration:.6f},asetpts=PTS-STARTPTS"
        delay = max(0, round(layer["start_s"] * RATE))
        chain = f"aresample={RATE},aformat=sample_fmts=fltp:sample_rates={RATE}:channel_layouts=stereo,{trim}"
        if delay:
            chain += f",adelay={delay}|{delay}"
        if layer["gain_db"]:
            chain += f",volume={layer['gain_db']:.3f}dB"
        fade_in = float(layer.get("fade_in_s", 0) or 0)
        fade_out = float(layer.get("fade_out_s", 0) or 0)
        if fade_in > 0:
            chain += f",afade=t=in:st=0:d={min(fade_in, clip_duration / 2):.3f}"
        if fade_out > 0:
            chain += f",afade=t=out:st={max(0, clip_duration - fade_out):.3f}:d={min(fade_out, clip_duration / 2):.3f}"
        label = f"l{i}"
        filters.append(f"[{i}:a]{chain}[{label}]")
        buses[layer["role"]].append(f"[{label}]")
    bus_labels = {}
    for role, refs in buses.items():
        if refs:
            label = role
            filters.append("".join(refs) + f"amix=inputs={len(refs)}:duration=longest:normalize=0,aresample={RATE}[{label}]")
            bus_labels[role] = label
    voice = bus_labels["voice"]
    bed_roles = [r for r in ("music", "sfx", "room_tone", "diegetic") if r in bus_labels]
    if bed_roles:
        refs = "".join(f"[{r}]" for r in bed_roles)
        filters.append(refs + f"amix=inputs={len(bed_roles)}:duration=longest:normalize=0[bed]")
        filters.append("[bed]asplit=3[bl][bm][bh];[bl]lowpass=f=300[low];"
                       "[bm]highpass=f=300,lowpass=f=3000[mid];[bh]highpass=f=3000[high];"
                       f"[mid][{voice}]sidechaincompress=threshold=0.025:ratio=5:attack=15:release=180:makeup=1[midduck];"
                       "[low][midduck][high]amix=inputs=3:normalize=0[ducked]")
        filters.append(f"[{voice}][ducked]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.97,loudnorm=I=-16:TP=-1.5:LRA=11:print_format=summary[mix]")
    else:
        filters.append(f"[{voice}]alimiter=limit=0.97,loudnorm=I=-16:TP=-1.5:LRA=11:print_format=summary[mix]")
    out.parent.mkdir(parents=True, exist_ok=True)
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-y", *inputs, "-filter_complex", ";".join(filters),
           "-map", "[mix]", "-t", f"{duration:.6f}", "-ar", str(RATE), "-ac", "2", "-c:a", "pcm_s24le", str(out)]
    _run(cmd)
    report = audit(out, duration)
    report.update({"schema": 1, "output": str(out.resolve()), "layers": len(layers),
                   "roles": sorted({x["role"] for x in layers}), "ducking": bool(bed_roles)})
    return report

def audit(path: Path, expected=None):
    info = _probe(path)
    duration = float(info.get("format", {}).get("duration") or 0)
    raw = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", str(path), "-ac", "2", "-ar", str(RATE), "-f", "f32le", "pipe:1"])
    import numpy as np
    y = np.frombuffer(raw, dtype=np.float32)
    y = y[:len(y)//2*2].reshape(-1, 2)
    peak = float(np.max(np.abs(y))) if len(y) else 0.0
    rms = float(np.sqrt(np.mean(y*y)) + 1e-12) if len(y) else 0.0
    corr = float(np.corrcoef(y[:, 0], y[:, 1])[0, 1]) if len(y) and np.std(y[:, 0]) > 1e-8 and np.std(y[:, 1]) > 1e-8 else 1.0
    silence = 0.0
    if len(y):
        step = RATE
        blocks = y[:len(y)//step*step].reshape(-1, step, 2)
        brms = np.sqrt(np.mean(blocks*blocks, axis=(1, 2)) + 1e-12) if len(blocks) else np.array([rms])
        silence = float(np.mean(brms < 10 ** (-50 / 20)))
    checks = {"duration": expected is None or abs(duration - expected) <= 0.02,
              "true_peak": peak <= 0.999,
              "finite": bool(np.isfinite(y).all()) if len(y) else False,
              "mono_safe": corr > -0.25,
              "not_all_silent": rms > 1e-4}
    return {"duration_s": round(duration, 4), "sample_rate": RATE, "channels": 2,
            "peak_linear": round(peak, 6), "rms_dbfs": round(20*math.log10(rms), 3),
            "silence_ratio": round(silence, 4), "stereo_correlation": round(corr, 4),
            "checks": checks, "pass": all(checks.values())}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--plan", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--audit", type=Path)
    args = ap.parse_args()
    if args.audit:
        result = audit(args.audit)
    else:
        if not args.plan:
            ap.error("--plan or --audit is required")
        data = json.loads(args.plan.read_text("utf-8-sig"))
        if "stems" in data:
            data = _editorial_to_layers(data, args.plan.parent)
        else:
            for layer in data.get("layers", []):
                layer["path"] = _resolve_path(layer.get("path", ""), args.plan.parent)
        result = mix(data, args.out)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    if args.audit:
        args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    else:
        args.out.with_suffix(".json").write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False))

if __name__ == "__main__":
    main()

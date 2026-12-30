"""Mix a reviewed local sound edit at 48 kHz. All times are on the picture clock except source_in_s."""
from __future__ import annotations
import argparse, json, math, os, subprocess, tempfile
from pathlib import Path

import numpy as np

RATE = 48000
ROLES = ("voice", "scene_dialogue", "music", "sfx", "room_tone", "diegetic")
SCOPES = {"music_and_sfx": {"music", "sfx"}, "all_beds": set(ROLES[2:]),
          **{r: {r} for r in ROLES[2:]}}
FF = ["ffmpeg", "-nostdin", "-hide_banner", "-nostats"]
LOCAL = ["-protocol_whitelist", "file", "-format_whitelist",
         "mov,matroska,webm,avi,mpeg,mpegts,flv,asf,wav,mp3,flac,ogg,aac,aiff,wv,ac3"]
PCM = ["-f", "f32le", "-ar", str(RATE), "-ac", "2"]


def number(value, name, lo=0, hi=86400):
    if type(value) not in (int, float) or not lo <= value <= hi:
        raise ValueError(f"{name} must be between {lo} and {hi}")
    return float(value)


def local_file(anchor, name):
    path = (anchor / name).resolve(strict=True)
    root = os.getenv("CINECORE_PROJECT_ROOT")
    if not path.is_file() or root and not path.is_relative_to(Path(root).resolve()):
        raise ValueError("Choose local media inside the project")
    return path


def _editorial_to_layers(data):
    layers = []
    for role, cues in data["stems"].items():
        if role not in ROLES or not isinstance(cues, list):
            raise ValueError(f"Bad stem {role}")
        for cue in cues:
            if cue.get("role", role) != role:
                raise ValueError("Stem and cue role differ")
            layers.append(dict(cue, role=role))
    return dict(data, layers=layers)


def _validate(data, anchor):
    if data.get("schema") != 1:
        raise ValueError("expected schema 1")
    duration = number(data.get("duration_s"), "duration_s", .01)
    cues = data.get("layers")
    if not isinstance(cues, list) or not 1 <= len(cues) <= 10000:
        raise ValueError("layers must contain 1..10000 entries")
    layers = []
    for cue in cues:
        if not isinstance(cue, dict) or cue.get("role") not in ROLES:
            raise ValueError("Unknown audio role")
        item = cue.copy()
        layers.append(item)
        item["path"] = local_file(anchor, item["path"])
        start = number(item.get("start_s", 0), "start_s", 0, duration)
        end = number(item.get("end_s", duration), "end_s", start, duration)
        item["a"], item["b"] = round(start * RATE), round(end * RATE)
        if item["a"] >= item["b"]:
            raise ValueError("Empty clip")
        item["gain_db"] = number(item.get("gain_db", 0), "gain_db", -96, 24)
        for key in ("source_in_s", "fade_in_s", "fade_out_s"):
            item[key] = number(item.get(key, 0), key)
        # Automation is absolute on the picture clock, even across render blocks.
        for key, lo, hi in (("gain_points", -96, 24), ("pan_points", -1, 1)):
            points = item.get(key, [])
            if not isinstance(points, list) or len(points) > 20000:
                raise ValueError(f"Invalid {key}")
            prev = -1
            for t, v in points:
                at = round(RATE * number(t, key, start, end))
                if at <= prev:
                    raise ValueError(f"{key} must increase")
                number(v, key, lo, hi)
                prev = at
        item.setdefault("loop", item["role"] == "room_tone")
        if type(item["loop"]) is not bool or item["loop"] and item["role"] in ROLES[:2]:
            raise ValueError("Loop only non-speech layers with a boolean")
    for w in data.get("silence_windows", []):
        if w.get("scope", "music_and_sfx") not in SCOPES:
            raise ValueError("A bed drop must never mute speech")
        if number(w["start_s"], "drop in") >= number(w["end_s"], "drop out", 0, duration):
            raise ValueError("Invalid drop window")
        number(w.get("fade_s", .045), "drop fade", 0, 10)
    return duration, layers


def _decode(cue, offset, length):
    # Seek before opening long movies. Never decode minutes of unused material for a one-second handle.
    source = cue["source_in_s"] + offset / RATE
    cmd = FF + ["-v", "error", "-xerror"]
    if cue["loop"]:
        duration = subprocess.check_output(["ffprobe", "-v", "error", *LOCAL, "-show_entries",
            "format=duration", "-of", "csv=p=0", str(cue["path"])], text=True)
        source %= number(float(duration), "loop duration", 1/RATE)
        cmd += ["-stream_loop", "-1"]
    cmd += ["-ss", f"{source:.9f}", *LOCAL, "-i", str(cue["path"]), "-map", "0:a:0",
            "-af", "asetpts=N/SR/TB", "-t", f"{length/RATE:.9f}", *PCM, "pipe:1"]
    samples = np.frombuffer(subprocess.check_output(cmd), "<f4").reshape(-1, 2)[:length].copy()
    if not len(samples) or not np.isfinite(samples).all():
        raise ValueError(f"Empty or invalid audio at {source:.6f}s in {cue['path']}")
    if len(samples) + RATE // 500 < length and cue["role"] != "sfx":
        raise ValueError(f"Source ends early in {cue['role']} at {source:.6f}s in {cue['path']}")
    return samples


def _ramp(signal, offset, begin, end, first, last):
    lo, hi = max(offset, begin), min(offset + len(signal), end)
    if hi > lo:
        x = (np.arange(lo - begin, hi - begin, dtype=np.float32) / max(1, end - begin - 1))
        signal[lo-offset:hi-offset] *= (first + (last - first) * x)[:, None]


def _db(x):
    return round(10 * math.log10(float(np.mean(x*x)) + 1e-12), 2) if len(x) else -120.


def _automate(wave, cue, start):
    """Trim gain in dB and move a sound across the field without collapsing stereo."""
    for key in ("gain_points", "pan_points"):
        if not cue.get(key):
            continue
        times, values = np.asarray(cue[key], dtype=float).T
        curve = np.interp(np.arange(start, start+len(wave)), np.rint(times*RATE), values).astype("f")
        if key == "gain_points":
            wave *= (10 ** (curve/20))[:, None]
        else:
            wave[:, 0] *= np.sqrt(1-curve)
            wave[:, 1] *= np.sqrt(1+curve)


def _duck(signal, key, amount):
    """Follow phrases, not individual syllables. 60 ms anticipation and a gradual return."""
    if not amount:
        return
    step = RATE // 100
    powers = np.add.reduceat(np.mean(key*key, axis=1), np.arange(0, len(key), step)) / step
    drive = np.clip((10*np.log10(powers + 1e-12) + 43) / 15, 0, 1)
    held = np.lib.stride_tricks.sliding_window_view(np.pad(drive, (18, 6)), 25).max(axis=1)
    curve = np.convolve(np.pad(held, (12, 12), mode="edge"), np.hanning(25)/12, mode="valid")
    levels = 10 ** (-amount * curve / 20)
    signal *= np.interp(np.arange(len(signal)), np.arange(len(levels))*step, levels).astype("f")[:, None]


def _render(data, layers, total, raw, bed, music_duck):
    evidence = []
    speech_evidence = []
    # Bounded memory even on long films. Overlap supplies the envelope history across blocks.
    window = 30 * RATE
    for start in range(0, total, window):
        end = min(start + window, total)
        lo, hi = max(0, start - RATE), min(total, end + RATE)
        block = slice(start-lo, end-lo)
        active = [c for c in layers if c["a"] < hi and c["b"] > lo]
        buses = {r: np.zeros((hi-lo, 2), dtype="<f4") for r in ROLES}
        for c in active:
            a, b = max(c["a"], lo), min(c["b"], hi)
            wave = _decode(c, a-c["a"], b-a)
            wave *= 10 ** (c["gain_db"]/20)
            _automate(wave, c, a)
            limit = (c["b"] - c["a"]) // 2
            attack, release = (min(limit, round(RATE*c[k])) for k in ("fade_in_s", "fade_out_s"))
            _ramp(wave, a, c["a"], c["a"] + attack, 0, 1)
            stop = a + len(wave) if a + len(wave) < b else c["b"]
            _ramp(wave, a, stop-release, stop, 1, 0)
            buses[c["role"]][a-lo:a-lo+len(wave)] += wave
        for w in data.get("silence_windows", []):
            a, b, fade = (round(t*RATE) for t in (w["start_s"], w["end_s"], w.get("fade_s", .045)))
            if a-fade >= hi or b+fade <= lo:
                continue
            for role in SCOPES[w.get("scope", "music_and_sfx")]:
                _ramp(buses[role], lo, a-fade, a, 1, 0)
                _ramp(buses[role], lo, a, b, 0, 0)
                _ramp(buses[role], lo, b, b+fade, 0, 1)
        vo, scene = buses["voice"], buses["scene_dialogue"]
        policy_gain = number(data.get("mix_policy", {}).get("scene_dialogue_gain_db", 3),
                             "scene_dialogue_gain_db", -12, 12)
        scene *= 10 ** (policy_gain / 20)
        scene_duck = number(data.get("mix_policy", {}).get("scene_voice_duck_db", 14),
                            "scene_voice_duck_db", 0, 24)
        _duck(vo, scene, scene_duck)
        speech = vo + scene
        _duck(buses["music"], speech, music_duck)
        fx = buses["diegetic"] + buses["sfx"]
        _duck(fx, speech, min(3, music_duck))
        backing = buses["music"] + fx + buses["room_tone"]
        for c in active:
            if c["role"] != "scene_dialogue" or c["a"] >= end or c["b"] <= start:
                continue
            a, b = max(start, c["a"]), min(end, c["b"])
            s = slice(a-lo, b-lo)
            evidence.append({"start_s": round(a/RATE, 6), "end_s": round(b/RATE, 6),
                             "scene_dbfs": _db(scene[s]), "vo_dbfs": _db(vo[s]),
                             "bed_dbfs": _db(backing[s])})
        voice_db = _db(vo[block])
        bed_db = _db(backing[block])
        if voice_db > -60:
            speech_evidence.append({"start_s": round(start/RATE, 6), "end_s": round(end/RATE, 6),
                                    "voice_dbfs": voice_db, "bed_dbfs": bed_db,
                                    "headroom_db": round(voice_db - bed_db, 2)})
        (speech[block] + backing[block]).tofile(raw)
        if bed:
            backing[block].tofile(bed)
    return evidence, speech_evidence


def loudness(path, raw=False):
    args = PCM if raw else LOCAL
    log = subprocess.run(FF + args + ["-i", str(path), "-map", "0:a:0",
        "-af", "ebur128=peak=true:framelog=verbose", "-f", "null", "-"],
        check=True, stderr=subprocess.PIPE).stderr.decode(errors="replace")
    summary = log.rsplit("Summary:", 1)[-1]
    values = [float(summary.split(key, 1)[1].split()[0]) for key in ("I:", "Peak:", "LRA:")]
    return tuple(max(-120., v) for v in values)


def audit(path, expected=None):
    info = json.loads(subprocess.check_output(["ffprobe", "-v", "error", *LOCAL, "-select_streams", "a:0",
        "-show_entries", "stream=sample_rate,channels,duration", "-of", "json", str(path)]))["streams"][0]
    integrated, tp, lra = loudness(path)
    peak, count, quiet, finite = 0., 0, 0, True
    sums = np.zeros(2)
    squares = np.zeros(2)
    cross = 0.
    with subprocess.Popen(FF + ["-v", "error", *LOCAL, "-i", str(path), "-map", "0:a:0", *PCM, "pipe:1"],
                          stdout=subprocess.PIPE) as proc:
        while packet := proc.stdout.read(8*RATE):
            y = np.frombuffer(packet, "<f4").reshape(-1, 2)
            finite &= bool(np.isfinite(y).all())
            peak = max(peak, float(np.max(abs(y))))
            count += len(y)
            sums += y.sum(axis=0, dtype="d")
            squares += (y*y).sum(axis=0, dtype="d")
            cross += (y[:, 0]*y[:, 1]).sum(dtype="d")
            if _db(y) < -50:
                quiet += len(y)
        if proc.wait() or not count or not finite:
            raise ValueError("Invalid decoded audio")
    duration = float(info.get("duration", count/RATE))
    power = float(squares.sum()/(2*count))
    variance = squares - sums**2/count
    corr = (cross - sums.prod()/count)/math.sqrt(variance.prod()) if min(variance) > 1e-10 else 1.
    checks = {"duration": expected is None or abs(duration - expected) <= .002,
              "true_peak": tp <= -1, "finite": finite, "mono_safe": bool(corr > -.25),
              "not_all_silent": power > 1e-8}
    return {"duration_s": round(duration, 6), "sample_rate": int(info["sample_rate"]),
            "channels": info["channels"], "peak_linear": round(peak, 6),
            "rms_dbfs": round(10*math.log10(power+1e-12), 3),
            "integrated_lufs": integrated, "true_peak_dbtp": tp, "lra_lu": lra,
            "silence_ratio": round(quiet/count, 4), "stereo_correlation": round(float(corr), 5),
            "checks": checks, "pass": all(checks.values())}


def mix(data, out, anchor=Path.cwd()):
    if "stems" in data:
        data = _editorial_to_layers(data)
    duration, layers = _validate(data, anchor)
    roles = sorted({c["role"] for c in layers})
    has_bed = bool(set(roles).intersection(ROLES[2:]))
    bed_output = out.with_name(out.stem + ".bed.wav")
    if out.suffix.lower() != ".wav" or any(c["path"] in (out.resolve(), bed_output.resolve()) for c in layers):
        raise ValueError("Choose a WAV output distinct from your sources")
    policy = data.get("mix_policy", {})
    music_duck = number(policy.get("music_duck_db", 4), "music_duck_db", 0, 24)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        folder = Path(temp)
        raw, bed = folder/"mix.raw", folder/"bed.raw"
        with raw.open("wb") as f, bed.open("wb") as g:
            evidence, speech_evidence = _render(data, layers, round(duration*RATE), f, g if has_bed else None, music_duck)
        level, peak, _ = loudness(raw, True)
        gain = min(24., -16-level, -1.7-peak + 4) if level > -70 else min(0., -1.7-peak)
        # Fixed program gain preserves the original pauses. Limit only short peaks, compensate lookahead.
        for source, dest in [(raw, out), (bed, bed_output)][:1+has_bed]:
            filt = f"volume={gain:.4f}dB"
            if source == raw:
                filt += ",aresample=192000,alimiter=limit=0.81:level=0:latency=1:attack=4:release=90,aresample=48000"
            subprocess.run(FF + ["-v", "error", *PCM, "-i", str(source), "-af", filt,
                                 "-c:a", "pcm_s24le", str(folder/dest.name)], check=True)
        report = audit(folder/out.name, duration)
        if has_bed:
            (folder/bed_output.name).replace(bed_output)
        (folder/out.name).replace(out)
    report.update({"schema": 1, "output": str(out.resolve()), "layers": len(layers), "roles": roles,
                   "program_gain_db": round(gain, 3), "scene_windows": evidence,
                   "ducking": bool(set(roles) & set(ROLES[:2])) and (has_bed or len(roles) > 1),
                   # Keep zero as a real source clock. Omitting it loses the
                   # provenance of a trim that begins at the source head.
                   "source_offsets_s": [round(c["source_in_s"], 6) for c in layers
                                        if c["role"] in ("scene_dialogue", "diegetic")
                                        and "source_in_s" in c],
                   "speech_windows": speech_evidence,
                   "bed_output": str(bed_output.resolve()) if has_bed else None})
    return report


def main():
    ap = argparse.ArgumentParser()
    which = ap.add_mutually_exclusive_group(required=True)
    which.add_argument("--plan", type=Path)
    which.add_argument("--audit", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    if args.audit:
        if args.out.resolve() == args.audit.resolve() or args.out.suffix.lower() != ".json":
            ap.error("Audit output must be a separate JSON file")
        result, report = audit(args.audit.resolve()), args.out
    else:
        report = args.out.with_suffix(".json")
        if args.plan.resolve() == report.resolve():
            ap.error("Use a WAV stem different from the plan to preserve the JSON input")
        data = json.loads(args.plan.read_text("utf-8-sig"))
        result = mix(data, args.out, args.plan.resolve().parent)
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_text(json.dumps(result, indent=2, ensure_ascii=False, allow_nan=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()

"""Render an agent's frame decisions to a local workprint. No Studio approvals."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

try:
    from .source_reuse_policy import validate_plan as validate_source_reuse
except ImportError:
    from source_reuse_policy import validate_plan as validate_source_reuse

MODES = {"low": (450, 23, "veryfast"), "medium": (720, 19, "veryfast"), "high": (1080, 16, "fast")}
STILLS = {".jpg", ".jpeg", ".png", ".webp"}
SOUND_FIELDS = {"keep_source_audio", "diegetic_dialogue", "dialogue_kind", "source_audio_gain_db",
                "pre_lap_s", "tail_s", "sound_reason", "audio_from_us", "audio_until_us"}
FF = ["ffmpeg", "-nostdin", "-v", "error", "-xerror"]
LOCAL = ["-protocol_whitelist", "file", "-format_whitelist",
         "mov,matroska,webm,avi,mpeg,mpegts,flv,asf,wav,mp3,flac,ogg,aac,aiff,png_pipe,jpeg_pipe,webp_pipe"]


def require(ok, message):
    if not ok:
        raise ValueError(message)


def integer(n, lo, hi, label):
    require(type(n) is int and lo <= n <= hi, f"Invalid {label}: {n}")
    return n


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def probe(path):
    return json.loads(sp.check_output(["ffprobe", "-v", "error", *LOCAL,
        "-show_entries", "stream=codec_type,width,height,duration,nb_frames,sample_rate",
        "-of", "json", path], timeout=45))["streams"]


def source(root, name, record):
    require(isinstance(name, str) and name and ":" not in name and not name.startswith(("/", "\\"))
            and ".." not in Path(name).parts, "Use a relative local asset path")
    p = (root / name).resolve(strict=True)
    require(p.is_relative_to(root) and p.is_file(), f"Outside project: {name}")
    require(record["review"] is True and isinstance(record["source"], str) and record["source"].strip(),
            f"Missing provenance or permission for a local review: {name}")
    require(record["sha256"] == digest(p), f"Changed asset: {name}")
    streams = probe(p)
    durations = [float(s["duration"]) for s in streams if s.get("duration")]
    return p, {k["codec_type"] for k in streams}, (max(durations) if durations else None)


def verify(p, frames, fps, audio):
    tracks = {s["codec_type"]: s for s in probe(p)}
    v = tracks["video"]
    require(int(v["nb_frames"]) == frames and abs(float(v["duration"]) * fps - frames) < .01,
            f"Short picture or wrong frame count: {p.name}")
    if audio:
        require("audio" in tracks and abs(float(tracks["audio"]["duration"]) - frames/fps) <= .002,
                "Audio does not cover the cut")


def seek(us, p):
    return ["-ss", f"{us/1e6:.6f}", *LOCAL, "-i", p]


def picture(c, files, n, fps, mode, dest):
    h, crf, preset = MODES[mode]
    w = h * 16 // 9
    path = files[c["asset"]][0]
    still = path.suffix.lower() in STILLS
    cmd = FF + ([*LOCAL, "-i", path] if still else seek(c["in_us"], path))
    inset = c.get("inset", 100)
    x, y = (max(2, round(i*inset/200)*2) for i in (w, h))
    chain = "loop=-1:1:0," if still else ""
    chain += (f"setpts=PTS-STARTPTS,fps={fps}:round=near,scale={x}:{y}:"
              f"force_original_aspect_ratio=decrease:force_divisible_by=2:reset_sar=1,"
              f"pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1")
    graph = f"[0:v:0]{chain}"
    for direction, offset in [("in", 0), ("out", n - c.get("fade_out", 0))]:
        length = c.get("fade_" + direction, 0)
        if length:
            graph += f",fade=t={direction}:s={offset}:n={length}"
    if "overlay" in c:
        cmd += [*LOCAL, "-i", files[c["overlay"]][0]]
        graph += f"[pic];[1:v:0]scale={w}:{h},format=rgba"
        fade = c.get("overlay_fade_out", 0)
        if fade:
            graph += f",loop=-1:1:0,setpts=N/{fps}/TB,fade=t=out:s={n-fade}:n={fade}:alpha=1"
        graph += "[art];[pic][art]overlay"
    sp.run(cmd + ["-filter_complex", graph+",format=yuv420p[v]", "-map", "[v]", "-an",
        "-frames:v", str(n), "-c:v", "libx264", "-preset", preset, "-crf", str(crf),
        "-threads", "4", "-video_track_timescale", str(fps*1000), dest],
        check=True, timeout=1800)
    verify(dest, n, fps, False)


def render(plan, out_dir, mode, cache=False):
    start = time.monotonic()
    require(not out_dir.exists(), "Choose a fresh output directory")
    plan = plan.resolve(strict=True)
    root = plan.parent
    require(plan.stat().st_size < 8 << 20, "Plan too large")
    data = json.loads(plan.read_text("utf-8-sig"))
    require(data["schema"] == 1, "Expected schema 1")
    fps = integer(data["fps"], 12, 60, "fps")
    frames = integer(data["frames"], 1, fps * 14400, "frames")
    cuts, sound, assets = data["cuts"], data["sound"], data["assets"]
    sound_mode = "none" if sound is None else sound.get("mode", "master")
    require(sound_mode in {"none", "master", "source_control", "production_mix", "txt_independent", "hybrid"},
            f"Invalid sound mode: {sound_mode}")
    require(1 <= len(cuts) <= 10000 and cuts[0]["at"] == 0 and 1 <= len(assets) <= 10000,
            "Start at frame 0 with at least one local asset")
    files = {name: source(root, name, entry) for name, entry in assets.items()}
    for name, entry in assets.items():
        observed_duration = files[name][2]
        if observed_duration is not None and files[name][0].suffix.lower() not in STILLS:
            entry["source_duration_us"] = round(observed_duration * 1_000_000)
    reuse_report = validate_source_reuse(data)
    sizes = []
    for c, nxt in zip(cuts, cuts[1:] + [{"at": frames}]):
        a = c["asset"]
        n = integer(nxt["at"], 1, frames, "next frame") - integer(c["at"], 0, frames-1, "frame")
        require(n > 0 and "video" in files[a][1], f"Check order and picture at {c['at']}")
        require(isinstance(c["why"], str) and c["why"].strip(), f"Missing edit reason at {c['at']}")
        require(not set(c) - SOUND_FIELDS - {"asset","in_us","at","why","inset","overlay","fade_in","fade_out","overlay_fade_out","until_us","scene_id","scene_key"},
                "Unsupported cut field")
        still = files[a][0].suffix.lower() in STILLS
        minimum = integer(assets[a].get("picture_from_us", 0), 0, 86400_000000, "picture_from_us")
        integer(c["in_us"], minimum, 0 if still else 86400_000000, "in_us")
        if "until_us" in c:
            integer(c["until_us"], c["in_us"]+math.ceil(n*1e6/fps), 86400_000000,
                    f"trim limit at frame {c['at']}")
        duration = files[a][2]
        if duration is not None and not still:
            require(c["in_us"] + math.ceil(n*1e6/fps) <= round(duration*1e6) + 2_000,
                    f"Source ends before cut at frame {c['at']}")
        integer(c.get("inset", 100), 1, 100, "inset")
        for key in ["fade_in", "fade_out"]:
            integer(c.get(key, 0), 0, n, key)
        if "overlay" in c:
            require(files[c["overlay"]][0].suffix.lower() == ".png", "Use PNG overlays")
        integer(c.get("overlay_fade_out",0), 0, n if "overlay" in c else 0, "overlay_fade_out")
        sizes.append(n)
    if sound is not None:
        master, kinds, _ = files[sound["asset"]]
        require("audio" in kinds, "Missing audio stream")
        integer(sound["in_us"], 0, 86400_000000, "audio in_us")
        gain = sound.get("gain_db", 0)
        require(type(gain) in (float, int) and math.isfinite(gain) and -96 <= gain <= 12, "Invalid gain")
    out_dir.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out_dir.parent) as folder:
        tmp = Path(folder)
        pieces = root / ".cinecore-reel" if cache else tmp
        if cache:
            pieces.mkdir(exist_ok=True)
            require(pieces.resolve() == pieces and not pieces.is_symlink(), "Invalid cache directory")
        entries, hits, written = [], 0, 0
        for i, (c, n) in enumerate(zip(cuts, sizes)):
            spec = {k:v for k,v in c.items() if k not in ("at", "why", "until_us") and k not in SOUND_FIELDS}
            hashes = [assets[c[k]]["sha256"] for k in ("asset","overlay") if k in c]
            key = hashlib.sha256(json.dumps([2 if "overlay" in c else 1, mode, MODES[mode], fps, n, spec, hashes],
                                            sort_keys=True).encode()).hexdigest()
            segment = next((p for p in pieces.glob(key+"-*.mp4") if p.is_file() and
                            p.resolve().parent == pieces and digest(p) == p.stem[65:]), None)
            if segment:
                hits += 1
            else:
                part = tmp / f"{i}.mp4"
                picture(c, files, n, fps, mode, part)
                segment = pieces / f"{key}-{digest(part)}.mp4"
                require(not segment.is_symlink() and not segment.exists(), "Corrupt cached segment")
                part.rename(segment)
                written += segment.stat().st_size
            entries += [f"file {segment.name}", f"duration {n/fps:.6f}"]
        result = tmp / "review"
        result.mkdir()
        movie = result / "review.mp4"
        with tempfile.NamedTemporaryFile(dir=pieces, mode="w", encoding="ascii", suffix=".txt",
                                         delete=False) as fp:
            listing = Path(fp.name)
            fp.write("\n".join(entries)+"\n")
        try:
            cmd = FF + ["-protocol_whitelist", "file", "-f", "concat", "-safe", "1", "-i", listing]
            if sound is not None:
                cmd += seek(sound["in_us"], master)
            cmd += ["-map", "0:v:0", "-c:v", "copy"]
            if sound is not None:
                cmd += ["-map", "1:a:0", "-af",
                        f"aresample=48000,atrim=end_sample={round(frames*48000/fps)},volume={gain}dB",
                        "-c:a", "aac", "-b:a", "256k"]
            sp.run(cmd + ["-movflags", "+faststart", movie],
                   check=True, timeout=1800)
        finally:
            listing.unlink(missing_ok=True)
        verify(movie, frames, fps, sound is not None)
        status = {"status": "WORKPRINT", "mode": mode, "sound_mode": sound_mode,
                  "frames": frames, "fps": fps, "cuts": len(cuts),
                  "source_reuse_policy": reuse_report,
                  "reused": hits, "encoded_bytes": written, "movie_bytes": movie.stat().st_size,
                  "seconds": round(time.monotonic()-start, 3), "out_dir": str(out_dir.resolve())}
        (result/"decisions.json").write_text(json.dumps({"review": status, "plan": data},
            indent=2, ensure_ascii=False), "utf-8")
        result.rename(out_dir)
        return status


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--plan", type=Path, required=True)
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--mode", choices=MODES, default="medium")
    ap.add_argument("--cache", action="store_true")
    try:
        print(json.dumps(render(**vars(ap.parse_args()))))
    except (OSError, ValueError, KeyError, TypeError, sp.SubprocessError) as e:
        ap.error(str(e))

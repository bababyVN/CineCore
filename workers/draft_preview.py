"""Offline composite of CineCore draft layers and mastered audio, or a fast V1 proxy."""

from __future__ import annotations

import argparse
import json
import math
import os
import re
from pathlib import Path
import subprocess
import tempfile

import numpy as np

SR = 48000
FF = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error", "-y"]
LOCAL = ["-protocol_whitelist", "file,pipe"]


def run(*args):
    subprocess.run(list(map(str, args)), check=True, timeout=1800)


def samples(t):
    return (t * SR + 500_000) // 1_000_000


def frames_at(t, fps):
    # Match the Rust interchange exporters on exact half-frame boundaries.
    return (t * fps + 500_000) // 1_000_000


def inspect(draft, max_seconds=None):
    data = json.loads((draft / "draft_content.json").read_text(encoding="utf-8-sig"))
    total = data["duration"]
    if not isinstance(total, int) or not 0 < total <= 14_400_000_000:
        raise ValueError("A positive duration up to 4 hours is required")
    limit = total
    if max_seconds is not None:
        if not math.isfinite(max_seconds) or max_seconds <= 0:
            raise ValueError("Expected a positive preview length")
        limit = min(total, round(max_seconds * 1e6))
    materials = {
        item["id"]: item
        for key in ("videos", "audios")
        for item in data["materials"][key]
    }
    videos, audios = [], []
    cursor = 0
    for track in data["tracks"]:
        channel = track["name"].split("_", 1)[0]
        if channel not in ("V1", "A1", "A2", "A3", "A4", "A5"):
            continue
        for seg in sorted(
            track["segments"], key=lambda s: s["target_timerange"]["start"]
        ):
            media = materials[seg["material_id"]]
            p = Path(media["path"]).resolve(strict=True)
            if not p.is_file():
                raise ValueError(f"Missing draft media {p.name}")
            target, source = seg["target_timerange"], seg["source_timerange"]
            start, dur = target["start"], target["duration"]
            if (
                start < 0
                or dur <= 0
                or start + dur > total
                or source["start"] < 0
                or source["duration"] <= 0
            ):
                raise ValueError(f"Invalid {channel} timerange")
            gain = float(seg.get("volume", 1))
            if not math.isfinite(gain) or not 0 <= gain <= 32:
                raise ValueError("Invalid audio gain")
            if channel == "V1":
                if start != cursor:
                    raise ValueError(f"V1 gap or overlap at {cursor} us")
                cursor += dur
            if start >= limit:
                continue
            length = min(dur, limit - start)
            item = (p, start, length, source["start"], max(1, round(source["duration"] * length / dur)))
            if channel == "V1":
                videos.append((*item, media.get("type") == "photo"))
                if not media.get("has_audio"):
                    continue
            if gain > 0 and seg.get("visible", True):
                audios.append((*item, gain))
    if cursor != total:
        raise ValueError("Missing end of V1")
    return limit, videos, audios


def mix(total, audio, pcm):
    """Stream in chunks, with a disk-backed mix so long episodes do not exhaust RAM."""
    output = np.memmap(pcm, dtype="<f4", mode="w+", shape=(samples(total), 2))
    try:
        for p, start, dur, off, src, gain in audio:
            left, right = samples(start), samples(start + dur)
            speed = src / dur
            if not 0.25 <= speed <= 4:
                raise ValueError("Unsupported audio speed")
            chain = []
            while speed < 0.5:
                chain.append("atempo=0.5")
                speed *= 2
            if abs(speed - 1) > 0.0001:
                chain.append(f"atempo={speed:.8f}")
            cmd = [
                *FF,
                *LOCAL,
                "-ss",
                str(off / 1e6),
                "-t",
                str(src / 1e6),
                "-i",
                str(p),
                "-map",
                "0:a:0",
                "-vn",
            ]
            if chain:
                cmd += ["-af", ",".join(chain)]
            cmd += ["-ar", str(SR), "-ac", "2", "-f", "f32le", "-"]
            written = 0
            with subprocess.Popen(cmd, stdout=subprocess.PIPE) as proc:
                while block := proc.stdout.read(SR * 8):
                    part = np.frombuffer(block, dtype="<f4").reshape(-1, 2)
                    n = min(len(part), right - left)
                    if n > 0:
                        output[left : left + n] += part[:n] * gain
                        left += n
                        written += n
                if proc.wait() or not written:
                    raise RuntimeError(f"No usable audio in {p.name}")
        output.flush()
    finally:
        del output


def hud_filter(node):
    n = node["node"]
    tag = re.sub(r"[^a-zA-Z0-9_.-]", "_", node.get("chosen_atom_id") or "none")[:28]
    tier = re.sub(r"[^a-zA-Z]", "", n.get("tier", ""))[:12]
    text = f'B{int(n["id"]):03d} | {tier} | {tag}'
    font = r"fontfile='C\:/Windows/Fonts/consola.ttf':" if os.name == "nt" else ""
    return f",drawtext={font}text='{text}':x=14:y=14:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.68:boxborderw=5"


def render(draft, out, cli, height=720, fps=30, proxy=False, max_seconds=None, hud=None, replace=False):
    if height % 2 or not 240 <= height <= 2160 or not 6 <= fps <= 60:
        raise ValueError("Expected an even 240–2160 height and 6–60 fps")
    if out.suffix.lower() != ".mp4" or (out.exists() and not replace):
        raise ValueError("Choose a new MP4 path")
    total, videos, audios = inspect(draft, max_seconds)
    if any(p == out.resolve() for p, *_ in videos + audios):
        raise ValueError("Preview cannot overwrite an input clip")
    if frames_at(total, fps) < 1:
        raise ValueError("Preview shorter than a frame")
    labels = json.loads(hud.read_text(encoding="utf-8-sig"))["nodes"] if hud else None
    if __package__:
        from .draft_layers import Layers
    else:
        from draft_layers import Layers
    layers = (
        None if proxy or os.environ.get("CINECORE_PROXY_ONLY") == "1" else Layers(draft)
    )
    details = {}
    out.parent.mkdir(exist_ok=True, parents=True)
    canvas = json.loads((draft / "draft_content.json").read_text(encoding="utf-8-sig")).get("canvas_config", {})
    width = max(2, round(height * canvas.get("width", 1920) / (2 * max(canvas.get("height", 1080), 1))) * 2)
    with tempfile.TemporaryDirectory(dir=out.parent) as folder:
        tmp = Path(folder)
        raw = tmp / "program.f32"
        mix(total, audios, raw)
        run(
            *FF,
            "-f",
            "f32le",
            "-ar",
            SR,
            "-ac",
            2,
            "-i",
            raw,
            "-c:a",
            "pcm_f32le",
            tmp / "mix.wav",
        )
        run(
            cli,
            "master-program",
            "--input",
            tmp / "mix.wav",
            "--out",
            tmp / "master.wav",
        )
        parts = []
        for i, (p, start, dur, off, src, photo) in enumerate(videos):
            n = frames_at(start + dur, fps) - frames_at(start, fps)
            if n <= 0:
                continue
            name = f"shot-{i:06d}.mp4"
            opt = (
                ["-loop", "1", "-framerate", fps]
                if photo
                else ["-ss", off / 1e6, "-t", src / 1e6]
            )
            fit = f"scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_color_matrix=bt709:out_range=tv,setsar=1"
            if layers and layers.has_blur(i):
                canvas_filter = (
                    f"split[bg][fg];[bg]scale={width}:{height}:force_original_aspect_ratio=increase:out_color_matrix=bt709:out_range=tv,"
                    f"crop={width}:{height},setsar=1,boxblur={max(2,height//32)}:2[fill];"
                    f"[fg]{fit}[center];[fill][center]overlay=(W-w)/2:(H-h)/2:shortest=1"
                )
            else:
                canvas_filter = f"{fit},pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=0x08141b"
            filt = (
                f"setpts=(PTS-STARTPTS)*{dur / src:.9f},fps={fps},{canvas_filter},"
                f"tpad=stop_mode=clone:stop_duration={dur / 1e6:.5f},format=yuv420p,"
                "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
            )
            if labels:
                filt += hud_filter(labels[i])
            run(
                *FF,
                *LOCAL,
                *opt,
                "-i",
                p,
                *(
                    layers.shot(i, filt, tmp, parts, width, height, fps)
                    if layers
                    else ["-vf", filt]
                ),
                "-frames:v",
                n,
                "-an",
                "-c:v",
                "libx264",
                "-threads",
                3,
                "-preset",
                "veryfast",
                "-crf",
                17,
                "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
                "-video_track_timescale",
                fps * 1000,
                tmp / name,
            )
            parts.append(f"file '{name}'\nduration {n / fps:.9f}\n")
        (tmp / "parts.txt").write_text("".join(parts), encoding="ascii")
        if layers:
            details = layers.finish(tmp, width, height, fps, total)
        else:
            run(
                *FF,
                "-f",
                "concat",
                "-safe",
                1,
                "-i",
                tmp / "parts.txt",
                "-i",
                tmp / "master.wav",
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "256k",
                "-movflags",
                "+faststart",
                "-af",
                f"apad,atrim=end_sample={samples(total)}",
                tmp / "review.mp4",
            )
        check = subprocess.check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,duration,nb_frames",
                "-of",
                "json",
                str(tmp / "review.mp4"),
            ],
            timeout=20,
        )
        streams = {s["codec_type"]: s for s in json.loads(check)["streams"]}
        if (
            int(streams["video"]["nb_frames"]) != frames_at(total, fps)
            or abs(float(streams["audio"]["duration"]) - total / 1e6) > 0.05
        ):
            raise ValueError(f"Preview clock differs from draft ({total}us @ {fps}fps): {streams}")
        if replace:
            (tmp / "review.mp4").replace(out)
        else:
            (tmp / "review.mp4").rename(out)
    return dict(
        output=str(out),
        shots=len(videos),
        audio_segments=len(audios),
        duration_us=total,
        scope="CineCore V1–V6, text, motion, dissolves and A1–A5. Editor interpolation may differ."
        if layers
        else "V1 and A1–A5 proxy.",
        **details,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--draft", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--height", type=int, default=720)
    parser.add_argument("--fps", type=int, default=30)
    parser.add_argument("--proxy", action="store_true")
    parser.add_argument("--hud", type=Path)
    parser.add_argument("--max-seconds", type=float)
    parser.add_argument("--replace", action="store_true")
    print(json.dumps(render(**vars(parser.parse_args())), ensure_ascii=False))

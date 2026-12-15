"""Local, bounded audio/video review. No upload, API key or model required."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess
import tempfile

import cv2
from filelock import FileLock
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageOps

REVIEW_FORMAT = 2
MAX_ZOOMS = 4
MEDIA = {".mkv", ".mp4", ".mov", ".webm", ".avi", ".m4v"}
DARK, TEAL, GOLD, WHITE = "#0b1422", "#48d7bd", "#f7b750", "#f0f5fa"


def command(args, timeout=120):
    return subprocess.run(args, check=True, timeout=timeout, capture_output=True).stdout


def probe(path):
    info = json.loads(command(["ffprobe", "-v", "error", "-protocol_whitelist", "file,pipe",
                              "-show_entries", "format=duration:stream=codec_type,avg_frame_rate",
                              "-of", "json", str(path)], 20))
    types = [x["codec_type"] for x in info["streams"]]
    if "video" not in types:
        raise ValueError("No video stream")
    return round(float(info["format"]["duration"])*1000), "audio" in types


def stamp(ms):
    return f"{ms//60000:02}:{ms//1000%60:02}.{ms%1000:03}"


def font(size):
    for name in ("DejaVuSans.ttf", "arial.ttf", "segoeui.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default(size=size)


def transcript(path, start, end, budget=1600):
    if not path or not path.is_file():
        return []
    if path.suffix.lower() not in (".srt", ".vtt") or path.stat().st_size > 8_000_000:
        raise ValueError("Expected SRT or VTT under 8 MB")
    def ms(h, m, s, x):
        return ((int(h or 0)*60+int(m))*60+int(s))*1000+int(x)
    time = r"(?:(\d+):)?(\d\d):(\d\d)[.,](\d{3})"
    lines = []
    for block in re.split(r"\n\s*\n", path.read_text(encoding="utf-8-sig")):
        m = re.search(time + r"\s*-->\s*" + time + r"[^\n]*\n", block)
        if m and ms(*m.groups()[:4]) < end and ms(*m.groups()[4:]) > start:
            text = re.sub(r"<[^>]*>", "", " ".join(block[m.end():].split()))[:budget]
            lines.append([ms(*m.groups()[:4]), text])
            budget -= len(text)
            if budget <= 0 or len(lines) >= 50:
                break
    return lines


def audio_metrics(video, start, end, step, has_audio):
    if not has_audio:
        return {"has_audio": False, "step_ms": step}
    # Analyse channels before downmixing. FFmpeg's stereo-to-mono rematrix can add
    # 3 dB to centred dialogue, falsely labelling clean samples as clipped.
    raw = command(["ffprobe", "-v", "error", "-protocol_whitelist", "file,pipe",
                   "-select_streams", "a:0", "-show_entries", "stream=channels,sample_rate",
                   "-of", "json", str(video)], 20)
    stream = json.loads(raw)["streams"][0]
    channels, rate = int(stream["channels"]), int(stream["sample_rate"])
    if not (1 <= channels <= 32 and 8000 <= rate <= 384000):
        raise ValueError("Unsupported audio layout or sample rate")
    args = ["ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file,pipe",
            "-ss", str(start/1000), "-i", str(video), "-t", str((end-start)/1000),
            "-map", "0:a:0", "-vn", "-f", "f32le", "-"]
    hop = round(rate*step/1000)
    bins = np.fft.rfftfreq(hop, 1/rate)
    band = (bins >= 40) & (bins <= 150)
    window = np.hanning(hop).astype(np.float32)[None,:,None]
    bass, powers, peak, clipped = [], [], 0., 0
    # Keep the peak working set bounded even for 5.1, 96 kHz or longer videos.
    chunk = max(1,min(1000//step, 400_000//(channels*hop)))
    with subprocess.Popen(args, stdout=subprocess.PIPE) as proc:
        while block := proc.stdout.read(chunk*hop*channels*4):
            pcm = np.frombuffer(block, dtype="<f4")
            magnitude = np.abs(pcm)
            peak = max(peak, float(magnitude.max()))
            clipped += int(np.count_nonzero(magnitude >= .9999))
            frames = np.pad(pcm, (0, -len(pcm)%(channels*hop))).reshape(-1,hop,channels)
            powers.extend(np.mean(frames**2,axis=(1,2)))
            fft = np.fft.rfft(frames*window, axis=1)
            bass.extend(np.sqrt(np.mean(np.sum(abs(fft[:,band,:])**2,axis=1),axis=1))/hop)
        if proc.wait():
            raise ValueError("Cannot decode audio")
    if not powers:
        return {"has_audio": False, "step_ms": step}
    db = 10*np.log10(np.maximum(powers,1e-12))
    bass = np.asarray(bass)
    attack = np.diff(bass, prepend=bass[0])
    peaks = []
    for i in np.argsort(-attack):
        if attack[i] < max(.001, .2*bass.max()) or len(peaks) == 10:
            break
        t = start + int(i)*step
        if all(abs(t-other) >= 300 for other in peaks):
            peaks.append(t)
    edges = np.flatnonzero(np.diff(np.r_[False, db < -46, False])).reshape(-1, 2)
    silences = [[start+int(a)*step, min(end, start+int(b)*step)] for a, b in edges if (b-a)*step >= 250]
    return {"has_audio": True, "step_ms": step, "sample_peak_dbfs": round(float(20*np.log10(max(1e-6, peak))), 2),
            "channels":channels, "sample_rate":rate, "clipped_samples": clipped, "silences_ms": silences,
            "bass_attacks_ms": sorted(peaks), "rms_dbfs": db.round(2).tolist(),
            "bass": (bass/max(float(max(bass)), 1e-6)).round(4).tolist()}


def frames_at(video, times):
    cap = cv2.VideoCapture(str(video), cv2.CAP_FFMPEG)
    if not cap.isOpened():
        raise ValueError("Video decoder unavailable")
    try:
        last = -10000
        for ts in times:
            if ts-last > 500 or last < 0:
                cap.set(cv2.CAP_PROP_POS_MSEC, ts)
            ok, frame = cap.read()
            if not ok:
                break
            actual = round(cap.get(cv2.CAP_PROP_POS_MSEC))
            while actual < ts-15 and actual >= last:
                ok, nxt = cap.read()
                if not ok:
                    break
                pos = round(cap.get(cv2.CAP_PROP_POS_MSEC))
                if pos <= actual:
                    break
                frame, actual = nxt, pos
            last = actual
            yield ts, cv2.resize(frame, (320, max(1, round(frame.shape[0]*320/frame.shape[1]))),
                                 interpolation=cv2.INTER_AREA)
    finally:
        cap.release()


def motion(video, start, end, hz=30):
    """Compute optical flow and luminance discontinuity only for a short local window."""
    if end <= start or end-start > 5000 or not 15 <= hz <= 60:
        raise ValueError("Motion window must be 1–5000 ms at 15–60 Hz")
    times = [start+round(i*1000/hz) for i in range(math.ceil((end-start)*hz/1000))]
    prev, values = None, []
    for t, frame in frames_at(video, times):
        gray = cv2.resize(cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY), (160, 90))
        if prev is not None:
            flow = cv2.calcOpticalFlowFarneback(prev, gray, None, .5, 2, 13, 2, 5, 1.1, 0)
            strength = float(np.mean(np.linalg.norm(flow, axis=2)))
            delta = float(cv2.absdiff(prev, gray).mean())/255
            values.append({"ms": t, "flow": round(strength, 4), "delta": round(delta, 4)})
        prev = gray
    return values


def refine_cut(video, center_ms, radius_ms=250, fps=30):
    """Return a bounded suggestion, never move locked dialogue or change files."""
    duration, sound = probe(video)
    if not 0 <= center_ms <= duration or not 30 <= radius_ms <= 1000:
        raise ValueError("Invalid refinement range")
    lo, hi = max(0, center_ms-radius_ms), min(duration, center_ms+radius_ms)
    metrics = motion(video, lo, hi, fps)
    wave = audio_metrics(video, lo, hi, 10, sound)
    levels = 10**(np.array(wave.get("rms_dbfs", [-120]))/20)
    onsets = np.maximum(0, np.diff(levels, prepend=levels[0]))
    if not metrics:
        return {"cut_ms": center_ms, "shift_ms": 0, "confidence": 0.0}
    flow_peak = max(.2, max(x["flow"] for x in metrics))
    best = (0., center_ms)
    for item in metrics:
        i = round((item["ms"]-lo)/10)
        onset = max(onsets[max(0, i-2):i+2], default=0)/max(.01, max(onsets))
        score = .5*onset + .25*min(1., item["delta"]/.22) + .25*item["flow"]/flow_peak
        score -= .14*abs(item["ms"]-center_ms)/radius_ms
        if score > max(.22, best[0]):
            best = score, item["ms"]
    return {"cut_ms": best[1], "shift_ms": best[1]-center_ms, "confidence": round(float(best[0]), 3)}


def contact_sheets(folder, video, times):
    pages, actual = [], []
    canvas = None
    for i, (ts, frame) in enumerate(frames_at(video, times)):
        if i % 16 == 0:
            canvas = Image.new("RGB", (1290, 828), DARK)
            pages.append(canvas)
        col, row = i % 4, (i % 16)//4
        x, y = 5+col*321, 4+row*206
        tile = ImageOps.pad(Image.fromarray(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB)), (320, 180), color=DARK)
        canvas.paste(tile, (x, y))
        draw = ImageDraw.Draw(canvas)
        draw.text((x+6, y+182), f"{i+1:02}   /   {stamp(ts)}", fill=TEAL, font=font(15))
        actual.append(ts)
    if not pages:
        raise ValueError("No decodable frames in this window")
    paths = []
    for i, page in enumerate(pages, 1):
        name = f"sheet_{i:02}.jpg"
        page.save(folder / name, quality=82, optimize=True)
        paths.append(name)
    return paths, actual


def draw_rhythm(path, start, end, metrics, movements, cuts):
    im = Image.new("RGB", (1290, 400), DARK)
    d = ImageDraw.Draw(im)
    def x(t):
        return 120 + round(1134 * (t-start)/(end-start))
    def label(px, py, s, color=WHITE, size=16):
        d.text((px, py), s, fill=color, font=font(size))
    label(20, 16, "CINECORE    /    RHYTHM X-RAY", TEAL, 21)
    label(824, 20, f"{stamp(start)}   -   {stamp(end)}    |    {metrics['step_ms']} ms", WHITE, 16)
    for i in range(6):
        t = round(start+(end-start)*i/5)
        d.line((x(t), 65, x(t), 338), fill="#2c3a4b")
        label(x(t)-37, 345, stamp(t), "#a6b7cc", 13)
    for y, text in [(103, "RMS"), (202, "BASS"), (288, "MOTION")]:
        label(17, y, text, TEAL)
    for a, b in metrics.get("silences_ms", [])[:100]:
        d.rectangle((x(a), 62, x(b), 256), fill="#263247")
        if x(b)-x(a)>55:
            label(x(a)+3, 63, "SILENCE", WHITE, 11)
    if not metrics["has_audio"]:
        label(135, 100, "No audio stream", GOLD)
    for i, (rms, bass) in enumerate(zip(metrics.get("rms_dbfs", []), metrics.get("bass", []))):
        a = start+i*metrics["step_ms"]
        x0, x1 = x(a), x(min(end, a+metrics["step_ms"]))
        h = int(np.clip((rms+58)/58, 0, 1)*45)
        d.rectangle((x0, 125-h, max(x0, x1-1), 125+h), fill=TEAL)
        d.rectangle((x0, 250-int(67*bass), max(x0, x1-1), 250), fill="#698ffc")
    if movements:
        mx = max(.1, max(v["flow"] for v in movements))
        points = [(x(v["ms"]), 328-int(v["flow"]/mx*54)) for v in movements]
        if len(points) > 1:
            d.line(points, fill=GOLD, width=2)
    else:
        label(135, 289, "Zoom for 30 Hz optical flow", "#9aafc6", 14)
    for t in metrics.get("bass_attacks_ms", []):
        d.line((x(t), 176, x(t), 251), fill=GOLD, width=2)
    for t in cuts:
        d.line((x(t), 61, x(t), 334), fill="#ff7187", width=2)
    label(120, 373, "RED   edit / scene change      ·      GOLD   bass attack      ·      SHADED   below -46 dBFS", WHITE, 13)
    im.save(path, optimize=True)


def read_video(video, out_dir, start_ms=0, end_ms=None, mode="overview", fps=10, srt=None, cuts=()):
    video = Path(video).resolve(strict=True)
    if video.suffix.casefold() not in MEDIA or not video.is_file():
        raise ValueError("Expected a local video file")
    duration, sound = probe(video)
    zoom = mode == "zoom"
    limit = 5000 if zoom else 420000
    if end_ms is None:
        end_ms = min(duration, start_ms+limit)
    if mode not in ("zoom", "overview") or not 0 <= start_ms < end_ms <= duration or end_ms-start_ms > limit:
        raise ValueError("Invalid window. Select up to 420 s in overview or 5 s in zoom")
    if zoom and not 8 <= fps <= 15:
        raise ValueError("Zoom fps must be 8–15")
    if not zoom:
        fps = 0
    stat = video.stat()
    identity = f"{video}:{stat.st_size}:{stat.st_mtime_ns}"
    root = Path(out_dir).resolve()/hashlib.sha256(identity.encode()).hexdigest()[:20]
    root.mkdir(exist_ok=True, parents=True)
    key = f"{mode}-{start_ms}-{end_ms}-{fps}"
    text = transcript(Path(srt) if srt else video.with_suffix(".srt"), start_ms, end_ms)
    markers = sorted({int(t) for t in cuts if start_ms <= t < end_ms})
    variant = hashlib.sha256(json.dumps([text, markers]).encode()).hexdigest()[:12]
    with FileLock(str(root / "read.lock"), timeout=150):
        folder = root / key / variant
        manifest = folder / "review.json"
        if manifest.is_file():
            report = json.loads(manifest.read_text(encoding="utf-8"))
            if report.get("schema") == REVIEW_FORMAT and all(
                re.fullmatch(r"(?:sheet_0[1-5]\.jpg|rhythm\.png)", name)
                and (folder/name).resolve().parent == folder.resolve()
                and (folder / name).is_file() for name in report["images"]
            ):
                return folder, report
        if zoom and not (root/key).exists() and len(list(root.glob("zoom-*"))) >= MAX_ZOOMS:
            raise ValueError("Four distinct zoom windows already used for this video. Reopen an existing window.")
        span = end_ms-start_ms
        count = math.ceil(span*fps/1000) if zoom else min(16, max(1, math.ceil(span/1000)))
        times = [start_ms + int(i*(1000/fps if zoom else span/count)) for i in range(count)]
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            temp = Path(tmp)
            pages, sampled = contact_sheets(temp, video, times)
            audio = audio_metrics(video, start_ms, end_ms, 50 if zoom else 100, sound)
            moves = motion(video, start_ms, end_ms) if zoom else []
            scene_cuts = [m["ms"] for m in moves if m["delta"] >= .24]
            draw_rhythm(temp / "rhythm.png", start_ms, end_ms, audio, moves, markers + scene_cuts)
            images = pages + ["rhythm.png"]
            report = dict(schema=REVIEW_FORMAT, mode=mode, start_ms=start_ms, end_ms=end_ms, duration_ms=duration,
                          frames_ms=sampled, transcript=text, audio=audio, motion=moves, cuts_ms=markers,
                          detected_changes_ms=scene_cuts, images=images,
                          image_bytes=sum((temp/name).stat().st_size for name in images))
            folder.mkdir(exist_ok=True, parents=True)
            for name in images:
                (temp/name).replace(folder/name)
            (temp/"review.json").write_text(json.dumps(report, ensure_ascii=False), encoding="utf-8")
            (temp/"review.json").replace(manifest)
    return folder, report


def summary(report):
    short = {k: report[k] for k in ("mode", "start_ms", "end_ms", "duration_ms", "transcript",
                                    "detected_changes_ms", "image_bytes")}
    short["frames"] = len(report["frames_ms"])
    short["audio"] = {k: v for k, v in report["audio"].items() if k not in ("rms_dbfs", "bass")}
    short["audio"]["silences_ms"] = short["audio"].get("silences_ms", [])[:16]
    return short


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--video", type=Path, required=True)
    ap.add_argument("--out-dir", type=Path, default=Path("review"))
    ap.add_argument("--mode", choices=["overview", "zoom"], default="overview")
    ap.add_argument("--start-ms", type=int, default=0)
    ap.add_argument("--end-ms", type=int)
    ap.add_argument("--fps", type=int, default=10)
    ap.add_argument("--srt", type=Path)
    ap.add_argument("--refine-ms", type=int)
    args = vars(ap.parse_args())
    refine = args.pop("refine_ms")
    if refine is not None:
        print(json.dumps(refine_cut(args["video"], refine)))
    else:
        folder, report = read_video(**args)
        print(json.dumps({"manifest": str(folder/"review.json"), **summary(report)}, ensure_ascii=False))


if __name__ == "__main__":
    main()

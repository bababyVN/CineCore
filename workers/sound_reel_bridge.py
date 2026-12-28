"""Spot local production sound before narration. Auditions are source excerpts, never a master."""
from __future__ import annotations
import argparse, bisect, hashlib, json, math, subprocess, tempfile, wave
from array import array
from pathlib import Path

LOCAL = ["-protocol_whitelist", "file", "-format_whitelist",
         "mov,matroska,webm,avi,mpeg,mpegts,flv,asf,wav,mp3,flac,ogg,aac,aiff"]


def read_word_clock(path):
    if not path:
        return None
    words = []
    with Path(path).open(encoding="utf-8-sig") as f:
        for line in f:
            if not line.strip():
                continue
            a, b, confidence, text = json.loads(line)
            if not (0 <= a <= b <= 86400 and 0 <= confidence <= 1 and isinstance(text, str)):
                raise ValueError("Invalid source words")
            if b > a:
                words.append((a, b, text.strip()))
    return sorted(words)


def speech_in(words, a, b):
    if words is None:
        return {"source_speech_ratio": None, "source_audio_recommendation": "listen_unknown_speech"}
    text, covered, last = [], 0., a
    i = bisect.bisect_left(words, (a,))
    while i > 0 and words[i-1][1] > a:
        i -= 1
    while i < len(words) and words[i][0] < b:
        u, v, t = words[i]
        if v > a:
            covered += max(0., min(v, b) - max(last, u))
            last = max(v, last)
            text.append(t)
        i += 1
    return {"source_speech_overlap_s": round(covered, 6), "source_speech_ratio": round(covered/(b-a), 4),
            "source_speech_words": text, "source_audio_recommendation":
                "audition_dialogue_or_isolate" if text else "audition_production_sound"}


def source_metrics(path, start, length):
    """Measure a short source excerpt so auto mode can prefer real production sound.

    This is intentionally a cheap proxy. It never claims that a premix was
    separated correctly. It only distinguishes an audible texture from an
    empty handle and records enough evidence for the next editorial pass.
    """
    length = min(max(float(length), 0.02), 8.0)
    raw = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-ss", f"{start:.6f}",
        *LOCAL, "-i", str(path), "-map", "0:a:0", "-t", f"{length:.6f}",
        "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"], timeout=90)
    samples = array("h")
    samples.frombytes(raw[:len(raw) - len(raw) % 2])
    if not samples:
        return {"source_rms_dbfs": -120.0, "source_peak_dbfs": -120.0,
                "source_transient_rate": 0.0, "source_texture_recommendation": "empty_handle"}
    scale = 1.0 / 32768.0
    values = [x * scale for x in samples]
    power = sum(x * x for x in values) / len(values)
    peak = max(abs(x) for x in values)
    crossings = sum((a < 0) != (b < 0) for a, b in zip(values, values[1:]))
    rms_db = 20 * math.log10(math.sqrt(power) + 1e-12)
    peak_db = 20 * math.log10(peak + 1e-12)
    transient = crossings / max(1, len(values))
    return {"source_rms_dbfs": round(rms_db, 2), "source_peak_dbfs": round(peak_db, 2),
            "source_transient_rate": round(transient, 5),
            "source_texture_recommendation": "audition_production_sound" if rms_db > -48 else "empty_or_room_tone"}


def auto_keep(cut, beat, policy):
    """Select source audio without silently treating an unknown premix as dialogue."""
    explicit = cut.get("source_audio_intent", "")
    if explicit in {"none", "replace"}:
        return False, "explicit_replacement"
    if cut.get("keep_source_audio") is True:
        return True, "explicit_keep"
    if explicit == "texture":
        return True, "approved_source_texture"
    if policy == "auto-source-control" or explicit in {"control", "production"}:
        return True, "approved_source_control"
    # Without a word clock a loud source may be narration, so auto-safe cannot
    # safely classify it as texture. Keep it pending until an audition or an
    # explicit source-control decision supplies that missing evidence.
    ratio = beat.get("source_speech_ratio")
    if ratio is None:
        return False, "unknown_speech_review"
    if ratio is not None and float(ratio) > 0.12:
        return bool(cut.get("diegetic_dialogue") or explicit == "dialogue"), "speech_overlap_review"
    return float(beat.get("source_rms_dbfs", -120)) > -48, "audible_source_texture"


def local(root, name):
    path = (root / name).resolve(strict=True)
    if not path.is_relative_to(root) or not path.is_file():
        raise ValueError(f"Asset outside reel: {name}")
    return path


def bridge(data, plan_path, word_clock=None, policy="review"):
    if policy not in {"review", "auto-safe", "auto-source-control"}:
        raise ValueError("policy must be review, auto-safe or auto-source-control")
    fps, frames, cuts = data["fps"], data["frames"], data["cuts"]
    if (data.get("schema") != 1 or type(fps) != int or not 12 <= fps <= 60 or
            type(frames) != int or not 0 < frames <= fps*14400 or not 0 < len(cuts) <= 10000 or cuts[0]["at"] != 0):
        raise ValueError("Invalid reel clock or cuts")
    root = plan_path.resolve().parent
    videos = {c["asset"] for c in cuts if Path(c["asset"]).suffix.lower() not in {".jpg",".jpeg",".png",".webp"}}
    if word_clock is not None and len(videos) != 1:
        raise ValueError("Use a word_clock on each video asset when cutting multiple sources")
    sounds = {}
    for name in {c["asset"] for c in cuts}:
        asset = data["assets"][name]
        path = local(root, name)
        if asset.get("review") is not True:
            raise ValueError(f"Unreviewed source: {name}")
        with path.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != asset["sha256"]:
                raise ValueError(f"Changed source: {name}")
        if name in videos:
            probe = json.loads(subprocess.check_output(["ffprobe", "-v", "error", *LOCAL,
                "-select_streams", "a:0", "-show_entries", "stream=codec_type,duration:format=duration",
                "-of", "json", str(path)], timeout=45))
            if probe["streams"]:
                source_duration = float(probe["streams"][0].get("duration") or probe["format"]["duration"])
                clock = read_word_clock(local(root, asset["word_clock"])) if asset.get("word_clock") else word_clock
                sounds[name] = path, clock, source_duration
    beats = []
    for cut, nxt in zip(cuts, cuts[1:]+[{"at": frames}]):
        at, stop = cut["at"], nxt["at"]
        if type(at) != int or type(stop) != int or not 0 <= at < stop <= frames:
            raise ValueError("Out-of-order cuts")
        start, end = at / fps, stop / fps
        name = cut["asset"]
        beat = {"at": at, "start_s": round(start, 6), "end_s": round(end, 6),
                "text": cut["why"], "tags": [], "event_s": round(start, 6)}
        if name in sounds:
            path, clock, duration = sounds[name]
            us = cut["in_us"]
            if type(us) != int or not data["assets"][name].get("picture_from_us", 0) <= us < duration*1e6:
                raise ValueError(f"Source trim outside asset at {at}")
            source = us/1e6
            end_us = us + math.ceil((stop-at)*1e6/fps)
            lower = cut.get("audio_from_us", us)
            upper = cut.get("audio_until_us", cut.get("until_us", end_us))
            if not 0 <= lower <= us < end_us <= upper <= (duration+.002)*1e6:
                raise ValueError(f"Invalid reviewed audio handles at {at}")
            keep = cut.get("keep_source_audio", False)
            if type(keep) != bool:
                raise ValueError("keep_source_audio must be boolean")
            speech = speech_in(clock, source, source+end-start)
            beat.update(source_audio_candidate=str(path), source_in_s=source, keep_source_audio=keep,
                        source_bounds_s=[lower/1e6, upper/1e6], **speech)
            if policy != "review":
                beat.update(source_metrics(str(path), source, end-start))
                keep, reason = auto_keep(cut, beat, policy)
                beat["keep_source_audio"] = keep
                beat["source_audio_selection"] = reason
                if keep:
                    beat["source_audio"] = str(path)
            for key in ("diegetic_dialogue", "dialogue_kind", "source_audio_gain_db", "sound_reason", "pre_lap_s", "tail_s", "source_audio_intent"):
                if key in cut:
                    beat[key] = cut[key]
            if beat.get("source_audio_selection") == "approved_source_texture":
                beat["keep_source_audio"] = False
                beat["source_texture"] = True
                beat["source_audio"] = str(path)
        else:
            beat["tags"].append("silent_picture")
        beats.append(beat)
    assets = data.get("sound_assets", {})
    for key in ("music", "ambience", "diegetic"):
        if key in assets:
            assets[key] = [str((root / p).resolve()) for p in assets[key]]
    if assets.get("voice"):
        assets["voice"] = str((root / assets["voice"]).resolve())
    assets["sfx"] = {k: str((root/p).resolve()) for k,p in assets.get("sfx", {}).items()}
    return {"schema": 1, "duration_s": round(frames/fps, 6), "beats": beats, "assets": assets,
            "audio_policy": "candidate_only_until_explicit_keep_source_audio" if policy == "review"
            else policy, "source_audio_policy": policy}


def audition(result, dest, mode):
    """One compact listening reel. Map audition time to picture and source clocks."""
    rate, channels, limit = {"low": (16000, 1, 2), "medium": (24000, 1, 6), "high": (48000, 2, 20)}[mode]
    if dest.suffix.lower() != ".wav" or dest.exists():
        raise ValueError("Choose a fresh audition WAV path")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        temp = Path(tmp)/"picks.wav"
        with wave.open(str(temp), "wb") as wav:
            wav.setparams((channels, 2, rate, 0, "NONE", "none"))
            for b in result["beats"]:
                if "source_audio_candidate" not in b:
                    continue
                length = min(limit, b["end_s"]-b["start_s"])
                pcm = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-ss", str(b["source_in_s"]),
                    *LOCAL, "-i", b["source_audio_candidate"], "-map", "0:a:0", "-t", str(length),
                    "-ac", str(channels), "-ar", str(rate), "-f", "s16le", "pipe:1"], timeout=90)
                if not pcm:
                    raise ValueError(f"Empty source at frame {b['at']}")
                b["audition_s"] = round(wav.tell()/rate, 6)
                b["audition_duration_s"] = round(len(pcm)/(2*channels*rate), 6)
                wav.writeframesraw(pcm)
                wav.writeframesraw(bytes(round(.18*rate)*channels*2))
        temp.rename(dest)
    result["audition"] = str(dest.resolve())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--plan", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--word-clock", type=Path)
    ap.add_argument("--policy", choices=("review", "auto-safe", "auto-source-control"), default="review")
    ap.add_argument("--audition", type=Path)
    ap.add_argument("--mode", choices=["low", "medium", "high"], default="medium")
    args = ap.parse_args()
    if args.out.suffix.lower() != ".json" or args.out.resolve() == args.plan.resolve():
        ap.error("Write a separate JSON beat map")
    result = bridge(json.loads(args.plan.read_text("utf-8-sig")), args.plan, read_word_clock(args.word_clock), args.policy)
    if args.audition:
        audition(result, args.audition, args.mode)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    clips = [b for b in result["beats"] if "source_audio_candidate" in b]
    print(json.dumps({"out": str(args.out.resolve()), "beats": len(result["beats"]), "candidates": len(clips),
                      "with_words": sum(bool(b.get("source_speech_words")) for b in clips),
                      "unknown": sum(b["source_speech_ratio"] is None for b in clips),
                      "kept": sum(b["keep_source_audio"] for b in clips), "audition": result.get("audition")}))


if __name__ == "__main__":
    main()

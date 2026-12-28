"""Spot a professional-style sound edit before rendering.

This is a deterministic first pass for an agent. It treats dialogue, music,
effects and ambience as separate stems, then places changes at story events
instead of applying one global ducking curve.
"""
from __future__ import annotations
import argparse, json, os
from pathlib import Path

MOODS = {"tense", "urgent", "sad", "reflective", "warm", "funny", "curious", "upbeat", "neutral"}
# Source score files are already mastered to a conservative peak. These are
# editorial starting points, leaving roughly 8–11 dB under narration after
# phrase ducking instead of burying the score 20+ dB below the voice.
MUSIC_GAIN = {"tense": -3, "urgent": -2, "sad": -6, "reflective": -7,
              "warm": -5, "funny": -5, "curious": -4, "upbeat": -2, "neutral": -6}

def _number(value, name, lo=0, hi=86400):
    if type(value) not in (int, float) or not lo <= float(value) <= hi:
        raise ValueError(f"{name} outside range")
    return float(value)

def _cue(path, role, start, end, gain, reason, **extra):
    value = {"path": str(Path(path)), "role": role, "start_s": round(start, 6),
             "end_s": round(end, 6), "gain_db": round(gain, 2), "reason": reason}
    value.update({k: round(v, 6) if isinstance(v, float) else v for k, v in extra.items()})
    return value

def _local(anchor, name):
    path = (anchor / name).resolve()
    root = os.getenv("CINECORE_PROJECT_ROOT")
    if root and not path.is_relative_to(Path(root).resolve()):
        raise ValueError("Asset outside project")
    return str(path) if path.is_file() else None


def _music(path, beats, duration, has_voice):
    """One playhead, smooth changes of level. The first beat can follow a cold open."""
    start = beats[0]["start_s"]
    points = []
    for beat in beats:
        t = beat["start_s"]
        if t >= duration:
            continue
        default = MUSIC_GAIN.get(beat.get("mood", "neutral"), -6) - 2*bool(beat.get("dialogue", has_voice))
        gain = _number(beat.get("music_gain_db", default), "music_gain_db", -96, 24)
        if points:
            if points[-1][1] == gain:
                continue
            if t == points[-1][0]:
                points.pop()
            elif t - points[-1][0] > .35:
                points.append([round(t-.35, 6), points[-1][1]])
        points.append([t, gain])
    return _cue(path, "music", start, duration, 0, "continuous score across picture cuts",
                pre_lap_s=0, gain_points=points, fade_out_s=.12, loop=True)


def _voice_lines(lines, duration, anchor):
    result = []
    for line in lines:
        start = _number(line["start_s"], "line start", 0, duration)
        end = _number(line["end_s"], "line end", start, duration)
        path = _local(anchor, line["path"])
        if not path or start == end or result and start < result[-1]["end_s"]:
            raise ValueError("Choose complete, non-overlapping local voice takes in picture order")
        result.append(_cue(path, "voice", start, end, _number(line.get("gain_db", 0), "line gain", -96, 24),
                           line.get("text", "narration"), source_in_s=_number(line.get("source_in_s", 0), "voice in"),
                           fade_in_s=.003, fade_out_s=.006))
    return result


def plan(data, anchor=Path.cwd()):
    if data.get("schema") != 1:
        raise ValueError("expected schema 1")
    duration = _number(data.get("duration_s"), "duration_s", 0.01)
    beats = data.get("beats")
    if not isinstance(beats, list) or not beats:
        raise ValueError("beats must be a non-empty list")
    assets = data.get("assets", {})
    voice = assets.get("voice")
    lines = _voice_lines(data.get("voice_lines", []), duration, anchor)
    if voice:
        voice = _local(anchor, voice)
        if not voice or lines:
            raise ValueError("Use one full local voice recording or separate voice_lines")
        lines = [_cue(voice, "voice", 0, duration, 0, "master dialogue")]
    music = [_local(anchor, p) for p in assets.get("music", [])]
    ambience = [_local(anchor, p) for p in assets.get("ambience", [])]
    sfx = {k: _local(anchor, p) for k, p in assets.get("sfx", {}).items()}
    beats = sorted(beats, key=lambda b: _number(b.get("start_s"), "beat.start_s"))
    music_cues, ambience_cues, diegetic_cues, scene_dialogue_cues, sfx_cues, silence = [], [], [], [], [], []
    required = list(data.get("required_assets", []))
    if "music_sections" in data:
        for section in data["music_sections"]:
            idx = section.get("track", 0)
            start, end = section["start_s"], section["end_s"]
            if type(idx) != int or not 0 <= idx < len(music) or not music[idx]:
                required.append({"role": "music", "reason": "missing track for authored section"})
                continue
            if not 0 <= _number(start, "music in") < _number(end, "music out") <= duration:
                raise ValueError("Invalid music section")
            music_cues.append(_cue(music[idx], "music", start, end, section.get("gain_db", 0), section["reason"],
                                   source_in_s=section.get("source_in_s", 0), gain_points=section.get("gain_points", []),
                                   pan_points=section.get("pan_points", []), fade_in_s=section.get("fade_in_s", .02),
                                   fade_out_s=section.get("fade_out_s", .15), loop=section.get("loop", False)))
    elif music and music[0]:
        music_cues.append(_music(music[0], beats, duration, bool(lines)))
    elif music:
        required.append({"role": "music", "reason": "missing selected music"})
    if ambience and ambience[0]:
        ambience_cues.append(_cue(ambience[0], "room_tone", 0, duration, data.get("room_gain_db", -31),
                                  "bridge room cuts", fade_in_s=.04, fade_out_s=.1))
    elif ambience:
        required.append({"role": "room_tone", "reason": "missing selected ambience"})
    for section in data.get("sound_sections", []):
        role = section.get("role")
        if role not in {"diegetic", "sfx", "scene_dialogue", "room_tone"}:
            raise ValueError("sound_sections role must be diegetic, sfx, scene_dialogue or room_tone")
        path = _local(anchor, section.get("path", ""))
        start, end = _number(section.get("start_s"), "sound start", 0, duration), _number(section.get("end_s"), "sound end", 0, duration)
        if not path or end <= start:
            required.append({"role": role, "reason": "missing authored sound section"})
            continue
        cue = _cue(path, role, start, end, section.get("gain_db", -10), section.get("reason", "authored production sound"),
                   source_in_s=section.get("source_in_s", 0), loop=section.get("loop", False),
                   gain_points=section.get("gain_points", []), pan_points=section.get("pan_points", []),
                   fade_in_s=section.get("fade_in_s", .02), fade_out_s=section.get("fade_out_s", .12))
        {"diegetic": diegetic_cues, "sfx": sfx_cues, "scene_dialogue": scene_dialogue_cues,
         "room_tone": ambience_cues}[role].append(cue)
    for i, raw in enumerate(beats):
        b = dict(raw)
        start = _number(b.get("start_s"), "beat.start_s")
        end = _number(b.get("end_s"), "beat.end_s")
        if end <= start or end > duration + 0.02:
            raise ValueError("beat end must be after start and inside duration")
        # A noun in narration is not an observed action. Use the director's spots.
        tags = set(b.get("tags", []))
        reveal = bool(tags & {"reveal", "twist", "punchline", "payoff"})
        breathe = bool(tags & {"breathe", "silence", "pause"})
        action = bool(b.get("sfx") or tags & {"action", "impact", "transition"})
        keep = b.get("keep_source_audio", False)
        if type(keep) is not bool:
            raise ValueError("keep_source_audio must be boolean")
        texture = b.get("source_texture", False)
        if type(texture) is not bool:
            raise ValueError("source_texture must be boolean")
        source = b.get("source_audio") or b.get("source_audio_candidate")
        source_audio = _local(anchor, source) if (keep or texture) and source else None
        role = "scene_dialogue" if (b.get("diegetic_dialogue") is True or b.get("source_audio_intent") == "dialogue"
                    or b.get("dialogue_kind") in {"scene", "diegetic", "character"}) else "diegetic"
        if source_audio:
            target = scene_dialogue_cues if role == "scene_dialogue" else diegetic_cues
            pre = _number(b.get("pre_lap_s", 0), "pre_lap_s", 0, 10)
            tail = _number(b.get("tail_s", 0), "tail_s", 0, 10)
            source_in = _number(b.get("source_in_s", 0), "source in")
            lower, upper = b.get("source_bounds_s", (0, 86400))
            if not 0 <= _number(lower, "lower") <= source_in or source_in+end-start > _number(upper, "upper")+.000002:
                raise ValueError("Source trim outside reviewed bounds")
            # Picture may begin at zero while the source handle starts earlier.
            # Keep that source clock for a real J-cut even when the picture cue
            # itself is clamped to frame zero.
            pre = min(pre, source_in-lower)
            tail = min(tail, max(0, duration-end), max(0, upper-(source_in+end-start)))
            target.append(_cue(source_audio, role, max(0, start-pre), end+tail,
                               _number(b.get("source_audio_gain_db", -3 if role == "scene_dialogue" else (-12 if texture else -10)), "source gain", -96, 24),
                               b.get("sound_reason") or b.get("text") or "production sound",
                               dialogue_kind=("scene" if role == "scene_dialogue" else "production"),
                               fade_in_s=b.get("fade_in_s", .012), fade_out_s=b.get("fade_out_s", .04),
                               gain_points=b.get("gain_points", []), pan_points=b.get("pan_points", []),
                               require_no_voice_overlap=b.get("require_no_voice_overlap", not voice),
                               source_in_s=source_in-pre, pre_lap_s=pre, tail_s=tail,
                               source_audio_selection=b.get("source_audio_selection", "explicit_texture" if texture else "explicit_keep")))
        elif keep or texture or b.get("source_required"):
            required.append({"role": role, "beat": i, "reason": "audition and bind selected source sound"})
        if (breathe or reveal) and music_cues:
            at = _number(b.get("event_s", end), "event", start, min(duration, end))
            lo = max(0, at-(.24 if reveal else .12))
            hi = min(duration, at if action else at+(.18 if reveal else .12))
            if hi > lo:
                silence.append({"start_s": round(lo, 6), "end_s": round(hi, 6), "scope": "music",
                                "reason": b.get("sound_reason", "protect the reveal or breath")})
        if action and (not source_audio or b.get("sfx")):
            kind = b.get("sfx") or ("transition" if "transition" in tags else "impact")
            path = sfx.get(kind)
            if not path:
                required.append({"role": "sfx", "beat": i, "reason": f"missing observed action {kind}"})
            else:
                at = _number(b.get("event_s", start), "event_s", start, end)
                onset = _number(b.get("sfx_onset_s", 0), "sfx onset", 0, 10)
                stop = min(duration, at+_number(b.get("sfx_tail_s", .8), "sfx tail", .001, 60))
                sfx_cues.append(_cue(path, "sfx", max(0, at-onset), stop,
                                     b.get("sfx_gain_db", -12), b.get("sound_reason") or f"picture action beat {i}",
                                     source_in_s=max(0, onset-at), fade_in_s=.001, fade_out_s=min(.055, (stop-at)/3),
                                     pan_points=b.get("sfx_pan_points", [])))
    if not any((lines, music_cues, ambience_cues, sfx_cues, diegetic_cues, scene_dialogue_cues)):
        raise ValueError("Provide at least one playable recording or reviewed source sound")
    silence.extend(data.get("silence_windows", []))
    for c in scene_dialogue_cues:
        if c.get("require_no_voice_overlap", not voice) and any(
                v["start_s"] < c["end_s"] and v["end_s"] > c["start_s"] for v in lines):
            required.append({"role": "scene_dialogue", "at_s": c["start_s"],
                             "reason": "move narration out of the character line and handles"})
    status = str(data.get("review", {}).get("status", "READY_FOR_RENDER")).upper()
    return {"schema": 1, "duration_s": duration, "stems": {"voice": lines,
            "music": music_cues, "sfx": sfx_cues, "room_tone": ambience_cues,
            "diegetic": diegetic_cues, "scene_dialogue": scene_dialogue_cues},
            "silence_windows": silence, "required_assets": required,
            "mix_policy": {"voice_priority": "highest", "scene_dialogue_priority": "foreground_with_voice_duck",
                           "scene_dialogue_gain_db": 3,
                           "scene_voice_duck_db": 14,
                           "music_duck_db": 4, **data.get("mix_policy", {})},
            "review": {"status": status if status == "BLOCK" or not required else "REVIEW",
                       "rule": "Every SFX cue must name a visible action. Every silence window must have an editorial reason."}}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    if args.out.suffix.lower() != ".json" or args.out.resolve() == args.input.resolve():
        ap.error("Use a separate JSON output")
    result = plan(json.loads(args.input.read_text("utf-8-sig")), args.input.resolve().parent)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False))

if __name__ == "__main__":
    main()

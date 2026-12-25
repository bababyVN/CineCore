"""Spot a professional-style sound edit before rendering.

This is a deterministic first pass for an agent. It treats dialogue, music,
effects and ambience as separate stems, then places changes at story events
instead of applying one global ducking curve.
"""
from __future__ import annotations
import argparse, json, re
from pathlib import Path

MOODS = {"tense", "urgent", "sad", "reflective", "warm", "funny", "curious", "upbeat", "neutral"}
MUSIC_GAIN = {"tense": -15, "urgent": -14, "sad": -18, "reflective": -19,
              "warm": -17, "funny": -16, "curious": -16, "upbeat": -14, "neutral": -18}

def _number(value, name, lo=0, hi=86400):
    if not isinstance(value, (int, float)) or not lo <= float(value) <= hi:
        raise ValueError(f"{name} outside range")
    return float(value)

def _cue(path, role, start, end, gain, reason, **extra):
    value = {"path": str(Path(path)), "role": role, "start_s": round(start, 3),
             "end_s": round(end, 3), "gain_db": round(gain, 2), "reason": reason}
    value.update({k: round(v, 3) if isinstance(v, float) else v for k, v in extra.items()})
    return value

def _deoverlap(cues):
    """Prevent duplicate playback when one bed is reused across adjacent beats."""
    ordered = sorted(cues, key=lambda c: (c["start_s"], c["end_s"]))
    for prev, cur in zip(ordered, ordered[1:]):
        if prev["path"] == cur["path"] and prev["role"] == cur["role"] and prev["end_s"] > cur["start_s"]:
            prev["end_s"] = cur["start_s"]
    return [c for c in ordered if c["end_s"] - c["start_s"] > 0.01]

def _event_flags(beat):
    text = str(beat.get("text", "")).lower()
    tags = {str(t).lower() for t in beat.get("tags", [])}
    words = set(re.findall(r"[a-zà-ỹ0-9]+", text))
    reveal = bool(tags & {"reveal", "twist", "punchline", "payoff"}) or bool(words & {
        "but", "however", "until", "actually", "truth", "secret", "suddenly", "finally",
        "nhưng", "bất", "sự", "thật", "cuối"})
    action = bool(tags & {"action", "impact", "transition", "cut", "object"})
    breathe = bool(tags & {"breathe", "silence", "pause"})
    if str(beat.get("mood", "neutral")).lower() not in MOODS:
        beat["mood"] = "neutral"
    return reveal, action, breathe

def plan(data):
    if data.get("schema") != 1:
        raise ValueError("expected schema 1")
    duration = _number(data.get("duration_s"), "duration_s", 0.01)
    beats = data.get("beats")
    if not isinstance(beats, list) or not beats:
        raise ValueError("beats must be a non-empty list")
    assets = data.get("assets", {})
    voice = assets.get("voice")
    if not voice or not Path(voice).is_file():
        raise ValueError("assets.voice must point to a local recording")
    music = [p for p in assets.get("music", []) if Path(p).is_file()]
    ambience = [p for p in assets.get("ambience", []) if Path(p).is_file()]
    diegetic = [p for p in assets.get("diegetic", []) if Path(p).is_file()]
    sfx = {k: p for k, p in assets.get("sfx", {}).items() if Path(p).is_file()}
    beats = sorted(beats, key=lambda b: _number(b.get("start_s"), "beat.start_s"))
    music_cues, ambience_cues, diegetic_cues, sfx_cues, silence = [], [], [], [], []
    required = []
    chosen_music = music[0] if music else None
    chosen_amb = ambience[0] if ambience else None
    chosen_diegetic = diegetic[0] if diegetic else None
    for i, raw in enumerate(beats):
        b = dict(raw)
        start = _number(b.get("start_s"), "beat.start_s")
        end = _number(b.get("end_s"), "beat.end_s")
        if end <= start or end > duration + 0.02:
            raise ValueError("beat end must be after start and inside duration")
        reveal, action, breathe = _event_flags(b)
        mood = str(b.get("mood", "neutral")).lower()
        next_start = _number(beats[i + 1].get("start_s"), "next beat.start_s") if i + 1 < len(beats) else duration
        if chosen_music:
            pre = 0.35 if i else 0.0
            music_start = max(0, start - pre)
            music_end = min(duration, max(end, next_start))
            gain = MUSIC_GAIN[mood]
            if b.get("dialogue", True):
                gain -= 2
            music_cues.append(_cue(chosen_music, "music", music_start, music_end, gain,
                                   f"mood:{mood}", pre_lap_s=pre, tail_s=0.25,
                                   fade_in_s=min(pre, 0.35), fade_out_s=0.25))
        elif i == 0:
            required.append({"role": "music", "reason": "select a score with the project's mood and arc"})
        if chosen_amb:
            ambience_cues.append(_cue(chosen_amb, "room_tone", max(0, start - 0.08),
                                      min(duration, max(end, next_start)), -31,
                                      "fill continuity under edit", pre_lap_s=0.08, tail_s=0.12,
                                      fade_in_s=0.08, fade_out_s=0.12))
        elif i == 0:
            required.append({"role": "room_tone", "reason": "record or synthesize a location-matched bed"})
        if chosen_diegetic and b.get("keep_source_audio", False):
            diegetic_cues.append(_cue(chosen_diegetic, "diegetic", start, min(duration, end), -10,
                                      "retain observed production sound under picture", fade_in_s=0.05,
                                      fade_out_s=0.18))
        if breathe or reveal:
            pause_start = max(start, float(b.get("event_s", end)) - (0.24 if reveal else 0.12))
            pause_end = min(duration, pause_start + (0.42 if reveal else 0.24))
            silence.append({"start_s": round(pause_start, 3), "end_s": round(pause_end, 3),
                            "scope": "music_and_sfx", "reason": "protect the reveal or breath"})
        if action:
            kind = str(b.get("sfx", "")).lower()
            path = sfx.get(kind) if kind else None
            if not path:
                required.append({"role": "sfx", "beat": i, "reason": "spot an observed action instead of adding decorative noise"})
            else:
                at = _number(b.get("event_s", start), "event_s")
                sfx_cues.append(_cue(path, "sfx", max(0, at - 0.04), min(duration, at + 0.8),
                                     float(b.get("sfx_gain_db", -12)), f"picture action beat {i}",
                                     pre_lap_s=0.04, tail_s=0.25, fade_in_s=0.02, fade_out_s=0.25))
    music_cues = _deoverlap(music_cues)
    ambience_cues = _deoverlap(ambience_cues)
    return {"schema": 1, "duration_s": duration, "stems": {"voice": [_cue(voice, "voice", 0, duration, 0, "master dialogue")],
            "music": music_cues, "sfx": sfx_cues, "room_tone": ambience_cues,
            "diegetic": diegetic_cues},
            "silence_windows": silence, "required_assets": required,
            "mix_policy": {"voice_priority": "highest", "music_duck_db": 4,
                           "music_drop_before_reveal_ms": 240, "room_tone_floor_db": -31,
                           "sfx_cooldown_ms": 350, "hard_stop_on_punchline": True},
            "review": {"status": "REVIEW" if required else "READY_FOR_RENDER",
                       "rule": "Every SFX cue must name a visible action. Every silence window must have an editorial reason."}}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    result = plan(json.loads(args.input.read_text("utf-8-sig")))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf8")
    print(json.dumps(result, ensure_ascii=False))

if __name__ == "__main__":
    main()

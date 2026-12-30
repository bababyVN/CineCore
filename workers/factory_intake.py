"""Create a compact, portable route manifest for the CineCore video factory.

This is an intake contract, not a renderer. It keeps the agent's context small
by recording facts and next stages once, while preserving the important audio
distinction between a supplied premix candidate and a newly produced mix.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
from hashlib import sha256
from pathlib import Path


VIDEO = {".mp4", ".mov", ".m4v", ".mkv", ".webm", ".avi", ".mpeg", ".mpg"}
AUDIO = {".wav", ".mp3", ".flac", ".m4a", ".aac", ".ogg", ".opus", ".aiff"}
TEXT = {".txt", ".md", ".srt", ".vtt", ".json", ".yaml", ".yml"}
IMAGE = {".jpg", ".jpeg", ".png", ".webp", ".bmp", ".tiff"}


def _hash(path: Path) -> str:
    h = sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def _probe(path: Path) -> dict:
    try:
        return json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-protocol_whitelist", "file", "-format_whitelist",
            "mov,matroska,webm,avi,mpeg,mpegts,flv,asf,wav,mp3,flac,ogg,aac,aiff", "-show_entries",
            "format=duration:stream=codec_type,channels,sample_rate,width,height",
            "-of", "json", str(path)], text=True, timeout=45))
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError):
        return {}


def _kind(path: Path) -> str:
    suffix = path.suffix.lower()
    if suffix in VIDEO:
        return "footage"
    if suffix in AUDIO:
        return "song_or_audio"
    if suffix in TEXT:
        return "script_or_text"
    if suffix in IMAGE:
        return "image"
    raise ValueError(f"Unsupported input type {suffix}")


def _facts(path: Path) -> dict:
    probe = _probe(path) if path.suffix.lower() in VIDEO | AUDIO else {}
    streams = probe.get("streams", [])
    video = [s for s in streams if s.get("codec_type") == "video"]
    audio = [s for s in streams if s.get("codec_type") == "audio"]
    duration = float((probe.get("format") or {}).get("duration") or 0)
    return {
        "path": str(path), "name": path.name, "kind": _kind(path),
        "bytes": path.stat().st_size, "sha256": _hash(path),
        "duration_s": round(duration, 3) if duration else None,
        "video": {k: video[0].get(k) for k in ("width", "height")} if video else None,
        "audio": {k: audio[0].get(k) for k in ("channels", "sample_rate")} if audio else None,
        "probe_ok": bool(video) if _kind(path) == "footage" else bool(audio) if _kind(path) == "song_or_audio" else None,
    }


def _mode(mode: str) -> dict:
    mode = mode.strip().lower().replace("-", "")
    if mode not in {"low", "medium", "high"}:
        raise ValueError("mode must be low, medium or high")
    return {"name": mode, "quality_loop_passes": {"low": 1, "medium": 3, "high": 6}[mode],
            "visual_review": {"low": "proxy", "medium": "workprint", "high": "1080p"}[mode],
            "agent_review": True}


def _stages(source_candidate: bool) -> list[dict]:
    stages = [
        {"id": "brief", "worker": "studio-start", "gate": "intent and rights recorded"},
        {"id": "research", "worker": "studio-discover → studio-acquire",
         "gate": "Preserve beat and timing. With permission, sweep approved public terms across all minutes. Read video.retry. Repair weak beats with new terms, a new source or a deeper page. Bind every acquired public file to its timed discovery receipt."},
        {"id": "inspect", "worker": "studio-find → inspect-clip",
         "gate": "Describe the visible change with before, after and avoid. Compare 3 witnessed sources, 5 for High hooks and heroes. Resolve missing_beats and retry before selecting. Check exact motion and sound."},
        {"id": "picture", "worker": "studio-plan", "gate": "observe each action, carry its scene_key across chapters and reuploads, find a fresh action or reaction for every gap"},
        {"id": "voice", "worker": "align-voice → audio-review-packet", "gate": "word clock, identity, intelligibility and authored pauses"},
        {"id": "text_gfx", "worker": "creative-layers → gfx", "gate": "text optional; if present, editorial reason, overlay-first voice clock, word events, safe area, contrast and intentional motion"},
    ]
    if source_candidate:
        stages.append({"id": "source_audio", "worker": "sound-reel-bridge", "gate": "audition before keep_source_audio=true"})
    stages += [
        {"id": "sound", "worker": "sound-editorial", "route": "production_mix",
         "gate": "choose layers for the story, reserve character lines and intentional rests"},
        {"id": "repair", "worker": "quality-loop", "gate": "one render, bounded repair for measured faults only"},
        {"id": "listen", "worker": "studio-reel → audio-review-packet", "gate": "watch and listen to every minute and join of the encoded cut. Record minute_reviews against the current cut before artistic scoring"},
        {"id": "final", "worker": "studio-check → studio-export", "gate": "no REVIEW/BLOCK, rights and clock pass"},
    ]
    return stages


def _creative_seed(text: str | None, kind: str) -> dict:
    """Give the director an editorial spine before any asset search."""
    subject = (text or "the subject").strip().rstrip(".!?")
    return {
        "status": "DIRECTOR_FILL_REQUIRED", "source": "idea_or_input_label",
        "subject": subject[:240],
        "one_line_promise": f"Make the viewer feel why {subject} matters now.",
        "central_question": f"What changes when we look at {subject} more closely?",
        "first_specific_image": "DIRECTOR_FILL_REQUIRED: name one observable action, object or face for the opening frame",
        "expectation_turn": "DIRECTOR_FILL_REQUIRED: state where the viewer's first assumption changes",
        "emotional_payoff": "DIRECTOR_FILL_REQUIRED: state what the viewer should feel at the reveal",
        "final_button": "DIRECTOR_FILL_REQUIRED: choose the last image, line or silence that echoes",
        "hook_rule": "Open on a specific image, action or line within 3 seconds, then create an unanswered question.",
        "arc": [
            {"beat": "hook", "job": "interrupt attention with a concrete contradiction"},
            {"beat": "orientation", "job": "give only the context needed to understand the question"},
            {"beat": "escalation", "job": "raise the cost, surprise or emotional pressure"},
            {"beat": "counterpoint", "job": "show the strongest alternative or uncomfortable evidence"},
            {"beat": "reveal", "job": "pay off the opening question with a specific consequence"},
            {"beat": "button", "job": "leave one image, line or silence that echoes after the cut"},
        ],
        "visual_grammar": ["specific action before abstract explanation", "reaction after cause", "one purposeful hold before the reveal"],
        "sound_grammar": ["voice is a character", "diegetic sound can answer or contradict narration", "music changes at thought turns", "silence is authored"],
        "director_questions": [
            "What is the first image only this video could open with?",
            "Where does the viewer's expectation turn?",
            "Which line or sound deserves the room to land?",
            "What should remain unresolved for one beat?",
        ],
    }


def intake(*, input_path: Path | None = None, idea: str | None = None,
           mode: str = "high", title: str | None = None) -> dict:
    if (input_path is None) == (idea is None) or idea is not None and not idea.strip():
        raise ValueError("supply exactly one of input_path or idea")
    resources = _mode(mode)
    facts: list[dict] = []
    if input_path is not None:
        input_path = input_path.resolve(strict=True)
        root = os.getenv("CINECORE_PROJECT_ROOT")
        if root and not input_path.is_relative_to(Path(root).resolve()):
            raise ValueError("Input outside project")
        if input_path.is_dir():
            candidates = []
            for folder, dirs, files in os.walk(input_path):
                base = Path(folder)
                dirs[:] = sorted(d for d in dirs if not d.startswith(".") and (base/d).resolve() == base/d)
                for name in sorted(files):
                    p = base / name
                    if p.suffix.lower() in VIDEO | AUDIO | TEXT | IMAGE and p.is_file() and not p.is_symlink():
                        candidates.append(p)
            if not candidates:
                raise ValueError("input folder has no supported media or text")
            facts = [_facts(p) for p in candidates[:200]]
            kind = "project_folder"
        elif input_path.is_file():
            facts = [_facts(input_path)]
            kind = facts[0]["kind"]
        else:
            raise ValueError("input must be a file or folder")
    else:
        kind = "idea"

    videos = [f for f in facts if f["kind"] == "footage"]
    has_source_audio = any(f["video"] and f["audio"] for f in videos)
    pending = [f["name"] for f in facts if f["probe_ok"] is False]
    truncated = max(0, len(candidates) - len(facts)) if input_path is not None and input_path.is_dir() else 0
    if kind == "song_or_audio":
        route = "production_mix"
        sound_note = "Identify song, location sound or voice. Use its own clock. A music-led edit can omit narration."
    elif has_source_audio:
        route = "source_control_candidate"
        sound_note = "Keep the premix as a candidate. Run sound-reel-bridge and audition exact source clocks before retaining any beat."
    else:
        route = "production_mix"
        sound_note = "Build new sound from an approved voice or local permitted voice, room tone, observed texture and licensed event-locked samples. Music is optional."
    if kind in {"idea", "script_or_text"}:
        sound_note = "No source premix exists. Build production_mix from an approved recording or permitted local voice model, room tone and licensed event-locked samples. Music is optional."
    return {
        "schema": 1, "kind": kind, "title": title or (input_path.stem if input_path else "untitled"),
        "mode": resources, "input": {"idea": idea.strip() if idea else None, "assets": facts},
        "creative": _creative_seed(idea or (input_path.stem if input_path else None), kind),
        "audio": {"recommended_path": route, "source_audio_candidate": has_source_audio,
                  "approval_required": bool(has_source_audio), "note": sound_note},
        "stages": _stages(has_source_audio),
        "gates": ["provenance and rights", "picture evidence", "no repeated scene across the full cut", "voice performance", "text safe area and contrast", "audio audition", "speech headroom", "final human/agent review"],
        "status": "REVIEW" if pending or truncated else "READY_FOR_BRIEF" if kind == "idea" else "READY_FOR_PLAN",
        "unreadable_media": pending,
        "truncated_media": truncated,
        "analysis": "local intake only; no model call and no media decode beyond ffprobe",
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    group = ap.add_mutually_exclusive_group(required=True)
    group.add_argument("--input", type=Path)
    group.add_argument("--idea")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--mode", choices=("low", "medium", "high"), default="high")
    ap.add_argument("--title")
    args = ap.parse_args()
    if args.out.suffix.lower() != ".json":
        ap.error("out must be JSON")
    result = intake(input_path=args.input, idea=args.idea, mode=args.mode, title=args.title)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x", encoding="utf-8") as f:
        f.write(json.dumps(result, indent=2, ensure_ascii=False, allow_nan=False))
    print(json.dumps({"out": str(args.out.resolve()), "kind": result["kind"],
                      "route": result["audio"]["recommended_path"], "mode": result["mode"]["name"],
                      "status": result["status"], "assets": len(result["input"]["assets"]),
                      "next": "repair unreadable media" if result["unreadable_media"] else result["audio"]["note"]}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

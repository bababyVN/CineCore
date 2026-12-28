"""Offline end-to-end audio matrix for the production sound contract."""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "workers"))
from quality_loop import run as run_quality_loop
from sound_editorial import plan as make_editorial_plan
from sound_reel_bridge import bridge


def _ffmpeg(*args):
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", *map(str, args)], check=True)


def _tone(path: Path, frequency: int, duration: float = 4.0, volume: float = 0.08):
    _ffmpeg("-f", "lavfi", "-i", f"sine=frequency={frequency}:sample_rate=48000:duration={duration}",
            "-af", f"volume={volume}", path)


def _video_with_audio(path: Path, duration: float = 4.0):
    _ffmpeg("-f", "lavfi", "-i", f"color=c=0x172b3a:s=320x180:r=24:duration={duration}",
            "-f", "lavfi", "-i", f"sine=frequency=330:sample_rate=48000:duration={duration}",
            "-t", duration, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", path)


def _render_case(name: str, source: dict, root: Path, mode: str = "low") -> dict:
    input_path = root / f"{name}.input.json"
    plan_path = root / f"{name}.editorial.json"
    output_path = root / f"{name}.master.wav"
    input_path.write_text(json.dumps(source, indent=2), encoding="utf-8")
    plan = make_editorial_plan(source) if source.get("beats") else source
    plan_path.write_text(json.dumps(plan, indent=2), encoding="utf-8")
    result = run_quality_loop(plan_path, output_path, mode=mode, min_score=90)
    assert result["status"] == "PASS", (name, result)
    assert result["final_critic"]["checks"]["speech_headroom"]
    assert output_path.is_file()
    return {"name": name, "mode": mode, "status": result["status"],
            "score": result["final_critic"]["score"],
            "iterations": result["iterations"],
            "min_speech_headroom_db": result["final_critic"]["min_speech_headroom_db"],
            "scene_windows_foreground": result["final_critic"]["scene_windows_foreground"]}


def run_matrix(root: Path, mode: str = "low") -> list[dict]:
    voice, music, room, scene = (root / f"{x}.wav" for x in ("voice", "music", "room", "scene"))
    _tone(voice, 220, volume=0.2)
    _tone(music, 440, volume=0.1)
    _tone(room, 90, volume=0.01)
    _tone(scene, 660, duration=2.4, volume=0.2)
    results = []

    # Idea input after the agent has created a narration clock.
    results.append(_render_case("idea_narration", {
        "schema": 1, "duration_s": 4.0,
        "assets": {"voice": str(voice), "music": [str(music)], "ambience": [str(room)]},
        "beats": [{"start_s": 0, "end_s": 2, "text": "A question begins", "mood": "curious"},
                  {"start_s": 2, "end_s": 4, "text": "But the answer changes", "mood": "tense", "tags": ["reveal"]}],
    }, root, mode))

    # Script with an observed line in the scene. The scene bus must foreground it.
    results.append(_render_case("script_scene_dialogue", {
        "schema": 1, "duration_s": 4.0,
        "assets": {"voice": str(voice), "music": [str(music)], "ambience": [str(room)]},
        "beats": [{"start_s": 0, "end_s": 2, "text": "Narration sets the question", "mood": "curious"},
                  {"start_s": 2, "end_s": 4, "text": "The character answers", "mood": "reflective",
                   "source_audio": str(scene), "keep_source_audio": True, "diegetic_dialogue": True,
                   "source_audio_gain_db": -2}],
    }, root, mode))
    dialogue = results[-1]
    assert dialogue["scene_windows_foreground"] == 1

    # A footage source is auditioned first, then explicitly approved for the mix.
    video = root / "footage.mp4"
    _video_with_audio(video)
    digest = hashlib.sha256(video.read_bytes()).hexdigest()
    bridge_input = {"schema": 1, "fps": 24, "frames": 96,
                    "assets": {"footage.mp4": {"review": True, "sha256": digest,
                                                  "source": "offline fixture"}},
                    "sound_assets": {"voice": str(voice), "music": [str(music)],
                                     "ambience": [str(room)],
                                     "sfx": {}},
                    "cuts": [{"at": 0, "asset": "footage.mp4", "in_us": 0,
                              "why": "The observed room answers", "diegetic_dialogue": True,
                              "keep_source_audio": True}]}
    bridged = bridge(bridge_input, root / "bridge.input.json")
    assert bridged["beats"][0]["source_audio_candidate"]
    assert bridged["beats"][0]["keep_source_audio"] is True
    results.append(_render_case("footage_source_audio", bridged, root, mode))

    # Song-only input goes through the same planner, without inventing voice.
    results.append(_render_case("song_only", {
        "schema": 1, "duration_s": 4.0,
        "assets": {"music": [str(music)], "ambience": [str(room)]},
        "beats": [{"start_s": 0, "end_s": 2, "text": "Opening phrase", "mood": "warm", "dialogue": False},
                  {"start_s": 2, "end_s": 4, "text": "Final phrase", "mood": "reflective", "dialogue": False}],
    }, root, mode))

    # Direct music-led plan remains supported for callers that already authored stems.
    results.append(_render_case("music_led", {
        "schema": 1, "duration_s": 4.0,
        "stems": {"voice": [], "scene_dialogue": [], "music": [{"path": str(music), "role": "music",
                 "start_s": 0, "end_s": 4, "gain_db": -3}], "sfx": [], "diegetic": [],
                 "room_tone": [{"path": str(room), "role": "room_tone", "start_s": 0, "end_s": 4, "gain_db": -31}]},
        "silence_windows": [], "required_assets": [], "mix_policy": {"music_duck_db": 4},
    }, root, mode))
    return results


def test_audio_matrix_e2e(tmp_path):
    assert len(run_matrix(tmp_path)) == 5


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--mode", choices=("low", "medium", "high"), default="low")
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report = {"schema": 1, "mode": args.mode, "cases": run_matrix(args.out, args.mode)}
    args.out.joinpath("audio-matrix-report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, ensure_ascii=False))

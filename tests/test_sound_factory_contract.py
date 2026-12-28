import json
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def tone(path: Path, frequency: int):
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                    f"sine=frequency={frequency}:sample_rate=48000", "-t", "2", str(path)], check=True)


def test_factory_supports_voice_take_clock_music_sections_and_automation(tmp_path):
    voice_a, voice_b, music, room = [tmp_path / x for x in ("a.wav", "b.wav", "music.wav", "room.wav")]
    tone(voice_a, 220); tone(voice_b, 330); tone(music, 440); tone(room, 90)
    source = tmp_path / "input.json"
    source.write_text(json.dumps({"schema": 1, "duration_s": 4, "assets": {
        "music": [str(music)], "ambience": [str(room)]},
        "voice_lines": [{"start_s": 0, "end_s": 1.2, "path": str(voice_a), "text": "question"},
                        {"start_s": 2, "end_s": 3.2, "path": str(voice_b), "text": "answer"}],
        "music_sections": [{"start_s": 0, "end_s": 4, "track": 0, "loop": True, "reason": "repeat a two-second phrase",
                            "gain_points": [[0, -8], [2, -16], [3.5, -4]],
                            "pan_points": [[0, -0.2], [4, 0.2]]}],
        "beats": [{"start_s": 0, "end_s": 2, "text": "question", "mood": "curious"},
                  {"start_s": 2, "end_s": 4, "text": "answer", "mood": "reflective", "tags": ["reveal"]}]}),
                       encoding="utf-8")
    editorial = tmp_path / "editorial.json"
    subprocess.run(["python", str(ROOT / "workers/sound_editorial.py"), "--input", str(source),
                    "--out", str(editorial)], check=True)
    plan = json.loads(editorial.read_text())
    assert len(plan["stems"]["voice"]) == 2
    assert plan["stems"]["music"][0]["gain_points"][-1] == [3.5, -4]
    assert plan["stems"]["music"][0]["pan_points"][-1] == [4, .2]
    assert plan["silence_windows"]
    master = tmp_path / "master.wav"
    subprocess.run(["python", str(ROOT / "workers/production_mix.py"), "--plan", str(editorial),
                    "--out", str(master)], check=True)
    report = json.loads(master.with_suffix(".json").read_text())
    assert report["pass"] and report["roles"] == ["music", "room_tone", "voice"]


def test_factory_blocks_scene_line_over_voice_line(tmp_path):
    voice, scene, music = tmp_path / "voice.wav", tmp_path / "scene.wav", tmp_path / "music.wav"
    tone(voice, 220); tone(scene, 660); tone(music, 440)
    source = tmp_path / "input.json"
    source.write_text(json.dumps({"schema": 1, "duration_s": 2,
        "assets": {"voice": str(voice), "music": [str(music)]},
        "beats": [{"start_s": 0, "end_s": 2, "text": "character answer",
                   "source_audio": str(scene), "keep_source_audio": True,
                   "diegetic_dialogue": True, "require_no_voice_overlap": True}]}), encoding="utf-8")
    out = tmp_path / "editorial.json"
    subprocess.run(["python", str(ROOT / "workers/sound_editorial.py"), "--input", str(source),
                    "--out", str(out)], check=True)
    plan = json.loads(out.read_text())
    assert plan["review"]["status"] == "REVIEW"
    assert any(x["role"] == "scene_dialogue" for x in plan["required_assets"])

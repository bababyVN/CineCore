import json
import subprocess
import sys
from pathlib import Path

from workers.factory_intake import intake

ROOT = Path(__file__).resolve().parents[1]


def test_idea_routes_to_production_mix_without_source_audio():
    report = intake(idea="Một bài luận về vì sao phim ảnh lại có cảm giác điện ảnh", mode="high")
    assert report["kind"] == "idea"
    assert report["audio"]["recommended_path"] == "production_mix"
    assert not report["audio"]["source_audio_candidate"]
    assert report["creative"]["first_specific_image"].startswith("DIRECTOR_FILL_REQUIRED")
    assert report["creative"]["expectation_turn"].startswith("DIRECTOR_FILL_REQUIRED")
    assert report["creative"]["emotional_payoff"].startswith("DIRECTOR_FILL_REQUIRED")
    assert report["creative"]["final_button"].startswith("DIRECTOR_FILL_REQUIRED")
    assert report["mode"]["quality_loop_passes"] == 6
    assert any(s["id"] == "repair" for s in report["stages"])
    assert any(s["id"] == "voice" for s in report["stages"])
    assert any(s["id"] == "text_gfx" for s in report["stages"])
    assert next(s for s in report["stages"] if s["id"] == "text_gfx")["worker"] == "creative-layers → gfx"
    assert "Music is optional" in report["audio"]["note"]
    assert "text safe area and contrast" in report["gates"]
    assert "no repeated scene across the full cut" in report["gates"]
    assert "scene_key" in next(s["gate"] for s in report["stages"] if s["id"] == "picture")
    assert report["creative"]["status"] == "DIRECTOR_FILL_REQUIRED"
    assert [b["beat"] for b in report["creative"]["arc"]][:2] == ["hook", "orientation"]


def test_new_video_with_audio_stays_candidate_until_audition(tmp_path):
    video = tmp_path / "source.mp4"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi",
                    "-i", "color=c=black:s=320x180:r=24", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=48000", "-t", "1", "-c:v", "libx264",
                    "-pix_fmt", "yuv420p", "-c:a", "aac", str(video)], check=True)
    report = intake(input_path=video)
    assert report["kind"] == "footage"
    assert report["audio"]["recommended_path"] == "source_control_candidate"
    assert report["audio"]["approval_required"]
    assert any(s["id"] == "source_audio" for s in report["stages"])


def test_song_input_is_a_music_candidate_inside_production_mix(tmp_path):
    song = tmp_path / "song.wav"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi",
                    "-i", "sine=frequency=330:sample_rate=48000", "-t", "1", str(song)], check=True)
    report = intake(input_path=song, mode="low")
    assert report["kind"] == "song_or_audio"
    assert report["audio"]["recommended_path"] == "production_mix"
    assert report["mode"]["quality_loop_passes"] == 1


def test_cli_writes_compact_json_manifest(tmp_path):
    out = tmp_path / "factory.json"
    subprocess.run([sys.executable, str(ROOT / "workers/factory_intake.py"), "--idea", "hook",
                    "--out", str(out), "--title", "Hook"], check=True)
    data = json.loads(out.read_text())
    assert data["title"] == "Hook" and data["schema"] == 1
    assert len(out.read_text()) < 12000

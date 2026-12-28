from pathlib import Path
import json, subprocess, sys, tempfile

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "workers" / "sound_reel_bridge.py"

def test_sound_reel_bridge():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d); video = p / "clip.mp4"; voice = p / "voice.wav"
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        "color=c=black:s=320x180:r=24", "-f", "lavfi", "-i",
                        "sine=frequency=440:sample_rate=48000", "-t", "3", "-c:v", "libx264",
                        "-pix_fmt", "yuv420p", "-c:a", "aac", str(video)], check=True)
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        "sine=frequency=220:sample_rate=48000", "-t", "2", str(voice)], check=True)
        plan = p / "reel.json"
        clock = p / "words.jsonl"
        clock.write_text('[0.5, 1.1, 1.0, "source speech"]\n')
        import hashlib
        digest = hashlib.sha256(video.read_bytes()).hexdigest()
        plan.write_text(json.dumps({"schema": 1, "fps": 24, "frames": 48,
            "assets": {"clip.mp4": {"review": True, "sha256": digest, "source": "fixture"}}, "sound_assets": {"voice": str(voice)},
            "cuts": [{"at": 0, "asset": "clip.mp4", "in_us": 500000,
                      "why": "character answers narrator", "diegetic_dialogue": True}]}))
        out = p / "beats.json"
        subprocess.run([sys.executable, str(WORKER), "--plan", str(plan), "--word-clock", str(clock), "--out", str(out)], check=True)
        x = json.loads(out.read_text())
        assert not x["beats"][0]["keep_source_audio"]
        assert x["beats"][0]["source_audio_candidate"] and x["beats"][0]["source_in_s"] == 0.5
        assert x["beats"][0]["source_speech_ratio"] == 0.3
        assert x["beats"][0]["source_audio_recommendation"] == "audition_dialogue_or_isolate"
        x["beats"][0]["keep_source_audio"] = True
        x["beats"][0]["source_audio"] = x["beats"][0]["source_audio_candidate"]
        x["beats"][0]["pre_lap_s"] = 0.2
        x["beats"][0]["tail_s"] = 0.2
        x["beats"][0]["source_bounds_s"] = [0.3, 2.8]
        x["assets"]["voice"] = str(voice)
        plan2 = p / "editorial.json"
        plan2.write_text(json.dumps(x))
        out2 = p / "editorial-out.json"
        subprocess.run([sys.executable, str(ROOT / "workers" / "sound_editorial.py"),
                        "--input", str(plan2), "--out", str(out2)], check=True)
        edited = json.loads(out2.read_text())
        assert edited["stems"]["scene_dialogue"][0]["source_in_s"] == 0.3
        assert edited["stems"]["scene_dialogue"][0]["start_s"] == 0.0
        assert edited["stems"]["scene_dialogue"][0]["end_s"] == 2.0
        assert edited["stems"]["scene_dialogue"][0]["role"] == "scene_dialogue"
        rendered = p / "scene-master.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "production_mix.py"),
                        "--plan", str(out2), "--out", str(rendered)], check=True)
        report = json.loads(rendered.with_suffix(".json").read_text())
        assert report["pass"] and "scene_dialogue" in report["roles"]
        assert report["source_offsets_s"] == [0.3]
        # Auto-safe may retain audible non-speech texture, but keeps speech
        # candidates pending unless the reel labels them as diegetic dialogue.
        auto = p / "auto.json"
        subprocess.run([sys.executable, str(WORKER), "--plan", str(plan), "--word-clock", str(clock),
                        "--policy", "auto-safe", "--out", str(auto)], check=True)
        automatic = json.loads(auto.read_text())
        assert automatic["source_audio_policy"] == "auto-safe"
        assert automatic["beats"][0]["source_audio_selection"] == "speech_overlap_review"
        assert automatic["beats"][0]["keep_source_audio"] is True
    print("PASS reel-to-sound bridge preserves selected source audio and trim offset")


def test_auto_safe_does_not_keep_unknown_source_speech(tmp_path):
    video = tmp_path / "clip.mp4"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi",
                    "-i", "color=c=black:s=320x180:r=24", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=48000", "-t", "1", "-c:v", "libx264",
                    "-pix_fmt", "yuv420p", "-c:a", "aac", str(video)], check=True)
    import hashlib
    digest = hashlib.sha256(video.read_bytes()).hexdigest()
    plan = tmp_path / "reel.json"
    plan.write_text(json.dumps({"schema": 1, "fps": 24, "frames": 24,
        "assets": {"clip.mp4": {"review": True, "sha256": digest}},
        "cuts": [{"at": 0, "asset": "clip.mp4", "in_us": 0, "why": "unknown source speech"}]}))
    out = tmp_path / "beats.json"
    subprocess.run([sys.executable, str(WORKER), "--plan", str(plan), "--policy", "auto-safe", "--out", str(out)], check=True)
    beat = json.loads(out.read_text())["beats"][0]
    assert beat["source_speech_ratio"] is None
    assert beat["keep_source_audio"] is False
    assert beat["source_audio_selection"] == "unknown_speech_review"


def test_texture_intent_keeps_candidate_without_promoting_source_control(tmp_path):
    video = tmp_path / "clip.mp4"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi",
                    "-i", "color=c=black:s=320x180:r=24", "-f", "lavfi",
                    "-i", "sine=frequency=330:sample_rate=48000", "-t", "1",
                    "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", str(video)], check=True)
    import hashlib
    digest = hashlib.sha256(video.read_bytes()).hexdigest()
    plan = tmp_path / "reel.json"
    plan.write_text(json.dumps({"schema": 1, "fps": 24, "frames": 24,
        "assets": {"clip.mp4": {"review": True, "sha256": digest}},
        "cuts": [{"at": 0, "asset": "clip.mp4", "in_us": 0,
                   "why": "retain a reviewed non-speech texture", "source_audio_intent": "texture"}]}))
    out = tmp_path / "beats.json"
    subprocess.run([sys.executable, str(WORKER), "--plan", str(plan), "--policy", "auto-safe", "--out", str(out)], check=True)
    beat = json.loads(out.read_text())["beats"][0]
    assert beat["keep_source_audio"] is False
    assert beat["source_texture"] is True
    assert beat["source_audio_selection"] == "approved_source_texture"
    assert beat["source_audio"] == beat["source_audio_candidate"]

if __name__ == "__main__":
    test_sound_reel_bridge()

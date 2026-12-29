from pathlib import Path
import json, subprocess, sys, tempfile

ROOT = Path(__file__).resolve().parents[1]

def run():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d); audio = p / "a.wav"; plan = p / "p.json"; report = p / "r.json"
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        "sine=frequency=220:sample_rate=48000", "-t", "1", str(audio)], check=True)
        plan.write_text(json.dumps({"schema": 1, "duration_s": 1,
            "stems": {"voice": [{"path": "voice.wav"}], "music": [{"path": "music.wav"}]},
            "silence_windows": []}))
        subprocess.run([sys.executable, str(ROOT / "workers" / "sound_critic.py"), "--input", str(audio),
                        "--plan", str(plan), "--out", str(report)], check=True)
        x = json.loads(report.read_text())
        assert x["duration_s"] == 1.0 and x["checks"]["stems"] and x["score"] > 0
        sys.path.insert(0, str(ROOT / "workers"))
        import sound_critic
        sound_critic._audio = lambda _: __import__("numpy").tile((0.05 * __import__("numpy").sin(__import__("numpy").arange(48000, dtype="float32") / 10))[:, None], (1, 2))
        foreground = {"duration_s": 1, "stems": {"music": [{}], "scene_dialogue": [{}]},
                      "scene_windows": [{"scene_dbfs": -10, "vo_dbfs": -12}], "silence_windows": []}
        assert sound_critic.critique(audio, foreground)["checks"]["scene_dialogue"]
        foreground["scene_windows"][0]["scene_dbfs"] = -15
        assert not sound_critic.critique(audio, foreground)["checks"]["scene_dialogue"]
        masked = {"duration_s": 1, "stems": {"music": [{}]}, "silence_windows": [],
                  "speech_windows": [{"headroom_db": 1.5}]}
        masked_result = sound_critic.critique(audio, masked)
        assert not masked_result["checks"]["speech_headroom"]
        assert "voice is masked by the backing bed in a measured speech window" in masked_result["issues"]
        compact = sound_critic.critique(audio, {"duration_s": 1, "stems": {"music": [{}]}, "silence_windows": []}, bed_mode=True)
        assert compact["pass"] and compact["score"] >= 90
        music_led = sound_critic.critique(audio, {"duration_s": 1, "stems": {"voice": [], "scene_dialogue": [], "music": [{}]}, "silence_windows": []})
        assert music_led["checks"]["loudness"] and music_led["program_type"] == "music_or_ambience"
        dialogue = sound_critic.critique(audio, {"duration_s": 1, "stems": {"voice": [{}], "music": [{}]}, "integrated_lufs": -16.5, "silence_windows": []})
        assert dialogue["integrated_lufs"] == dialogue["rms_dbfs"]
        creative = {"duration_s": 1, "stems": {"voice": [{}], "music": [{}], "sfx": [{}], "room_tone": [{}]},
                    "silence_windows": [{"start_s": 0, "end_s": .1}] * 3,
                    "creative_gate": {"min_nonvoice_roles": 3, "max_stereo_correlation": 1.0, "min_pause_windows": 3}}
        creative_result = sound_critic.critique(audio, creative)
        assert creative_result["checks"]["creative_audio"]
        creative["creative_gate"]["max_stereo_correlation"] = .5
        assert not sound_critic.critique(audio, creative)["checks"]["creative_audio"]
        bed = p / "bed.wav"
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        "sine=frequency=220:sample_rate=48000", "-f", "lavfi", "-i",
                        "sine=frequency=330:sample_rate=48000", "-filter_complex", "[0:a][1:a]amerge=inputs=2",
                        "-ac", "2", "-t", "1", str(bed)], check=True)
        import importlib
        sound_critic = importlib.reload(sound_critic)
        creative["creative_gate"]["max_stereo_correlation"] = .98
        bed_result = sound_critic.critique(audio, creative, bed_path=bed)
        assert bed_result["creative_audio"]["stereo_correlation"] < .98
        assert bed_result["checks"]["creative_audio"]
        reference = p / "reference.wav"
        reference.write_bytes(audio.read_bytes())
        cli_creative = p / "creative-plan.json"
        cli_creative.write_text(json.dumps({**creative, "creative_gate": {
            "reference_audio": "reference.wav", "min_nonvoice_roles": 3,
            "max_stereo_correlation": 1.0, "max_reference_correlation": 1.0,
            "min_pause_windows": 3}, "silence_windows": []}))
        cli_creative_report = p / "creative-report.json"
        subprocess.run([sys.executable, str(ROOT / "workers" / "sound_critic.py"),
                        "--input", str(audio), "--plan", str(cli_creative),
                        "--out", str(cli_creative_report)], check=True)
        assert json.loads(cli_creative_report.read_text())["creative_audio"]["reference_correlation"] == 1.0
        mix_report = p / "mix-report.json"
        mix_report.write_text(json.dumps({"speech_windows": [{"headroom_db": 1.0}], "scene_windows": [], "bed_output": None}))
        cli_plan = p / "cli-plan.json"
        cli_plan.write_text(json.dumps({"duration_s": 1, "stems": {"voice": [{}], "music": [{}]}, "silence_windows": []}))
        cli_report = p / "cli-report.json"
        subprocess.run([sys.executable, str(ROOT / "workers" / "sound_critic.py"), "--input", str(audio),
                        "--plan", str(cli_plan), "--mix-report", str(mix_report), "--out", str(cli_report)], check=True)
        assert not json.loads(cli_report.read_text())["checks"]["speech_headroom"]
    print("PASS sound critic duration, peak, stems and editorial score")

if __name__ == "__main__":
    run()


def test_sound_critic_contract():
    run()


def test_sound_critic_transition_gate():
    import sys
    import numpy as np
    sys.path.insert(0, str(ROOT / "workers"))
    import sound_critic
    wave = np.ones((sound_critic.RATE, 2), dtype="float32") * .01
    wave[sound_critic.RATE // 2:] *= 10
    sound_critic._audio = lambda _: wave
    result = sound_critic.critique(
        Path("unused.wav"),
        {"duration_s": 1, "stems": {"voice": [{}], "room_tone": [{}]},
         "silence_windows": [], "transition_gate": {"points": [{"at_s": .5, "max_delta_db": 3}]}}
    )
    assert not result["checks"]["transition_continuity"]
    assert "a bed transition changes level too abruptly" in result["issues"]

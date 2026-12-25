from pathlib import Path
import json, subprocess, sys, tempfile

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "workers" / "sound_editorial.py"

def run():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d)
        voice, music, room, sfx = [p / x for x in ("voice.wav", "music.wav", "room.wav", "hit.wav")]
        for out, freq in ((voice, 220), (music, 330), (room, 90), (sfx, 880)):
            subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                            f"sine=frequency={freq}:sample_rate=48000", "-t", "2", str(out)], check=True)
        source = p / "source.json"
        source.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
            "voice": str(voice), "music": [str(music)], "ambience": [str(room)], "sfx": {"impact": str(sfx)}},
            "beats": [{"start_s": 0, "end_s": 1, "text": "We begin", "mood": "tense"},
                      {"start_s": 1, "end_s": 2, "text": "But the truth arrives", "mood": "tense",
                       "tags": ["reveal", "action"], "event_s": 1.4, "sfx": "impact"}]}))
        out = p / "plan.json"
        subprocess.run([sys.executable, str(WORKER), "--input", str(source), "--out", str(out)], check=True)
        x = json.loads(out.read_text())
        assert x["review"]["status"] == "READY_FOR_RENDER"
        assert x["silence_windows"] and x["stems"]["sfx"]
        assert x["stems"]["music"][0]["pre_lap_s"] == 0
        rendered = p / "master.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "production_mix.py"), "--plan", str(out), "--out", str(rendered)], check=True)
        report = json.loads(rendered.with_suffix(".json").read_text())
        assert report["pass"] and report["duration_s"] == 2.0
    print("PASS editorial sound planner layers, reveal silence and action SFX")

if __name__ == "__main__":
    run()

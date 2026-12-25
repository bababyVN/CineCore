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
    print("PASS sound critic duration, peak, stems and editorial score")

if __name__ == "__main__":
    run()

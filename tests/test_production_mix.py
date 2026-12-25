from pathlib import Path
import json, subprocess, sys, tempfile

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "workers" / "production_mix.py"

def run():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d)
        voice, music = p / "voice.wav", p / "music.wav"
        for out, freq in ((voice, 220), (music, 440)):
            subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi",
                "-i", f"sine=frequency={freq}:sample_rate=48000", "-t", "1.2", str(out)], check=True)
        plan = p / "mix.json"
        plan.write_text(json.dumps({"schema": 1, "duration_s": 1, "layers": [
            {"path": str(voice), "role": "voice", "gain_db": -3},
            {"path": str(music), "role": "music", "gain_db": -12},
        ]}))
        out = p / "master.wav"
        result = subprocess.run([sys.executable, str(WORKER), "--plan", str(plan), "--out", str(out)],
                                check=True, text=True, capture_output=True)
        report = json.loads(out.with_suffix(".json").read_text())
        assert out.is_file() and report["pass"] and report["ducking"]
        audit = p / "audit.json"
        subprocess.run([sys.executable, str(WORKER), "--audit", str(out), "--out", str(audit)], check=True)
        assert json.loads(audit.read_text())["pass"]
    print("PASS production_mix voice ducking, duration and audio QC")

if __name__ == "__main__":
    run()

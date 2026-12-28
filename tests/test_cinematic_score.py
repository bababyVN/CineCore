from pathlib import Path
import json, subprocess, sys, tempfile
import numpy as np
import soundfile as sf

ROOT = Path(__file__).resolve().parents[1]

def test_cinematic_score():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d)
        out = p / "score.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "cinematic_score.py"),
                        "--out", str(out), "--duration", "3", "--mood", "tense"], check=True)
        meta = json.loads(out.with_suffix(".json").read_text())
        assert out.is_file() and meta["duration_s"] == 3.0 and meta["sample_count"] == 0
        sample_dir = p / "samples"
        sample_dir.mkdir()
        t = np.arange(48000, dtype=np.float32) / 48000
        for name, freq in (("pizzT_A2.wav", 110), ("susVib_C3.wav", 220), ("UR1_C3_pp.wav", 330)):
            sf.write(sample_dir / name, 0.03 * np.sin(2 * np.pi * freq * t), 48000)
        rich = p / "rich.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "cinematic_score.py"),
                        "--out", str(rich), "--duration", "3", "--mood", "curious",
                        "--sample-dir", str(sample_dir)], check=True)
        y, _ = sf.read(rich, dtype="float32")
        assert json.loads(rich.with_suffix(".json").read_text())["sample_count"] == 3
        assert float(np.max(np.abs(y))) > 0.2
    print("PASS cinematic score keeps a portable fallback and gain-stages reviewed samples")

if __name__ == "__main__":
    test_cinematic_score()

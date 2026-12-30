"""Read approved English text locally. Each nonempty line is one take."""
import argparse
import json
import os
from pathlib import Path
import tempfile


def stamp(ms):
    seconds, ms = divmod(ms, 1000)
    minutes, seconds = divmod(seconds, 60)
    hours, minutes = divmod(minutes, 60)
    return f"{hours:02}:{minutes:02}:{seconds:02},{ms:03}"


def narrate(script, out, voice, speed):
    if (not script.is_file() or script.suffix.lower() != ".txt" or script.stat().st_size > 256*1024
            or out.exists() or out.is_symlink() or not 0.75 <= speed <= 1.4):
        raise ValueError("Use a UTF-8 .txt up to 256 KiB, a new folder and speed 0.75–1.4")
    lines = script.read_text("utf-8-sig").strip().splitlines()
    if not lines or any(len(line) > 1500 or "\x00" in line for line in lines):
        raise ValueError("Use one spoken thought per line, up to 1500 characters")
    if not os.getenv("HF_HOME"):
        raise ValueError("Use the full CineCore runtime with its local model cache")
    import numpy as np
    import onnxruntime as rt
    import soundfile as sf
    from kokoro_onnx import Kokoro

    cache = Path(os.environ["HF_HOME"]) / "kokoro"
    config = rt.SessionOptions()
    config.intra_op_num_threads = min(4, os.cpu_count() or 1)
    model = Kokoro.from_session(rt.InferenceSession(str(cache/"kokoro-v1.0.onnx"), config,
                                providers=["CPUExecutionProvider"]), str(cache/"voices-v1.0.bin"))
    if voice not in model.voices or not voice.startswith(("af_", "am_", "bf_", "bm_")):
        raise ValueError("Choose an installed English stock voice")
    rate = 24000
    cues = []
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as folder:
        stage = Path(folder) / "take"
        stage.mkdir()
        with sf.SoundFile(stage/"voice.wav", "x", rate, 1, subtype="PCM_24") as track:
            for line in lines:
                if not line.strip():
                    track.write(np.zeros(rate//3))
                    continue
                audio, hz = model.create(line.strip(), voice=voice, speed=speed,
                                         lang="en-us" if voice.startswith("a") else "en-gb")
                if hz != rate or not len(audio) or not np.isfinite(audio).all() or np.max(np.abs(audio)) < .001:
                    raise ValueError(f"Invalid take on phrase {len(cues)+1}")
                start = round(track.tell()*1000/rate)
                track.write(audio / max(1., float(np.max(np.abs(audio))) / .98))
                end = round(track.tell()*1000/rate)
                cues.append(f"{len(cues)+1}\n{stamp(start)} --> {stamp(end)}\n{line.strip()}\n\n")
        (stage/"phrases.srt").write_text("".join(cues), encoding="utf8")
        stage.rename(out)
    return dict(status="REVIEW", voice=voice, phrases=len(cues), duration_ms=end,
                wav=str((out/"voice.wav").resolve()), srt=str((out/"phrases.srt").resolve()),
                next="Listen for delivery and names. SRT marks recorded phrase spans only. Align words before precise edits.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--voice", default="am_fenrir")
    parser.add_argument("--speed", type=float, default=1.)
    args = parser.parse_args()
    print(json.dumps(narrate(args.input, args.out_dir, args.voice, args.speed), ensure_ascii=False))

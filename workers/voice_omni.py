"""Optional local OmniVoice adapter. It never downloads, uploads or fine-tunes a voice.

The check path is metadata-only. Generation is explicit, requires a local model directory and
an authorized reference recording plus exact transcript. Outputs are new files.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def inspect(model_dir: Path, ref_audio: Path | None, ref_text: str | None) -> dict:
    if not model_dir.is_dir():
        raise ValueError("OmniVoice model directory is missing. Use an installed local model only.")
    weights = sorted(p for p in model_dir.rglob("*") if p.is_file() and p.suffix.lower() in {".safetensors", ".bin", ".pt"})
    if not weights:
        raise ValueError("No local OmniVoice weight file was found. No download is performed.")
    if ref_audio is None or not ref_audio.is_file():
        raise ValueError("An authorized local reference recording is required.")
    if not ref_text or not ref_text.strip():
        raise ValueError("The reference transcript is required.")
    if ref_audio.stat().st_size == 0:
        raise ValueError("Reference recording is empty.")
    return {
        "model_dir": str(model_dir),
        "weights": [{"path": str(p), "bytes": p.stat().st_size, "sha256": sha256(p)} for p in weights[:32]],
        "reference": {"path": str(ref_audio), "bytes": ref_audio.stat().st_size, "sha256": sha256(ref_audio)},
        "reference_transcript": " ".join(ref_text.split()),
        "sample_rate_hz": 24000,
        "local_only": True,
        "fine_tune": False,
        "identity_before_emotion": True,
    }


def generate(model_dir: Path, text: str, ref_audio: Path, ref_text: str, out: Path, device: str) -> dict:
    if out.exists():
        raise FileExistsError(f"Output already exists: {out}")
    os.environ.setdefault("HF_HUB_OFFLINE", "1")
    os.environ.setdefault("TRANSFORMERS_OFFLINE", "1")
    try:
        import soundfile as sf
        import torch
        from omnivoice import OmniVoice
    except ImportError as exc:
        raise RuntimeError("Install OmniVoice in its isolated local environment before generation.") from exc
    if device not in {"cpu", "cuda"}:
        raise ValueError("Device must be cpu or cuda")
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = OmniVoice.from_pretrained(str(model_dir), device_map=("cuda:0" if device == "cuda" else "cpu"), dtype=dtype)
    audio = model.generate(text=text, ref_audio=str(ref_audio), ref_text=ref_text)[0]
    out.parent.mkdir(parents=True, exist_ok=True)
    sf.write(out, audio, 24000)
    return {"out": str(out), "sample_rate_hz": 24000, "model_dir": str(model_dir), "verified": False}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--check", action="store_true")
    p.add_argument("--model-dir", type=Path, required=True)
    p.add_argument("--ref-audio", type=Path, required=True)
    p.add_argument("--ref-text", required=True)
    p.add_argument("--text")
    p.add_argument("--out", type=Path)
    p.add_argument("--device", choices=["cpu", "cuda"], default="cuda")
    a = p.parse_args()
    report = inspect(a.model_dir, a.ref_audio, a.ref_text)
    if not a.check:
        if not a.text or not a.out:
            raise ValueError("Generation requires --text and a new --out path.")
        report["generation"] = generate(a.model_dir, a.text, a.ref_audio, a.ref_text, a.out, a.device)
    print(json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    main()

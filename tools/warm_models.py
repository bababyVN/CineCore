"""Warm CineCore's local AI models and write a machine-readable readiness report.

This script never uploads project media. It only downloads the explicitly listed
model artifacts into the project-local cache and records per-model failures.
"""
from __future__ import annotations

import argparse
import gc
import json
import os
import platform
import shutil
import subprocess
import sys
import time
from pathlib import Path

MODELS = (
    ("siglip2", "google/siglip2-so400m-patch14-384", "vision", "model-card"),
    ("grounding_dino", "IDEA-Research/grounding-dino-tiny", "objects", "model-card"),
    ("sam2", "facebook/sam2.1-hiera-tiny", "tracking", "model-card"),
    ("depth_anything", "depth-anything/Depth-Anything-V2-Small-hf", "depth", "model-card"),
    ("faster_whisper_small", "small", "speech", "faster-whisper-model-license"),
)


def _run_nvidia_smi() -> dict:
    try:
        result = subprocess.run(
            ["nvidia-smi", "--query-gpu=name,driver_version,memory.total",
             "--format=csv,noheader,nounits"],
            capture_output=True, text=True, timeout=10, check=True,
        )
    except (OSError, subprocess.SubprocessError):
        return {"available": False}
    rows = []
    for line in result.stdout.splitlines():
        parts = [part.strip() for part in line.split(",")]
        if len(parts) == 3:
            rows.append({"name": parts[0], "driver": parts[1], "vram_mb": parts[2]})
    return {"available": bool(rows), "gpus": rows}


def _runtime() -> dict:
    ollama = shutil.which("ollama")
    value = {"python": sys.version.split()[0], "platform": platform.platform(), "gpu": _run_nvidia_smi(),
             "ollama": {"status": "installed", "path": ollama} if ollama else {"status": "unavailable"}}
    try:
        import torch
        value.update({
            "torch": torch.__version__,
            "cuda_available": bool(torch.cuda.is_available()),
            "cuda_runtime": torch.version.cuda,
            "cuda_devices": int(torch.cuda.device_count()),
        })
    except (ImportError, OSError) as exc:
        value.update({"torch": None, "cuda_available": False, "torch_error": str(exc)[:240]})
    return value


def _load_model(name: str, model_id: str, runtime: dict) -> None:
    if name == "faster_whisper_small":
        from faster_whisper import WhisperModel
        device = "cuda" if runtime.get("cuda_available") else "cpu"
        compute = "float16" if device == "cuda" else "int8"
        WhisperModel(model_id, device=device, compute_type=compute)
        return
    from transformers import (
        AutoImageProcessor, AutoModel, AutoModelForDepthEstimation,
        AutoModelForZeroShotObjectDetection, AutoProcessor,
    )
    if name == "siglip2":
        AutoProcessor.from_pretrained(model_id)
        AutoModel.from_pretrained(model_id)
    elif name == "grounding_dino":
        AutoProcessor.from_pretrained(model_id)
        AutoModelForZeroShotObjectDetection.from_pretrained(model_id)
    elif name == "sam2":
        processor = AutoProcessor.from_pretrained(model_id)
        loader = getattr(__import__("transformers"), "Sam2VideoModel", None)
        if loader is None:
            raise RuntimeError("installed transformers has no Sam2VideoModel")
        loader.from_pretrained(model_id)
        del processor
    elif name == "depth_anything":
        AutoImageProcessor.from_pretrained(model_id)
        AutoModelForDepthEstimation.from_pretrained(model_id)
    else:
        raise ValueError(f"unknown model {name}")


def warm(root: Path, cache: Path, out: Path, dry_run: bool = False) -> dict:
    root = root.resolve()
    cache = cache.resolve()
    out = out.resolve()
    cache.mkdir(parents=True, exist_ok=True)
    os.environ["HF_HOME"] = str(cache)
    os.environ["TRANSFORMERS_CACHE"] = str(cache)
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    runtime = _runtime()
    rows = []
    for name, model_id, capability, license_note in MODELS:
        row = {"name": name, "model_id": model_id, "capability": capability,
               "license": license_note, "cache": str(cache), "status": "pending"}
        started = time.monotonic()
        if dry_run:
            row["status"] = "dry_run"
        else:
            try:
                _load_model(name, model_id, runtime)
                row["status"] = "ready" if runtime.get("cuda_available") or capability == "speech" else "ready_cpu"
            except Exception as exc:  # a failed optional model must not erase the other results
                row["status"] = "fallback_cpu" if runtime.get("cuda_available") and capability in {"vision", "objects", "tracking", "depth"} else "unavailable"
                row["error"] = f"{type(exc).__name__}: {exc}"[:500]
            finally:
                gc.collect()
        row["seconds"] = round(time.monotonic() - started, 2)
        rows.append(row)
    report = {"schema": 1, "root": str(root), "cache": str(cache), "runtime": runtime,
              "models": rows, "network": "model downloads only", "media_uploaded": False}
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--model-cache", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    root = args.root.resolve()
    cache = args.model_cache or root / ".local" / "models" / "huggingface"
    out = args.out or root / ".local" / "model-warmup-report.json"
    report = warm(root, cache, out, args.dry_run)
    print(json.dumps({"out": str(out.resolve()), "cuda": report["runtime"].get("cuda_available", False),
                      "models": {row["name"]: row["status"] for row in report["models"]}}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())


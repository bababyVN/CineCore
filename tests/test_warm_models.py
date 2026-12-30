import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def test_warmup_and_installed_runtime_use_the_same_model_paths(monkeypatch, tmp_path):
    from tools import warm_models
    for key in ("HF_HOME", "HF_HUB_CACHE", "TRANSFORMERS_CACHE", "HF_HUB_DISABLE_TELEMETRY"):
        monkeypatch.setenv(key, str(tmp_path / "old"))
    monkeypatch.setattr(warm_models, "_runtime", lambda: {})
    cache = tmp_path / "new"
    warm_models.warm(tmp_path, cache, tmp_path / "report.json", dry_run=True)
    assert Path(os.environ["HF_HUB_CACHE"]) == cache / "hub"
    assert Path(os.environ["HF_HOME"]) == Path(os.environ["TRANSFORMERS_CACHE"]) == cache


def test_warm_models_dry_run_is_local_and_complete(tmp_path):
    out = tmp_path / "model-report.json"
    cache = tmp_path / "models"
    result = subprocess.run([sys.executable, ROOT / "tools/warm_models.py", "--root", ROOT,
                             "--model-cache", cache, "--out", out, "--dry-run"],
                            text=True, capture_output=True, check=True)
    report = json.loads(out.read_text(encoding="utf8"))
    assert report["media_uploaded"] is False
    assert report["runtime"]["ollama"]["status"] in {"installed", "unavailable"}
    assert {row["name"] for row in report["models"]} == {
        "siglip2", "grounding_dino", "sam2", "depth_anything", "faster_whisper_small", "kokoro"
    }
    assert all(row["status"] == "dry_run" for row in report["models"])
    assert "cuda" in json.loads(result.stdout)

from pathlib import Path
from unittest.mock import patch
import json
import sys

from tools import install


def test_mingw_unicode_checkout_preserves_existing_install_on_copy_error(tmp_path):
    root = tmp_path / "Máy mới"
    target = "x86_64-pc-windows-gnu"
    binary = root / "target" / target / "release/cinecore.exe"
    binary.parent.mkdir(parents=True)
    binary.write_bytes(b"previous")

    def compile_stub(cwd, command, *, env):
        assert cwd == root and command[-2] == "--target-dir"
        exe = Path(command[-1]) / target / "release/cinecore.exe"
        exe.parent.mkdir(parents=True)
        exe.write_bytes(b"new")

    with patch.object(install, "run", compile_stub):
        args = root, ["cargo", "build", "--target", target], binary, None
        with patch.object(install.shutil, "copy2", side_effect=OSError("disk full")):
            try:
                install.build_release(*args)
            except OSError as exc:
                assert str(exc) == "disk full"
            else:
                raise AssertionError("Copy failure was hidden")
        assert binary.read_bytes() == b"previous"
        install.build_release(*args)
        assert binary.read_bytes() == b"new"


def test_model_step_status_never_calls_a_failed_warmup_ready(tmp_path):
    report = tmp_path / ".local" / "model-warmup-report.json"
    report.parent.mkdir()
    report.write_text(json.dumps({"runtime": {"cuda_available": False}, "models": [
        {"name": "siglip2", "status": "unavailable"},
        {"name": "faster_whisper_small", "status": "ready_cpu"},
    ]}), encoding="utf8")
    result = install._model_step_status(tmp_path, skipped=False)
    assert result["status"] == "degraded"
    assert result["models"]["siglip2"] == "unavailable"


def test_model_step_status_requires_a_report(tmp_path):
    result = install._model_step_status(tmp_path, skipped=False)
    assert result["status"] == "failed"


def test_fresh_smoke_paths_are_unique_and_do_not_reuse_outputs(tmp_path):
    first = install._fresh_smoke_path(tmp_path, "install-smoke")
    second = install._fresh_smoke_path(tmp_path, "install-smoke")
    assert first != second and first.parent == second.parent


def test_skill_stage_paths_are_unique_for_repeated_upgrades(tmp_path):
    first = install._fresh_skill_stage_path(tmp_path, "codex")
    second = install._fresh_skill_stage_path(tmp_path, "codex")
    assert first != second and first.parent == second.parent


def test_cuda_install_is_skipped_without_nvidia(monkeypatch, tmp_path):
    monkeypatch.setattr(install, "tool", lambda name: None)
    result = install._ensure_cuda_torch(tmp_path, Path(sys.executable))
    assert result["status"] == "ready_cpu"

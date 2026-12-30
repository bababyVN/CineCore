from pathlib import Path
from unittest.mock import patch
import json
import sys
import tempfile
import tomllib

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


def test_partial_cache_and_blackwell_wheels(monkeypatch, tmp_path):
    report = tmp_path / ".local" / "model-warmup-report.json"
    report.parent.mkdir()
    report.write_text(json.dumps({"models": [{"name": "siglip2", "status": "ready"}]}))
    assert install._model_step_status(tmp_path, skipped=False)["status"] == "degraded"
    monkeypatch.delenv("CINECORE_TORCH_INDEX_URL", raising=False)
    with patch.object(install.subprocess, "check_output", return_value="8.6\n12.0\n"):
        assert install._cuda_index().endswith("/cu128")
    with patch.object(install.subprocess, "check_output", return_value="8.6\n"):
        assert install._cuda_index().endswith("/cu126")


def test_fresh_smoke_paths_are_unique_and_do_not_reuse_outputs(tmp_path):
    first = install._fresh_smoke_path(tmp_path, "install-smoke")
    second = install._fresh_smoke_path(tmp_path, "install-smoke")
    assert first != second and first.parent == second.parent


def test_text_smoke_fixture_must_live_outside_the_engine(tmp_path):
    smoke = Path(tempfile.mkdtemp(prefix="cinecore-install-smoke-"))
    assert not smoke.is_relative_to(tmp_path)


def test_skill_stage_paths_are_unique_for_repeated_upgrades(tmp_path):
    first = install._fresh_skill_stage_path(tmp_path, "codex")
    second = install._fresh_skill_stage_path(tmp_path, "codex")
    assert first != second and first.parent == second.parent


def test_cuda_install_is_skipped_without_nvidia(monkeypatch, tmp_path):
    monkeypatch.setattr(install, "tool", lambda name: None)
    result = install._ensure_cuda_torch(tmp_path, Path(sys.executable))
    assert result["status"] == "ready_cpu"


def test_old_skill_cannot_be_verified_as_new_even_with_valid_json(tmp_path):
    exe = tmp_path / "old"
    exe.write_bytes(b"previous")
    command = [sys.executable, "-c", f"print({json.dumps({'executable': str(exe)})!r})"]
    result = install._step(tmp_path, "skill_and_mcp", command)
    assert result["status"] == "failed" and "does not match" in result["error"]


def test_native_mcp_registration_is_scoped_and_preserves_custom_entries(tmp_path, monkeypatch):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path / "codex"))
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(tmp_path / "claude"))
    monkeypatch.setattr(install.Path, "home", lambda: tmp_path)
    for client, folder, name, cli in [
        ("codex", "codex", "config.toml", "codex"),
        ("claude", "claude", ".claude.json", "claude"),
        ("antigravity", ".gemini/config", "mcp_config.json", "agy"),
    ]:
        home = tmp_path / folder
        home.mkdir(parents=True)
        assert install._client_skills(client) == home / "skills"
        config = home / name
        exe = home / "skills/cinecore-studio/scripts/cinecore-studio"
        def add(args, **kwargs):
            assert args[0] == cli and args[-2:] == [str(exe), "studio-mcp"]
            config.write_text(('[mcp_servers.cinecore]\ncommand='+json.dumps(str(exe))+
                               '\nargs=["studio-mcp"]') if client == "codex" else json.dumps(
                dict(mcpServers=dict(cinecore=dict(command=str(exe), args=["studio-mcp"])))))
        with patch.object(install, "tool", return_value=cli), patch.object(install.subprocess, "run", side_effect=add) as call:
            assert install._client_mcp(client, exe)["changed"]
            assert install._client_mcp(client, exe)["status"] == "ready"
            original = config.read_bytes()
            assert install._client_mcp(client, exe.with_name("custom"))["status"] == "degraded"
            assert config.read_bytes() == original and call.call_count == 1
            config.write_text("not valid config")
            assert install._client_mcp(client, exe)["status"] == "degraded" and call.call_count == 1


def test_native_codex_mcp_repairs_a_mojibake_path_created_by_the_host_cli(tmp_path, monkeypatch):
    root = tmp_path / "Máy thử CineCore"
    monkeypatch.setenv("CODEX_HOME", str(root / "codex"))
    root.joinpath("codex").mkdir(parents=True)
    exe = root / "codex/skills/cinecore-studio/scripts/cinecore-studio.exe"
    exe.parent.mkdir(parents=True)
    def add(args, **kwargs):
        broken = str(exe).encode("utf-8").decode("latin-1")
        (root / "codex/config.toml").write_text(
            "[mcp_servers.cinecore]\ncommand=" + json.dumps(broken) + "\nargs=[\"studio-mcp\"]\n",
            encoding="utf8")
    with patch.object(install, "tool", return_value="codex"), patch.object(install.subprocess, "run", side_effect=add):
        result = install._client_mcp("codex", exe)
    assert result["status"] == "ready"
    assert tomllib.loads((root / "codex/config.toml").read_text())["mcp_servers"]["cinecore"]["command"] == str(exe)

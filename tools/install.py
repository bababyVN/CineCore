"""Install a portable CineCore checkout. Global skill installation is explicit."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
from pathlib import Path


def tool(name: str) -> str | None: return shutil.which(name)
def run(root: Path, args: list[str], *, env: dict[str, str] | None = None) -> None:
    subprocess.run(args, cwd=root, check=True, env=env)

def usable_msvc_linker() -> str | None:
    """Return link.exe only when it is the Microsoft linker, not another PATH tool."""
    linker = tool("link.exe")
    if not linker:
        return None
    probe = subprocess.run([linker], capture_output=True, text=True, check=False)
    output = f"{probe.stdout}\n{probe.stderr}".lower()
    return linker if "microsoft" in output and "linker" in output else None

def usable_mingw_gcc() -> str | None:
    """Find a GCC that targets MinGW, avoiding Cygwin/Unix GCC on Windows."""
    for name in ("x86_64-w64-mingw32-gcc", "gcc"):
        gcc = tool(name)
        if not gcc:
            continue
        probe = subprocess.run([gcc, "-dumpmachine"], capture_output=True, text=True, check=False)
        if "mingw" in probe.stdout.lower():
            return gcc
    return None


def gnu_release_build_command(root: Path) -> tuple[list[str], Path, dict[str, str] | None]:
    rustup = tool("rustup")
    mingw = usable_mingw_gcc()
    if rustup and mingw:
        installed = subprocess.run(
            [rustup, "toolchain", "list"], capture_output=True, text=True, check=False
        ).stdout
        if "windows-gnu" in installed:
            target = "x86_64-pc-windows-gnu"
            env = {**os.environ, "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER": mingw}
            return [rustup, "run", "stable-x86_64-pc-windows-gnu", "cargo",
                    "build", "--target", target, "--locked", "--release", "--bin", "cinecore"], \
                   root / "target" / target / "release/cinecore.exe", env
    raise SystemExit(
        "Windows MSVC link.exe is unavailable or failed. Install Visual C++ Build Tools, "
        "or install the stable-x86_64-pc-windows-gnu Rust toolchain with MinGW."
    )

def release_build_command(root: Path) -> tuple[list[str], Path, dict[str, str] | None]:
    """Choose a usable Windows linker without requiring the user to edit Cargo."""
    cargo = tool("cargo")
    if not cargo:
        raise SystemExit("cargo not found. Install Rust or omit --build.")
    output = root / ("target/release/cinecore.exe" if os.name == "nt" else "target/release/cinecore")
    if os.name != "nt" or usable_msvc_linker():
        return [cargo, "build", "--locked", "--release", "--bin", "cinecore"], output, None
    return gnu_release_build_command(root)

def build_release(root: Path, command: list[str], binary: Path, env: dict[str, str] | None) -> None:
    if "x86_64-pc-windows-gnu" not in command or str(root).isascii():
        return run(root, command, env=env)

    # MinGW can lose characters when passing object paths to ld and dlltool.
    with tempfile.TemporaryDirectory(prefix="cinecore-") as target:
        if not target.isascii():
            raise SystemExit("MinGW needs a private ASCII-only temp path. Set TMP and TEMP for this install or use MSVC.")
        run(root, [*command, "--target-dir", target], env=env)
        exe = Path(target) / binary.relative_to(root / "target")
        binary.parent.mkdir(parents=True, exist_ok=True)
        # Copy across volumes first. Replace the old executable only after a complete copy.
        with tempfile.TemporaryDirectory(dir=binary.parent) as staging:
            Path(shutil.copy2(exe, staging)).replace(binary)


EXTRAS = "vision-gpu,crawler,audio-pro,review,scale,stems,test"


def _old_prompt_contract(root: Path) -> dict:
    """Refuse a full install when the one beginner prompt cannot carry the release.

    The public beginner prompt is the compatibility boundary for new machines.
    Keep this check deliberately boring and local so a feature cannot land only
    in a checkout while the prompt-driven installer silently omits it.
    """
    required_files = (
        "docs/BEGINNER_INSTALL_PROMPT.vi.md",
        "docs/BEGINNER_INSTALL_PROMPT.md",
        "docs/START_HERE.vi.md",
        "docs/START_HERE.md",
        "tools/install.py",
        "tools/warm_models.py",
        "workers/source_reuse_policy.py",
        "workers/studio_reel.py",
        "workers/studio_research.py",
        "workers/studio_acquire.py",
        "workers/studio_find.py",
        "workers/studio_voice.py",
        "workers/sfx_install.py",
        "assets/sfx/manifest.json",
        "tests/test_studio_reel.py",
        "requirements.txt",
        "mcp/studio.mjs",
        "mcp/cinecore-mcp.mjs",
        "skills/cinecore-studio/SKILL.md",
        "skills/cinecore-studio/agents/openai.yaml",
        ".agent/skills/cinecore-studio/SKILL.md",
        ".agent/skills/cinecore-studio/agents/openai.yaml",
    )
    errors: list[str] = [str(path) for path in required_files if not (root / path).is_file()]
    if errors:
        return {"name": "old_prompt_contract", "status": "failed", "errors": errors}

    vi = (root / "docs/BEGINNER_INSTALL_PROMPT.vi.md").read_text(encoding="utf8")
    en = (root / "docs/BEGINNER_INSTALL_PROMPT.md").read_text(encoding="utf8")
    vi_markers = (
        "https://github.com/bababyVN/CineCore/blob/main/docs/BEGINNER_INSTALL_PROMPT.vi.md",
        "python tools/install.py --full --client <HOST>",
        "gồm GPU/CUDA, extras, model local, SFX, MCP, skill và smoke test bằng kịch bản chữ.",
        "vision-gpu,crawler,audio-pro,review,scale,stems,test",
        "warm_models.py",
        "install-report.json",
    )
    en_markers = (
        "https://github.com/bababyVN/CineCore/blob/main/docs/BEGINNER_INSTALL_PROMPT.md",
        "python tools/install.py --full --client <HOST>",
        "including GPU/CUDA, all extras, local models, SFX, MCP, the skill and a text-only smoke test.",
        "vision-gpu,crawler,audio-pro,review,scale,stems,test",
        "warm_models.py",
        "install-report.json",
    )
    errors.extend(f"vi prompt missing: {marker}" for marker in vi_markers if marker not in vi)
    errors.extend(f"en prompt missing: {marker}" for marker in en_markers if marker not in en)

    def first_text_block(text: str) -> str:
        start = text.find("```text\n")
        if start < 0:
            return ""
        start += len("```text\n")
        end = text.find("\n```", start)
        return text[start:end] if end >= 0 else ""

    for source, copy in ((vi, root / "docs/START_HERE.vi.md"), (en, root / "docs/START_HERE.md")):
        if first_text_block(source) != first_text_block(copy.read_text(encoding="utf8")):
            errors.append(f"START_HERE prompt copy differs from BEGINNER_INSTALL_PROMPT: {copy.name}")
    installer = (root / "tools/install.py").read_text(encoding="utf8").split("\ndef venv_python(", 1)[-1]
    installer_markers = (
        "def full_install(", "--full", "--client", "warm_models.py",
        "install-skill", "mcp_profile", "text_intake_smoke", "scene_reuse_smoke", "frame_search_smoke", "search_coverage_smoke",
        "narration_smoke", "client_mcp", "sfx_recordings", "binary_sha256",
    )
    errors.extend(f"installer missing: {marker}" for marker in installer_markers if marker not in installer)
    if f"-e .[{EXTRAS}]" not in (root / "requirements.txt").read_text(encoding="utf8"):
        errors.append("requirements.txt does not expose the full extras set")
    for left, right in (
        ("skills/cinecore-studio/SKILL.md", ".agent/skills/cinecore-studio/SKILL.md"),
        ("skills/cinecore-studio/agents/openai.yaml", ".agent/skills/cinecore-studio/agents/openai.yaml"),
    ):
        if (root / left).read_bytes() != (root / right).read_bytes():
            errors.append(f"packaged skill copies differ: {left} != {right}")
    return {"name": "old_prompt_contract", "status": "ready" if not errors else "failed", "errors": errors}


def venv_python(root: Path) -> Path:
    return root / (".studio-venv/Scripts/python.exe" if os.name == "nt" else ".studio-venv/bin/python")


def _step(root: Path, name: str, command: list[str], *, env: dict[str, str] | None = None,
          optional: bool = False) -> dict:
    started = time.monotonic()
    try:
        # Keep long downloads visible to the operator. A silent bootstrap looks
        # like a stalled lightweight install on a fresh machine.
        skill = name in {"skill_and_mcp", "skill_stage"}
        result = subprocess.run(command, cwd=root, env=env, check=True, capture_output=skill)
        step = {"name": name, "status": "ready", "seconds": round(time.monotonic() - started, 2)}
        if skill:
            exe = Path(json.loads(result.stdout)["executable"])
            expected = _sha256(Path(command[0]))
            if not expected or not exe.is_absolute() or _sha256(exe) != expected:
                raise ValueError("Installed skill does not match the new binary")
            step["executable"] = str(exe)
        return step
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError, TypeError) as exc:
        detail = exc.stderr.decode("utf8", "replace") if getattr(exc, "stderr", None) else str(exc)
        return {"name": name, "status": "unavailable" if optional else "failed",
                "seconds": round(time.monotonic() - started, 2), "error": detail[-1000:]}


def _torch_runtime(root: Path, py: Path) -> dict:
    """Probe a real tensor operation so a CPU wheel cannot masquerade as CUDA-ready."""
    started = time.monotonic()
    probe = (
        "import json, torch; "
        "cuda=bool(torch.cuda.is_available()); "
        "value={'torch':torch.__version__,'cuda':cuda,'runtime':torch.version.cuda,'devices':torch.cuda.device_count()}; "
        "value['tensor_sum']=float(torch.ones((2,2), device='cuda').sum().item()) if cuda else None; "
        "print(json.dumps(value))"
    )
    try:
        result = subprocess.run([str(py), "-c", probe], cwd=root, capture_output=True,
                                text=True, check=False)
    except OSError as exc:
        return {"name": "torch_runtime", "status": "failed", "seconds": round(time.monotonic() - started, 2),
                "error": str(exc)[:1000]}
    if result.returncode:
        return {"name": "torch_runtime", "status": "failed", "seconds": round(time.monotonic() - started, 2),
                "error": (result.stderr or result.stdout)[-1000:]}
    try:
        payload = json.loads(result.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError):
        return {"name": "torch_runtime", "status": "failed", "seconds": round(time.monotonic() - started, 2),
                "error": "torch probe returned no JSON"}
    has_nvidia = bool(tool("nvidia-smi"))
    cuda = bool(payload.get("cuda")) and payload.get("tensor_sum") == 4.0
    if cuda:
        status = "ready"
    elif has_nvidia:
        status = "degraded"
    else:
        status = "ready_cpu"
    return {"name": "torch_runtime", "status": status, "seconds": round(time.monotonic() - started, 2),
            "runtime": payload, "gpu_present": has_nvidia}


def _cuda_index():
    index = os.getenv("CINECORE_TORCH_INDEX_URL")
    if index:
        return index
    # Blackwell (e.g. GeForce RTX 50) requires CUDA 12.8 or newer.
    try:
        output = subprocess.check_output(["nvidia-smi", "--query-gpu=compute_cap",
                                          "--format=csv,noheader,nounits"], text=True, timeout=10)
        if any(float(cap) >= 10 for cap in output.splitlines()):
            return "https://download.pytorch.org/whl/cu128"
    except (OSError, ValueError, subprocess.SubprocessError):
        pass
    return "https://download.pytorch.org/whl/cu126"


def _ensure_cuda_torch(root: Path, py: Path) -> dict:
    """Replace a CPU Torch wheel on an NVIDIA host with the official CUDA wheel."""
    if not tool("nvidia-smi"):
        return {"name": "torch_cuda_install", "status": "ready_cpu", "reason": "no NVIDIA runtime detected"}
    probe = _torch_runtime(root, py)
    if probe.get("status") == "ready":
        return {"name": "torch_cuda_install", "status": "ready", "reason": "CUDA tensor already works"}
    index = _cuda_index()
    step = _step(root, "torch_cuda_install", [str(py), "-m", "pip", "install", "--upgrade", "--force-reinstall",
                                                "torch", "torchvision", "--index-url", index])
    step["index_url"] = index
    return step


def _model_step_status(root: Path, *, skipped: bool) -> dict:
    if skipped:
        return {"name": "local_models", "status": "skipped"}
    report = root / ".local" / "model-warmup-report.json"
    try:
        payload = json.loads(report.read_text(encoding="utf8"))
    except (OSError, ValueError, TypeError):
        return {"name": "local_models", "status": "failed", "error": "model warmup report missing or invalid"}
    rows = payload.get("models") or []
    expected = {"siglip2", "grounding_dino", "sam2", "depth_anything", "faster_whisper_small", "kokoro"}
    ready = {"ready", "ready_cpu"}
    complete = expected.issubset(row.get("name") for row in rows)
    status = "ready" if complete and all(row.get("status") in ready for row in rows) else "degraded"
    if not rows:
        status = "failed"
    return {"name": "local_models", "status": status, "models":
            {row.get("name"): row.get("status") for row in rows},
            "runtime": payload.get("runtime", {})}


def _fresh_smoke_path(root: Path, prefix: str) -> Path:
    stamp = f"{time.strftime('%Y%m%d-%H%M%S')}-{uuid.uuid4().hex[:12]}"
    parent = root / ".local"
    parent.mkdir(parents=True, exist_ok=True)
    return parent / f"{prefix}-{stamp}"


def _fresh_skill_stage_path(root: Path, client: str) -> Path:
    stamp = f"{time.strftime('%Y%m%d-%H%M%S')}-{uuid.uuid4().hex[:12]}"
    parent = root / ".local" / "staged-skills"
    parent.mkdir(parents=True, exist_ok=True)
    return parent / f"{client}-{stamp}"


def _client_skills(client: str) -> Path:
    if client == "codex":
        return Path(os.getenv("CODEX_HOME") or Path.home() / ".codex") / "skills"
    if client == "claude":
        return Path(os.getenv("CLAUDE_CONFIG_DIR") or Path.home() / ".claude") / "skills"
    return Path.home() / ".gemini/config/skills"


def _client_mcp(client: str, exe: Path) -> dict:
    """Use the host's native command for a new entry. Never replace a custom server."""
    home = _client_skills(client).parent
    if client == "codex":
        config = home / "config.toml"
        args = ["codex", "mcp", "add", "cinecore", "--"]
    elif client == "claude":
        config = (home if os.getenv("CLAUDE_CONFIG_DIR") or (home / ".claude.json").exists()
                  else Path.home()) / ".claude.json"
        args = ["claude", "mcp", "add", "--scope", "user", "cinecore", "--"]
    else:
        config = home / "mcp_config.json"
        args = ["agy", "mcp", "add", "--type", "stdio", "cinecore"]
    step = dict(name="client_mcp", config=str(config), status="degraded", changed=False,
                command=str(exe), args=["studio-mcp"])

    def current():
        if not config.exists():
            return None
        text = config.read_text(encoding="utf-8-sig")
        rows = (tomllib.loads(text).get("mcp_servers", {}) if client == "codex"
                else json.loads(text).get("mcpServers", {}))
        if not isinstance(rows, dict) or ("cinecore" in rows and not isinstance(rows["cinecore"], dict)):
            raise ValueError("Unexpected MCP configuration")
        return rows.get("cinecore")

    try:
        if config.is_symlink():
            raise ValueError("Preserve a linked host configuration")
        row = current()
        created = row is None
        if row is None:
            cli = tool(args[0])
            if not cli:
                return dict(step, error="Host CLI unavailable. Register the reported stdio command in this app.")
            subprocess.run([cli, *args[1:], str(exe), "studio-mcp"], cwd=exe.parent,
                           capture_output=True, check=True, timeout=60)
            row = current()
            step["changed"] = True
        # Some Windows host CLIs write a UTF-8 path through a legacy codepage
        # and leave a non-existent command behind. Repair only the entry this
        # invocation just created. Existing or custom CineCore entries stay
        # untouched and are reported for manual review.
        if created and (not row or row.get("command") != str(exe) or row.get("args") != ["studio-mcp"]):
            if client == "codex":
                text = config.read_text(encoding="utf-8-sig")
                marker = "[mcp_servers.cinecore]"
                start = text.find(marker)
                if start < 0:
                    text = text.rstrip() + "\n\n"
                else:
                    end = text.find("\n[", start + len(marker))
                    if end < 0:
                        end = len(text)
                    text = text[:start].rstrip() + "\n"
                    text += text[end:].lstrip("\n") if end < len(text) else ""
                text = text.rstrip() + "\n\n" + marker + "\ncommand=" + json.dumps(str(exe)) + "\nargs=[\"studio-mcp\"]\n"
                config.write_text(text, encoding="utf-8")
            else:
                payload = json.loads(config.read_text(encoding="utf-8-sig"))
                key = "mcpServers"
                rows = payload.get(key)
                if not isinstance(rows, dict):
                    raise ValueError("Unexpected MCP configuration")
                rows["cinecore"] = {"command": str(exe), "args": ["studio-mcp"]}
                config.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
            row = current()
        if (not row or row.get("disabled") or row.get("enabled") is False
                or row.get("args") != ["studio-mcp"] or Path(row.get("command", "")) != exe):
            return dict(step, error="Custom, disabled or unconfirmed MCP entry. Check this app before switching.")
        return dict(step, status="ready")
    except (OSError, subprocess.SubprocessError, AttributeError, TypeError, ValueError):
        # Never copy config contents or CLI diagnostics containing personal data to the report.
        return dict(step, error="Cannot confirm the app's MCP registration. Use the tested local skill.")


def _stock_skill(root: Path, live: Path, program: str) -> bool:
    """Only recognize a complete, unedited operator package from this repository."""
    docs = ["SKILL.md", "agents/openai.yaml"]
    required = {*docs, "scripts/" + program}
    allowed = required | {"scripts/runtime-root.json", "scripts", "agents"}
    for path in [live, *live.rglob("*")]:
        if path.is_symlink() or path.resolve() != path.absolute():
            return False
        if path != live and path.relative_to(live).as_posix() not in allowed:
            return False
    if not all((live / name).is_file() for name in required):
        return False
    files = [(live / name).read_bytes().replace(b"\r\n", b"\n") for name in docs]
    prefix = "skills/cinecore-studio/"
    if files == [(root / prefix / name).read_bytes().replace(b"\r\n", b"\n") for name in docs]:
        return True
    # Pre-manifest releases are identifiable by both original documents.
    try:
        commits = subprocess.check_output(["git", "log", "--format=%H", "--", prefix], cwd=root,
                                          stderr=subprocess.DEVNULL, text=True).splitlines()
        for rev in commits:
            if all(subprocess.check_output(["git", "show", f"{rev}:{prefix}{name}"], cwd=root,
                                           stderr=subprocess.DEVNULL).replace(b"\r\n", b"\n") == data
                   for name, data in zip(docs, files)):
                return True
    except (OSError, subprocess.SubprocessError):
        pass
    return False


def _activate(root: Path, client: str, step: dict) -> None:
    """Swap the already tested skill. A failed live launch restores the previous folder."""
    staged_exe = Path(step["executable"])
    staged = staged_exe.parent.parent
    parent = _client_skills(client).absolute()
    live = parent / "cinecore-studio"
    exe = live / "scripts" / staged_exe.name
    step.update(staged=str(staged), active="preserved", status="degraded")
    try:
        parent.mkdir(parents=True, exist_ok=True)
        if (live.exists() or live.is_symlink()) and not _stock_skill(root, live, exe.name):
            step["error"] = "Personal or unrecognized skill preserved. Verified replacement staged."
            return
        if parent.stat().st_dev != staged.stat().st_dev:
            local = Path(tempfile.mkdtemp(prefix=".cinecore-stage-", dir=parent.parent)) / live.name
            shutil.copytree(staged, local)
            if any(_sha256(src) != _sha256(local / src.relative_to(staged))
                   for src in staged.rglob("*") if src.is_file()):
                raise ValueError("Host-volume package copy failed verification")
            staged = local
            step["staged"] = str(local)
        old = live.exists()
        backup = staged.parent / "previous"
        if old:
            live.rename(backup)
        try:
            staged.rename(live)
            try:
                result = subprocess.run([str(exe), "doctor"], capture_output=True, check=True, timeout=90)
                doctor = json.loads(result.stdout)
                if (not doctor["studio"]["installed_skill"]
                        or Path(doctor["runtime"]["executable"]).resolve() != venv_python(root).resolve()
                        or Path(doctor["model_cache"]) != root / ".local/models/huggingface"):
                    raise ValueError("The active skill does not use the verified runtime")
            except BaseException:
                live.rename(staged)
                raise
        except BaseException:
            if old:
                backup.rename(live)
            raise
        step.pop("staged")
        step.update(executable=str(exe), active="updated" if old else "installed", status="ready")
        if old:
            step["rollback"] = str(backup)
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, KeyError) as exc:
        step["error"] = str(exc)[:500]
        if not live.exists():
            step.update(status="failed", active="unavailable")


def _git_revision(root: Path) -> str | None:
    try:
        result = subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, capture_output=True,
                                text=True, check=True)
        return result.stdout.strip() or None
    except (OSError, subprocess.SubprocessError):
        return None


def _sha256(path: Path) -> str | None:
    try:
        digest = hashlib.sha256()
        with path.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                digest.update(chunk)
        return digest.hexdigest()
    except OSError:
        return None


def full_install(root: Path, client: str, *, skip_models: bool = False,
                 skip_f5: bool = False) -> int:
    """Run the complete local install once, retaining a machine-readable receipt.

    This is intentionally an orchestrator, not a second installer. The ordinary
    flags remain useful for recovery, while --full gives a new machine one
    deterministic path that cannot silently stop after the lightweight core.
    """
    report_path = root / "install-report.json"
    steps: list[dict] = []
    contract = _old_prompt_contract(root)
    steps.append(contract)
    if contract["status"] != "ready":
        report_path.write_text(json.dumps({
            "schema": 1,
            "full_install": True,
            "status": "FAILED",
            "steps": steps,
            "git_revision": _git_revision(root),
        }, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
        return 1
    py = venv_python(root)
    if not py.is_file():
        steps.append(_step(root, "python_venv", [sys.executable, "-m", "venv", str(root / ".studio-venv")]))
    if not py.is_file():
        report_path.write_text(json.dumps({"schema": 1, "full_install": True, "status": "FAILED", "steps": steps}, indent=2) + "\n", encoding="utf8")
        return 1

    steps.append(_step(root, "pip_bootstrap", [str(py), "-m", "pip", "install", "--upgrade", "pip", "setuptools", "wheel"]))
    steps.append(_ensure_cuda_torch(root, py))
    steps.append(_step(root, "extras", [str(py), "-m", "pip", "install", "-e", f".[{EXTRAS}]"]))
    steps.append(_step(root, "pip_check", [str(py), "-m", "pip", "check"]))
    steps.append(_torch_runtime(root, py))
    if not skip_models:
        warm = _step(root, "local_models_download", [str(py), "tools/warm_models.py", "--root", str(root),
                                                      "--model-cache", str(root / ".local/models/huggingface"),
                                                      "--out", str(root / ".local/model-warmup-report.json")])
        steps.append(warm)
        steps.append(_model_step_status(root, skipped=False) if warm["status"] == "ready" else
                      {"name": "local_models", "status": "failed", "error": "model download step failed"})
    else:
        steps.append(_model_step_status(root, skipped=True))

    build_result = _step(root, "rust_binary", [sys.executable, str(root / "tools/install.py"),
                                                "--root", str(root), "--build"])
    steps.append(build_result)
    binary = None
    if build_result["status"] == "ready":
        try:
            current = json.loads(report_path.read_text(encoding="utf-8-sig"))
            candidate = Path(current.get("binary", ""))
            if candidate.is_file():
                binary = candidate
        except (OSError, ValueError, TypeError):
            pass

    if binary:
        mcp_step = _step(root, "mcp_profile", [sys.executable, str(root / "tools/install.py"),
                                                 "--root", str(root), "--mcp-mode", "studio"])
        steps.append(mcp_step)
        staged = _fresh_skill_stage_path(root, client)
        skill_command = [str(binary), "install-skill", "--client", client, "--runtime-root", str(root),
                         "--skills-dir", str(staged)]
        skill_step = _step(root, "skill_and_mcp", skill_command)
        steps.append(skill_step)
        if "executable" in skill_step:
            steps.append(_step(root, "search_coverage_smoke", [str(py), "-I", "-X", "utf8",
                               "tests/test_studio_reel.py", skill_step["executable"], "--search"]))
            steps.append(_step(root, "scene_reuse_smoke", [str(py), "-I", "-X", "utf8",
                               "tests/test_studio_reel.py", skill_step["executable"], str(root)]))
            if not skip_models:
                steps.append(_step(root, "frame_search_smoke", [str(py), "-I", "-X", "utf8",
                                   "tests/test_studio_reel.py", skill_step["executable"], "--find"]))
                steps.append(_step(root, "narration_smoke", [str(py), "-I", "-X", "utf8",
                                   "tests/test_studio_reel.py", skill_step["executable"], "--voice"]))
        else:
            steps.append({"name": "scene_reuse_smoke", "status": "blocked", "error": "No verified skill"})
        steps.append(_step(root, "sfx_recordings", [str(py), "-I", "-X", "utf8", "workers/sfx_install.py"], optional=True))
        steps.append(_step(root, "sfx_pack", [str(binary), "build-sfx-pack", "--out-dir", str(root / ".local/sfx_pack")], optional=True))
        steps.append(_step(root, "doctor", [str(binary), "doctor"], optional=True))
        smoke = _fresh_smoke_path(root, "install-smoke-full")
        steps.append(_step(root, "plan_smoke", [str(binary), "studio-plan", "--project-dir", str(root / "examples/studio"), "--out-dir", str(smoke)]))
        steps.append(_step(root, "check_smoke", [str(binary), "studio-check", "--project-dir", str(root / "examples/studio"), "--solved", str(smoke / "solved.json")]))
        # The installed skill deliberately refuses projects inside its own
        # checkout. Keep the text-only onboarding fixture outside `root`.
        onboarding = Path(tempfile.mkdtemp(prefix="cinecore-install-smoke-"))
        script = onboarding / "script.txt"
        script.write_text("Mẹ luôn để thừa một chiếc bát.\n", encoding="utf8")
        intake = _step(root, "text_intake_smoke", [skill_step.get("executable", str(binary)), "factory-intake",
                                                  "--input", str(script), "--out", str(onboarding / "factory.json")])
        if intake["status"] == "ready":
            try:
                payload = json.loads((onboarding / "factory.json").read_text(encoding="utf8"))
                intake["mode"] = payload.get("mode", {}).get("name")
                if payload.get("status") != "READY_FOR_PLAN" or intake["mode"] != "high":
                    intake.update(status="failed", error="Expected READY_FOR_PLAN with High defaults")
            except (OSError, ValueError, TypeError) as exc:
                intake = {**intake, "status": "failed", "error": f"invalid text intake output: {exc}"}
        steps.append(intake)
    else:
        steps.append({"name": "skill_and_mcp", "status": "blocked", "error": "binary build did not complete"})

    if skip_f5:
        steps.append({"name": "f5_tts", "status": "skipped"})
    elif (root / "requirements-f5.txt").is_file():
        f5 = root / ".f5-venv"
        if not f5.exists():
            steps.append(_step(root, "f5_venv", [sys.executable, "-m", "venv", str(f5)], optional=True))
        f5py = f5 / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        if f5py.is_file():
            steps.append(_step(root, "f5_tts", [str(f5py), "-m", "pip", "install", "-r", str(root / "requirements-f5.txt")], optional=True))
        else:
            steps.append({"name": "f5_tts", "status": "unavailable", "error": "F5 venv could not be created"})
    else:
        steps.append({"name": "f5_tts", "status": "unavailable", "error": "requirements-f5.txt is absent"})

    base = {}
    if report_path.is_file():
        try:
            base = json.loads(report_path.read_text(encoding="utf-8-sig"))
        except (OSError, ValueError, TypeError):
            base = {}
    critical = {"old_prompt_contract", "python_venv", "pip_bootstrap", "extras", "torch_cuda_install", "pip_check", "torch_runtime", "mcp_profile",
                "local_models", "rust_binary", "skill_and_mcp", "plan_smoke", "check_smoke",
                "text_intake_smoke", "search_coverage_smoke", "scene_reuse_smoke", "frame_search_smoke", "narration_smoke", "sfx_recordings", "sfx_pack", "doctor"}
    critical_rows = [row for row in steps if row.get("name") in critical]
    if binary and skill_step["status"] == "ready":
        if all(row["status"] in {"ready", "ready_cpu"} for row in critical_rows):
            _activate(root, client, skill_step)
        else:
            skill_step.update(status="degraded", active="preserved", staged=str(staged / "cinecore-studio"),
                              error="Full checks incomplete. Previous host installation unchanged.")
    active = binary and skill_step.get("active") in {"updated", "installed"}
    registration = _client_mcp(client, Path(skill_step["executable"])) if active else None
    if registration:
        steps.append(registration)
        critical_rows.append(registration)
    failed = [row for row in critical_rows if row.get("status") in {"failed", "blocked"}]
    degraded = [row for row in critical_rows if row.get("status") in {"degraded", "skipped", "unavailable"}]
    install_status = "FAILED" if failed else "DEGRADED" if degraded else "FULL_READY"
    base.update({"schema": 1, "full_install": True, "status": install_status, "client": client,
                 "operator_skill": [str(_client_skills(client) / "cinecore-studio")] if active else [],
                 "client_config_changed": bool(registration and registration["changed"]),
                 "extras": EXTRAS.split(","),
                 "steps": steps, "f5_venv": str(root / ".f5-venv"),
                 "git_revision": _git_revision(root),
                 "binary_sha256": _sha256(Path(base.get("binary", ""))) if base.get("binary") else None,
                 "next": "cinecore studio-guide --project-dir PROJECT_DIR"})
    warm_report = root / ".local/model-warmup-report.json"
    if warm_report.is_file():
        try:
            base["model_warmup"] = json.loads(warm_report.read_text(encoding="utf8"))
        except (OSError, ValueError, TypeError):
            base["model_warmup"] = {"status": "unreadable"}
    report_path.write_text(json.dumps(base, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    return 0 if install_status != "FAILED" else 1


def main() -> int:
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root",type=Path,default=Path(__file__).resolve().parents[1])
    ap.add_argument("--build",action="store_true")
    ap.add_argument("--python-venv",action="store_true")
    ap.add_argument("--install-base",action="store_true")
    ap.add_argument("--full", action="store_true", help="Install and verify the complete local Studio stack")
    ap.add_argument("--client", choices=("codex", "antigravity", "claude"), default="codex")
    ap.add_argument("--skip-models", action="store_true", help="Skip model downloads during --full")
    ap.add_argument("--skip-f5", action="store_true", help="Skip the optional separate F5-TTS environment")
    ap.add_argument("--mcp-mode", choices=("plan", "studio", "all"),
                    help="Generated MCP profile. Defaults to the production studio profile.")
    ap.add_argument("--install-skill", choices=("codex", "antigravity", "claude"),
                    help="Install the standalone Studio skill for one host after the binary is built.")
    ap.add_argument("--out",type=Path)
    args=ap.parse_args(); root=args.root.resolve()
    if not (root/"Cargo.toml").is_file() or not (root/"mcp/cinecore-mcp.mjs").is_file():
        raise SystemExit(f"Not a CineCore checkout: {root}")
    if args.full:
        # A second checkout can inherit the prior app's interpreter or test
        # workspace. Verify this checkout and bind its own model directory.
        for key in ("CINECORE_HOME", "CINECORE_ROOT", "CINECORE_PYTHON", "CINECORE_WORKERS_DIR",
                    "CINECORE_MCP_MODE", "CINECORE_SFX_MANIFEST", "CINECORE_OPERATOR_SESSION"):
            os.environ.pop(key, None)
        if not os.environ.get("CINECORE_PROJECT_ROOT"):
            os.environ.pop("CINECORE_PROJECT_ROOT", None)
        return full_install(root, args.client, skip_models=args.skip_models, skip_f5=args.skip_f5)
    if args.python_venv: run(root,[sys.executable,"-m","venv",str(root/".studio-venv")])
    if args.install_base:
        py=root/(".studio-venv/Scripts/python.exe" if os.name=="nt" else ".studio-venv/bin/python")
        if not py.is_file(): raise SystemExit("Create the local venv first with --python-venv")
        run(root,[str(py),"-m","pip","install","-r","requirements.txt"])
    cargo=tool("cargo"); built=None
    if args.build:
        command, built, build_env = release_build_command(root)
        try:
            build_release(root, command, built, build_env)
        except subprocess.CalledProcessError:
            # A PATH-visible MSVC linker can still lack the SDK/LIB setup when
            # the shell was not launched from a Developer Command Prompt.
            # Retry with GNU when it is available instead of leaving a half
            # configured install that agents cannot start.
            if os.name != "nt" or "--target" in command:
                raise
            command, built, build_env = gnu_release_build_command(root)
            build_release(root, command, built, build_env)
        if not built.is_file(): raise SystemExit(f"Build completed but binary is missing: {built}")
    if built:
        binary = built
    else:
        # Reuse the binary recorded by the previous install before probing
        # conventional folders. This avoids installing a stale MSVC artifact
        # when the last successful build used the GNU target.
        recorded = None
        report_path = root / "install-report.json"
        if report_path.is_file():
            try:
                value = json.loads(report_path.read_text(encoding="utf-8-sig"))
                candidate = Path(value.get("binary", ""))
                if candidate.is_file():
                    recorded = candidate
            except (OSError, TypeError, ValueError):
                pass
        candidates = [root/("target/release/cinecore.exe" if os.name=="nt" else "target/release/cinecore")]
        if os.name == "nt":
            candidates.insert(0, root/"target/x86_64-pc-windows-gnu/release/cinecore.exe")
        binary = recorded or next((p for p in candidates if p.is_file()), candidates[-1])
    skill_paths=[]
    if args.install_skill:
        if not binary.is_file():
            raise SystemExit("Build the binary first with --build, or use the portable skill package.")
        runtime = ["--runtime-root", str(root)] if venv_python(root).is_file() else []
        result=subprocess.run([str(binary), "install-skill", "--client", args.install_skill, *runtime],
                              cwd=root, check=True, capture_output=True, encoding="utf-8")
        skill_paths.append(json.loads(result.stdout)["skill"])
    bind=root/"bin"; bind.mkdir(exist_ok=True)
    binary_rel = binary.relative_to(root).as_posix()
    if os.name=="nt":
        binary_cmd = binary_rel.replace("/", "\\")
        (bind/"cinecore.cmd").write_text(
            f'@echo off\r\nset "CINECORE_HOME=%~dp0.."\r\n"%CINECORE_HOME%\\{binary_cmd}" %*\r\n',
            encoding="utf-8",
        )
    else:
        w=bind/"cinecore"
        w.write_text('#!/usr/bin/env sh\nROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"\nexport CINECORE_HOME="$ROOT"\nexec "$ROOT/target/release/cinecore" "$@"\n',encoding="utf-8")
        w.chmod(0o755)
    config=root/"cinecore-mcp.json"
    cfg=json.loads(config.read_text(encoding="utf-8-sig")) if config.exists() else {}
    server=cfg.setdefault("mcpServers", {}).setdefault("cinecore", {
        "command":"node", "args":[str(root/"mcp/cinecore-mcp.mjs")]})
    env=server.setdefault("env", {})
    env.setdefault("CINECORE_HOME", str(root))
    # A fresh install must expose the complete Studio workflow. The old
    # checkout config could be left in the metadata-only `plan` profile, which
    # made a new agent believe source hunting was unavailable. An explicit
    # --mcp-mode still wins for intentionally offline installations.
    mode=args.mcp_mode or "studio"
    if mode not in ("plan", "studio", "all"):
        raise SystemExit("Invalid MCP profile. Choose --mcp-mode plan, studio or all.")
    env["CINECORE_MCP_MODE"]=mode
    # Pin the MCP process to the binary selected by this install. Without an
    # explicit path a checkout containing both MSVC and GNU artifacts could
    # silently launch an older binary than the one the report describes.
    env["CINECORE_BIN"]=str(binary)
    env.setdefault("CINECORE_SFX_MANIFEST", str(root / "assets/sfx/manifest.json"))
    if venv_python(root).is_file():
        cache = root / ".local/models/huggingface"
        env.update(CINECORE_PYTHON=str(venv_python(root)), HF_HOME=str(cache),
                   TRANSFORMERS_CACHE=str(cache), HF_HUB_CACHE=str(cache / "hub"))
    config.write_text(json.dumps(cfg,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    files=[root/"Cargo.lock",root/"mcp/cinecore-mcp.mjs",root/"mcp/studio.mjs"]
    report={"schema":1,"root":str(root),"os":platform.system(),"arch":platform.machine(),"metadata_only_default":mode=="plan","built":str(built) if built else None,"binary":str(binary),"rust_available":bool(cargo),"node":tool("node"),"python":sys.executable,"mcp_config":str(config),"operator_skill":skill_paths,"files_sha256":{str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in files if p.is_file()},"next":"cinecore studio-guide","network_or_models":"opt-in only"}
    report.update(mcp_profile=mode, metadata_only_default=mode=="plan", web_requires_opt_in=True)
    out=(args.out or root/"install-report.json").resolve()
    out.parent.mkdir(parents=True,exist_ok=True)
    out.write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    print(json.dumps(report)); return 0
if __name__=="__main__": raise SystemExit(main())

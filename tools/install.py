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


def main() -> int:
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root",type=Path,default=Path(__file__).resolve().parents[1])
    ap.add_argument("--build",action="store_true")
    ap.add_argument("--python-venv",action="store_true")
    ap.add_argument("--install-base",action="store_true")
    ap.add_argument("--mcp-mode", choices=("plan", "studio", "all"),
                    help="Generated MCP profile. Defaults to the production studio profile.")
    ap.add_argument("--install-skill", choices=("codex", "antigravity", "claude"),
                    help="Install the standalone Studio skill for one host after the binary is built.")
    ap.add_argument("--out",type=Path)
    args=ap.parse_args(); root=args.root.resolve()
    if not (root/"Cargo.toml").is_file() or not (root/"mcp/cinecore-mcp.mjs").is_file():
        raise SystemExit(f"Not a CineCore checkout: {root}")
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
        result=subprocess.run([str(binary), "install-skill", "--client", args.install_skill],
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
    config.write_text(json.dumps(cfg,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    files=[root/"Cargo.lock",root/"mcp/cinecore-mcp.mjs",root/"mcp/studio.mjs"]
    report={"schema":1,"root":str(root),"os":platform.system(),"arch":platform.machine(),"metadata_only_default":mode=="plan","built":str(built) if built else None,"binary":str(binary),"rust_available":bool(cargo),"node":tool("node"),"python":sys.executable,"mcp_config":str(config),"operator_skill":skill_paths,"files_sha256":{str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in files if p.is_file()},"next":"cinecore studio-guide","network_or_models":"opt-in only"}
    report.update(mcp_profile=mode, metadata_only_default=mode=="plan", web_requires_opt_in=True)
    out=(args.out or root/"install-report.json").resolve()
    out.parent.mkdir(parents=True,exist_ok=True)
    out.write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    print(json.dumps(report)); return 0
if __name__=="__main__": raise SystemExit(main())

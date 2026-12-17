"""Install a portable CineCore checkout without changing global machine settings."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path


def tool(name: str) -> str | None: return shutil.which(name)
def run(root: Path, args: list[str]) -> None: subprocess.run(args, cwd=root, check=True)

def main() -> int:
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root",type=Path,default=Path(__file__).resolve().parents[1])
    ap.add_argument("--build",action="store_true")
    ap.add_argument("--python-venv",action="store_true")
    ap.add_argument("--install-base",action="store_true")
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
        if not cargo: raise SystemExit("cargo not found. Install Rust or omit --build.")
        run(root,[cargo,"build","--locked","--release","--bin","cinecore"])
        built=root/("target/release/cinecore.exe" if os.name=="nt" else "target/release/cinecore")
        if not built.is_file(): raise SystemExit(f"Build completed but binary is missing: {built}")
    bind=root/"bin"; bind.mkdir(exist_ok=True)
    if os.name=="nt":
        (bind/"cinecore.cmd").write_text('@echo off\r\nset "CINECORE_HOME=%~dp0.."\r\n"%CINECORE_HOME%\\target\\release\\cinecore.exe" %*\r\n',encoding="utf-8")
    else:
        w=bind/"cinecore"
        w.write_text('#!/usr/bin/env sh\nROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"\nexport CINECORE_HOME="$ROOT"\nexec "$ROOT/target/release/cinecore" "$@"\n',encoding="utf-8")
        w.chmod(0o755)
    cfg={"mcpServers":{"cinecore":{"command":"node","args":[str(root/"mcp/cinecore-mcp.mjs")],"env":{"CINECORE_HOME":str(root),"CINECORE_MCP_MODE":"plan"}}}}
    config=root/"cinecore-mcp.json"; config.write_text(json.dumps(cfg,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    files=[root/"Cargo.lock",root/"mcp/cinecore-mcp.mjs",root/"mcp/studio.mjs"]
    report={"schema":1,"root":str(root),"os":platform.system(),"arch":platform.machine(),"metadata_only_default":True,"built":str(built) if built else None,"rust_available":bool(cargo),"node":tool("node"),"python":sys.executable,"mcp_config":str(config),"files_sha256":{str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in files if p.is_file()},"next":"cinecore doctor","network_or_models":"opt-in only"}
    out=(args.out or root/"install-report.json").resolve(); out.write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    print(json.dumps(report,ensure_ascii=False)); return 0
if __name__=="__main__": raise SystemExit(main())

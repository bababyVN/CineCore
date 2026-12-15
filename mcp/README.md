# `cinecore-mcp` (Zero-Dependency Stdio MCP Server)

`cinecore-mcp.mjs` exposes **CineCore 9.0** directly to any MCP-compatible LLM agent (Claude Code, Antigravity, Cursor) over standard JSON-RPC 2.0 stdio with **zero npm dependencies** (pure Node.js + `target/release/cinecore.exe`).

## Available Tools (10)
1. `cinecore_preview_overlay` — Renders a fast 3-frame `[15% | 55% | 88%]` PNG strip of any 2D overlay (`16:9` or `9:16`) and returns it inline as a base64 PNG image so the LLM can visually inspect typography, contrast, and safe zones before full export.
2. `cinecore_render_overlay` — Renders transparent WebM or H.264 MP4 overlays via Chrome CDP.
3. `cinecore_hunt` — Multi-provider zero-key discovery (`hunt-v3`).
4. `cinecore_cdp_sniff` — Pure-Rust Chrome CDP Network Interception (`cdp-sniff`).
5. `cinecore_detect_objects` — GroundingDINO zero-shot object telemetry (`detect-objects`).
6. `cinecore_track_object` — SAM2.1 subject tracking (`callout` | `spotlight` | `text_behind`).
7. `cinecore_global_search` — Daemonless Global Compounding Vault + Offline Catalog query (`global-search`).
8. `cinecore_cut` — 3-Vector Beam Search sequence solver (`cut`).
9. `cinecore_audit` — Timeline critique (`audit`) returning `audit_reel.jpg` inline.
10. `cinecore_export_capcut` — Export `16:9` / `9:16` CapCut Desktop draft with `--pro-overlays`, `--kinetic-captions`, `--theme`, `--studio-visuals`, and `--master-audio`.

## Setup Snippets

### Claude Code CLI
```powershell
claude mcp add cinecore -- node "C:\Users\Admin\.gemini\antigravity\scratch\cinecore\mcp\cinecore-mcp.mjs"
```

### Cursor / Antigravity / Claude Desktop (`mcpServers` JSON)
```json
{
  "mcpServers": {
    "cinecore": {
      "command": "node",
      "args": [
        "C:/Users/Admin/.gemini/antigravity/scratch/cinecore/mcp/cinecore-mcp.mjs"
      ],
      "env": {
        "HF_HOME": "F:\\AME_models\\hf"
      }
    }
  }
}
```

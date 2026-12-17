# `cinecore-mcp` (Zero-Dependency Stdio MCP Server)

`cinecore-mcp.mjs` exposes **CineCore v0.8.2** directly to any MCP-compatible LLM agent (Claude Code, Antigravity, Cursor) over standard JSON-RPC 2.0 stdio with **zero npm dependencies** (pure Node.js + `target/release/cinecore.exe`).

## Available Tools (20)
1. `cinecore_preview_overlay` — Renders a fast 3-frame `[15% | 55% | 88%]` PNG strip of any 2D overlay (`16:9` or `9:16`) and returns it inline as a base64 PNG image so the LLM can visually inspect typography, contrast, and safe zones before full export.
2. `cinecore_render_overlay` — Renders transparent WebM or H.264 MP4 overlays via Chrome CDP.
3. `cinecore_hunt` — Multi-provider zero-key discovery (`hunt-v3`).
4. `cinecore_cdp_sniff` — Pure-Rust Chrome CDP Network Interception (`cdp-sniff`).
5. `cinecore_detect_objects` — GroundingDINO zero-shot object telemetry (`detect-objects`).
6. `cinecore_track_object` — SAM2.1 subject tracking (`callout` | `spotlight` | `text_behind`).
7. `cinecore_global_search` — Daemonless Global Compounding Vault + Offline Catalog query (`global-search`).
8. `cinecore_cut` — 3-Vector Beam Search sequence solver (`cut`).
9. `cinecore_audit` — Timeline critique (`audit`) returning `audit_reel.jpg` inline.
10. `cinecore_export_capcut` — Export `16:9` / `9:16` CapCut Desktop draft with `--pro-overlays`, `--kinetic-captions`, `--theme`, `--master-look`, `--studio-visuals`, and `--master-audio`.
11. `cinecore_video_read` — 2-stage video+audio inspection (`overview` <=420s or `zoom` <=5s at 8–15fps) returning inline contact sheet(s) + Rhythm & Audio X-Ray PNG + transcript summary, or `±250ms` cut refinement (`refine_ms`).
12. `cinecore_extract_web` — Extract clean article markdown + captioned documentary images from a URL or local HTML into a JSON index for `hunt-v3`.
13. `cinecore_rerank_sheets` — Render Top-5 diverse candidate contact sheets (`rerank_batch_0*.jpg`) for Hook/Hero/weak beats and return up to 3 sheets inline for LLM/director selection.
14. `cinecore_extract_style_dna` — Extract pacing curves, shot-size ratios, and warmth look from any reference video into `style_dna.json` (0 AI tokens).
15. `cinecore_seed_faces` — Auto-seed clean reference portraits into `reference_faces/` via Wikipedia, Wikimedia Commons, and optional TMDB.
16. `cinecore_export_xml` — Export `SolvedTimeline` to DaVinci Resolve / Adobe Premiere Pro FCP7 XML (`timeline.xml`) and OpenTimelineIO (`timeline.otio`).
17. `cinecore_produce` — 1-Command Pro Production Pipeline (`init` -> `polish-script` -> `seed-faces` -> `hunt-v3` -> `vault-ingest` -> `cut` -> targeted `watch-critic` -> CapCut + XML/OTIO export).
18. `cinecore_cutout_png` — Segment a subject photo into a clean transparent RGBA PNG sticker cutout (`cutout-png`) via GroundingDINO + SAM2.1.

19. `cinecore_edit_plan` — Check script or selection metadata.
20. `cinecore_agent_folder` — Write a new [agent folder](../docs/EDITORIAL_DESIGN.vi.md) and return a short queue.

MCP defaults to local AI. It strips inherited OpenAI and Gemini API keys from child processes and selects the local production backend. Setting CINECORE_ALLOW_CLOUD_AI=1 on the server explicitly disables this guard. External agents, provider requests and standalone CLI processes have separate usage.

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

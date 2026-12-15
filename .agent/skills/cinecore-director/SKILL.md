---
name: cinecore-director
description: CineCore v9.0 Studio Source Engine workflow in native Rust + GPU Workers + 13-Tool MCP (Smart Hunt & Face Gate, Natural scdet <=16s + Auto Story Index, Top-5 Diverse Rerank + Cut-on-Action Refine, Pro 2D Overlays & Kinetic Captions, Real SFX/Foley, Watch-Critic OpenAI/Gemini/Ollama, and 16:9 / 9:16 CapCut Desktop Export).
---

# CineCore v9.0 Studio Source Engine

Kiến trúc modular 9 Rust crates + Python GPU workers (`workers/analyze/`, `workers/rerank_candidates.py`, `workers/video_read.py`, `workers/watch_critic.py`) + Zero-dependency MCP Server (`mcp/cinecore-mcp.mjs`, 13 tools).

## Stage 1 — Smart Discovery (`extract-web` & `hunt-v3`)
- Hỗ trợ `--article-url` / `--article-index` từ `extract-web`, YouTube smart chapter/transcript/heatmap seek (`smart_seek`), và xác minh khuôn mặt + niên đại (`face_verify` `--era`).
```powershell
.\target\release\cinecore.exe extract-web --url "https://..." --out projects\demo\article.json
.\target\release\cinecore.exe hunt-v3 --blueprint projects\demo\blueprint.json --article-index projects\demo\article.json --materialize --manifest projects\demo\sources.json --media-dir projects\demo\hunted_media --out-index projects\demo\hunt.json
```

## Stage 2 — Auto-Enriched Vault (`vault-ingest`)
- `shot_slicer` giữ nguyên cú máy `scdet` tự nhiên đến 16s, tự chạy `enrich_missing_scene_cards_gpu` + `graph::populate_story_embeddings`.
```powershell
.\target\release\cinecore.exe vault-ingest --manifest projects\demo\sources.json --vault-dir projects\demo\vault
.\target\release\cinecore.exe understand --vault projects\demo\vault\vault.json --out-bible projects\demo\story_bible.json
```

## Stage 3 — 3-Vector Solver, Top-5 Visual Rerank & Cut-on-Action (`cut`)
- Tùy chọn `--rerank none|ollama|gemini|openai`, `--auto-pace` (bám `audiomap.json` downbeats), `--refine-cuts` (`±160ms` onset/motion snap).
```powershell
.\target\release\cinecore.exe cut --blueprint projects\demo\blueprint.json --vault projects\demo\vault\vault.json --plugin top15_docu --rerank none --auto-pace --refine-cuts --out projects\demo\solved.json
```

## Stage 4 — Pro 2D Overlays (`gfx`), Watch-Critic & CapCut Export (`16:9` / `9:16`)
- Xem trước 3-frame strip bằng `--preview-strip --preview-only` hoặc MCP `cinecore_preview_overlay`.
- Duyệt video 2 tầng bằng MCP `cinecore_video_read` hoặc `watch-critic --backend openai|gemini|ollama|auto`.
- Xuất CapCut Desktop kèm `--pro-overlays`, `--kinetic-captions` (`V6_KineticCaptions`), `--master-look` (`cinematic_warm`/`investigative_cold`/`tribute_film`/`neutral`), real Pixabay SFX, `--separate-quote-stems`, `--master-audio`, `--studio-visuals`.
```powershell
.\target\release\cinecore.exe export --solved projects\demo\solved.json --vault projects\demo\vault\vault.json --plugin top15_docu --out-dir projects\demo\export --gfx-plan projects\demo\gfx_plan.json --aspect 16:9 --theme auto --pro-overlays --master-look cinematic_warm --separate-quote-stems --master-audio --studio-visuals --register-in-capcut
```

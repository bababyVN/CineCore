---
name: cinecore-director
description: CineCore v0.8.2 Studio Source Engine workflow in native Rust + GPU Workers + 18-Tool MCP (F5-TTS 4-Mood Humanize & Whisper Hook QC, Auto-SAM2 Cutout PNG, HTTP 206 sidx Sniper, 1-Command produce + auto-BGM + auto-rerank, Script Polish, Hook A/B Tournament, Style DNA Extractor, Auto Face Seeder, Natural scdet <=16s + int8 Disk GlobalVault, Top-5 Diverse Rerank + Cut-on-Action Refine, 4-Stem BGM + Real SFX, Watch-Critic OpenAI/Gemini/Ollama + Dropoff Audit, and CapCut + Resolve XML/OTIO Export).
---

# CineCore v0.8.2 Studio Source Engine

Kiến trúc modular 9 Rust crates + Python workers (`workers/analyze/`, `voice_f5.py` + `voice_humanize.py`, `sam2_cutout.py`, `media_range.py`, `style_dna.py`, `hook_tournament.py`, `face_seed.py`, `music_index.py`, `music_stems.py`, `rerank_candidates.py`, `video_read.py`, `watch_critic.py`) + Zero-dependency MCP Server (`mcp/cinecore-mcp.mjs`, 18 tools).

## Luồng Nhanh 1 Lệnh (`produce` / Studio Wizard UI / MCP `cinecore_produce`)
```powershell
.\target\release\cinecore.exe produce --project-dir projects\demo --title "<Tiêu đề>" --voice voice.mp3 --auto-hunt --seed-faces --arrange-bgm-stems --export-xml --master-look cinematic_warm
```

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

## Stage 4 — Pro 2D Overlays (`gfx`), Hook A/B, Watch-Critic & CapCut + Resolve XML/OTIO Export
- Xem trước 3-frame strip bằng `--preview-strip --preview-only` hoặc MCP `cinecore_preview_overlay`; chạy `hook-tournament` và `polish-script` trước `cut` nếu muốn chốt 30s Hook.
- Duyệt video 2 tầng bằng MCP `cinecore_video_read` hoặc `watch-critic --backend openai|gemini|ollama|auto` (kèm Cognitive Drop-off Zones trong `audit`).
- Xuất CapCut Desktop kèm `--pro-overlays`, `--kinetic-captions`, `--master-look`, `--arrange-bgm-stems`, `--export-xml` (`timeline.xml` cho DaVinci Resolve/Premiere & `timeline.otio`), real Pixabay SFX, `--separate-quote-stems`, `--master-audio`, `--studio-visuals`.
```powershell
.\target\release\cinecore.exe export --solved projects\demo\solved.json --vault projects\demo\vault\vault.json --plugin top15_docu --out-dir projects\demo\export --gfx-plan projects\demo\gfx_plan.json --aspect 16:9 --theme auto --pro-overlays --master-look cinematic_warm --arrange-bgm-stems --export-xml --separate-quote-stems --master-audio --studio-visuals --register-in-capcut
```

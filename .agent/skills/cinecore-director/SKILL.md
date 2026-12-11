---
name: cinecore-director
description: CineCore 3.0 Studio Source Engine workflow in native Rust (Mắt Thần v3 Zero-Key Web/Entity Discovery, Film Story Bible + 2fps Slicing, Pro Sound Design & Prosody Cut, Motion GFX, Critic-Refiner Self-Audit Loop, and 13-Track CapCut Desktop Export).
---

# CineCore 3.0 Studio Source Engine (Native Rust + RTX GPU Leaf)

Kiến trúc **Source Engine** gồm 8 Rust crates (`cinecore-ir`, `cinecore-vault`, `cinecore-hunter`, `cinecore-audio`, `cinecore-gfx`, `cinecore-critic`, `cinecore-solver`, `cinecore-export`, `cinecore-cli`) + leaf GPU Python (`workers/deep_analyze.py`) + Style Plugins (`plugins/`).

---

## Stage 1 — Mắt Thần v3: Săn nguồn Web & Thực thể (100% Zero-Key, API Key Optional)
- Quét song song **8 nguồn Zero-Key** (`Wikipedia`, `Wikimedia Commons`, `Openverse`, `TVMaze`, `Internet Archive`, `DuckDuckGo Lite + Article Sniffer`, `Bing News RSS + Article Sniffer`, `YouTube Meta`) + tự mở khóa **5 nguồn Turbo** (`TMDB_API_KEY`, `PEXELS_API_KEY`, `BRAVE_API_KEY`, `SEARXNG_URL`, `YOUTUBE_API_KEY`) nếu có trong `.env`.
- Tự chặn kho watermark (`Getty`, `Shutterstock`, `Alamy`, `iStock`, ...) và kiểm định kích thước/magic bytes trước khi nạp `manifest.json`.
```powershell
.\target\release\cinecore.exe hunt-v3 --query "Christian Bale The Machinist" --scope "char_01" --phase "now" --out-index hunt_index.json --materialize --manifest sources.json --media-dir hunted_media
.\target\release\cinecore.exe hunt-v3 --blueprint blueprint.json --solved solved.json --siglip-threshold 0.088 --out-index refill_index.json --materialize --manifest sources.json
.\target\release\cinecore.exe sniff-url --url "https://..." --scope "char_01" --phase "now" --out sniff_index.json --manifest sources.json
```

---

## Stage 2 — Vault Ingest, Story Bible & 2fps Peak Slicing
```powershell
.\target\release\cinecore.exe vault-ingest --manifest sources.json --vault-dir vault --no-whisper
.\target\release\cinecore.exe index-film --vault vault\vault.json --out-bible story_bible.json --sheets-dir scene_sheets --film-title "<Title>"
.\target\release\cinecore.exe enrich-bible --bible story_bible.json --vault vault\vault.json --enrichment bible_enrichment.json
.\target\release\cinecore.exe dense-slice --bible story_bible.json --vault vault\vault.json --scene-id scene_004 --cue "climax action" --max-clips 6
```

---

## Stage 3 — Prosody Cut + Style Plugin Beam Search
Phân tích khoảng thở/đỉnh nhấn giọng nói và căn điểm cắt khít nhịp thở (bảo toàn 0ms gap):
```powershell
.\target\release\cinecore.exe analyze-prosody --voice voice.wav --out prosody_profile.json --blueprint blueprint.json --out-blueprint blueprint_snapped.json
.\target\release\cinecore.exe solve --blueprint blueprint_snapped.json --vault vault\vault.json --plugin top15_docu --out solved.json
```

---

## Stage 4 — 1-Command Studio Finishing (`polish-v3`)
Chạy khép kín 5 công đoạn: **Prosody Analysis → Pro Sound Design (`A1..A5`, Music Drops, Risers, Booms, Shutters) → Motion Graphics (`THEN|NOW Split-Screen`, `Newspaper Evidence Card`, `Kinetic Callouts`, `Punch-In`) → Critic-Refiner Self-Audit (`critique_report.md`) → Xuất CapCut Desktop 13 Track (`V1..V5`, `T1..T3`, `A1..A5`)**:
```powershell
.\target\release\cinecore.exe polish-v3 --solved solved.json --vault vault\vault.json --plugin top15_docu --hunt-index hunt_index.json --out-dir polish_out --draft-name My_Video_v3 --register-in-capcut
```
Hoặc gọi rời từng bước: `build-sfx-pack`, `design-audio`, `design-gfx --render`, `critique --auto-refine`, `export-capcut --sound-plan ... --gfx-plan ... --strict`.

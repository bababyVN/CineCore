---
name: cinecore-director
description: Hybrid Antigravity LLM/VLM + Rust CineCore 2.0 Narrative Video Engine workflow (Film Story Bible, 2fps On-Demand Action Slicing, Scene-Locked Macro-to-Micro Editing, Style Plugins, and 0-MB Virtual Web Media).
---

# CineCore 2.0 Hybrid Director Workflow (Antigravity + Native Rust Engine)

Nguyên tắc cốt lõi: **Hiểu trọn cốt truyện trước, cắt ghép theo ngữ pháp điện ảnh sau.** Chỉ tiêu tốn quota Antigravity LLM/VLM ở 2 điểm đòn bẩy cao nhất (đặt tên nhân vật & tóm tắt cốt truyện trên `story_bible.json` + duyệt `vlm_sheets`), toàn bộ băm video, SigLIP2, Whisper cache, phân cụm nhân vật, chia Scene, 2fps slicing, Beam Search và xuất CapCut chạy 100% cục bộ bằng **Rust** + RTX GPU.

---

## Stage 1 — Film Story Bible & Cast Clustering (Hiểu phim như biên tập viên thật)
1. Nạp nguồn vào kho (dùng `--no-whisper` nếu chỉ mới lấy hình ảnh vật lý):
   ```powershell
   .\target\release\cinecore.exe vault-ingest --manifest sources.json --vault-dir vault --no-whisper
   ```
2. Xây dựng **Hierarchical Film Story Bible** bằng Rust (tự nạp `.srt` phim gốc hoặc chạy Whisper GPU 1 lần lưu vĩnh viễn vào `story_cache/`, phân cụm nhân vật `CHAR_01..CHAR_12`, chia Scene cốt truyện và xuất storyboard sheets):
   ```powershell
   .\target\release\cinecore.exe index-film --vault vault\vault.json --out-bible story_bible.json --sheets-dir scene_sheets --film-title "<Title>"
   ```
3. Antigravity VLM xem `scene_sheets\character_cast_sheet.jpg` và `scene_sheets\scene_sheet_XX.jpg` (tốn vài ảnh cho cả bộ phim) → xuất `bible_enrichment.json` (gán tên thật cho từng nhân vật + tóm tắt bối cảnh/cảm xúc từng scene), rồi nạp lại vào engine:
   ```powershell
   .\target\release\cinecore.exe enrich-bible --bible story_bible.json --vault vault\vault.json --enrichment bible_enrichment.json
   ```

---

## Stage 2 — On-Demand 2fps Action Slicing & 0-MB Virtual Web Media
1. **Zoom 2fps (chỉ bung 2 khung hình/giây ở những cảnh hành động/bắt cóc/cao trào đã chọn trong Story Bible):**
   ```powershell
   .\target\release\cinecore.exe dense-slice --bible story_bible.json --vault vault\vault.json --scene-id scene_004 --cue "violent street ambush black hood bag kidnapping van" --max-clips 6
   ```
2. **Mắt Thần Web 0-MB (`virtual-search` -> `virtual-materialize`):** Đọc metadata/transcript công khai trước khi tải, chỉ cắt tải đúng lát 5–14s đã chọn vào `global_cache`:
   ```powershell
   .\target\release\cinecore.exe virtual-search --query "Southeast Asia cyber fraud" --out virtual_index.json
   .\target\release\cinecore.exe virtual-materialize --index virtual_index.json --picks materialize_picks.json --manifest sources.json --media-dir hunted_media
   ```

---

## Stage 3 — Macro-to-Micro Blueprint + Style Plugin Solve
Xem các Style Plugin sẵn có (`phephim_recap`, `tstudio_tribute`, `top15_docu`, `investigative_news`):
```powershell
.\target\release\cinecore.exe list-plugins
```
1. Trong `blueprint.json`, khóa từng nhóm beat vào đúng scene cốt truyện (`required_scene_id` / `preferred_scene_ids`) và tuyến nhân vật (`required_characters`).
2. Dùng `tier: "quote"` ở những nhịp cần giữ nguyên âm thanh thoại phim gốc (`quote_volume = 0.95`, BGM tự ducking).
3. Giải chuỗi với Style Plugin:
   ```powershell
   .\target\release\cinecore.exe solve --blueprint blueprint.json --vault vault\vault.json --plugin phephim_recap --out solved.json
   ```

---

## Stage 4 — VLM Audit & Strict CapCut Desktop Export
```powershell
.\target\release\cinecore.exe render-vlm-sheets --solved solved.json --vault vault\vault.json --out-dir vlm_sheets --rows-per-sheet 8 --only-priority
.\target\release\cinecore.exe apply-director-lock --solved solved.json --vault vault\vault.json --lock-json director_lock.json
.\target\release\cinecore.exe validate --solved solved.json --vault vault\vault.json --strict
.\target\release\cinecore.exe export-capcut --solved solved.json --vault vault\vault.json --plugin phephim_recap --draft-name My_Final_Video --register-in-capcut --strict
```

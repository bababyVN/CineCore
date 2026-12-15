# Kiến trúc CineCore v0.8.1

Xem [cách cài đặt và chạy ví dụ](README.md), [lệnh và tùy chọn](docs/CLI.md), [quy trình đạo diễn](.agent/skills/cinecore-director/SKILL.md) và [phạm vi nghiệm thu](docs/ACCEPTANCE.md).

## Thành phần mới của v0.8.1

| Dữ liệu vào | Xử lý | Kết quả cần kiểm tra |
| --- | --- | --- |
| Văn bản, SRT, giọng tham chiếu | `voice-f5` gọi môi trường Python độc lập | WAV 24 kHz và SRT theo câu |
| Từ khóa, phụ đề web | `workers/source_windows.py` và `media_range.py` kiểm tra mốc thời gian và phản hồi HTTP 206 | Cửa sổ, byte đã đọc, `visual_verified` |
| Ảnh tham chiếu | `model_setup.py` kiểm tra bộ ONNX, `face_verify.py` so khớp từng giai đoạn | Kết quả chấp nhận hoặc loại ứng viên |
| Nhạc cục bộ | `music_index.py`, `cinecore-ir/src/music.rs` và `pacing.rs` | `music_vault.json`, `audiomap.json` và các điểm ngắt |
| Phim, phụ đề, bản đồ nhạc | `dialogue-montage` tạo `TimelineMode::DialogueMontage` | Blueprint, vault và timeline đã chọn cảnh |
| Timeline và cảnh HTML | `cinecore-gfx/src/batch.rs` nạp mẫu, kiểm tra thời gian và tạo video | `rendered_gfx_plan.json`, V5 và phụ đề T3 |
| Draft 13 track | `draft_preview.py` trộn PCM và `draft_layers.py` ghép lớp hình | MP4 để duyệt, không thay đổi tệp gốc |
| MP4 và bản chép lời | `video-read`, MCP `cinecore_video_read` và `watch-critic --targeted` | Ảnh tổng quan, biểu đồ âm thanh và đề xuất chỉnh sửa |

Đơn vị thời gian trong blueprint và tệp cảnh là mili giây. Draft CapCut lưu micro giây. Số khung hình của một shot lấy từ hiệu hai mốc đã làm tròn trên cùng đồng hồ, tránh sai lệch tích lũy. Mỗi lần cập nhật danh mục dự án đều kiểm tra lại bản ghi hiện hành.

## 1. Triết lý Cốt lõi: "Brain + Eyes + Hands"

CineCore giải quyết bài toán dựng video chuyên nghiệp (Phim tài liệu, Review/Recap phim, Tin tức điều tra, Tribute) bằng cách tách bạch rõ vai trò giữa **LLM (Brain)** và **Rust Engine + GPU Worker (Eyes & Hands)**:

- **LLM = Não (Director / Editor)**:
  - Đọc kịch bản / SRT, lập kế hoạch từng beat (`DirectorBlueprint` / `StoryNode`), gắn ý đồ đạo diễn (`DirectorIntent`), góc tìm kiếm (`visual_cue`, `search_queries`), khóa chủ thể (`required_scope`, `required_source_id`), chọn beat làm đồ họa (`channel: "gfx"`).
  - Sau khi Rust lọc thô bằng toán học/vector, LLM **trực tiếp nhìn lưới ảnh tiếp xúc (Contact Sheets)** + **ngữ cảnh chữ 3 lớp (`edit-pack`)** để chọn hoặc ghi đè shot tối ưu bằng tư duy kể chuyện (`lock.json`) và loại bỏ vĩnh viễn clip rác (`reject_atoms`).
- **Rust Workspace = Mắt & Tay chân (Deterministic Execution Engine)**:
  - **Mắt (`cinecore-hunter`, `cinecore-vault`, `workers/deep_analyze.py`)**: Quét đa nguồn Internet không cần API key (kể cả mixkit video, Wikipedia/Wikimedia, Archive.org, NASA, DDG Lite/Bing News RSS + sniffer HTML, YouTube storyboard 0-MB & sniper), cắt shot theo cú máy (`scdet`), nghe thoại Whisper, trích xuất embedding SigLIP2 + 5D SceneCard, và dựng **Unified Temporal Context Graph** (đồ thị ngữ cảnh hợp nhất cho cả phim dài lẫn media Internet).
  - **Tay chân (`cinecore-solver`, `cinecore-audio`, `cinecore-gfx`, `cinecore-critic`, `cinecore-export`)**: Giải chuỗi shot toàn cục bằng Beam Search 3-Vector, phân tích nhịp thở giọng đọc, thiết kế SFX + multi-mood BGM + J-cut, render HTML5/SVG 1080p qua Chrome CDP, tự kiểm định trung thực và xuất project **13-track CapCut Desktop 9.x**.

```mermaid
flowchart TD
    A["Input: Voice MP3/WAV + Script SRT / URLs / Phim Local"] --> B["Tang 1: init + voice (SRT Parser & Prosody Snap)"]
    B --> C["Tang 2: hunt / hunt-v3 / scout-video (Multi-Provider + Web Sniffer + Cookie Sniper)"]
    C --> D["sources.json (SourceManifest)"]
    D --> E["Tang 3a: vault-ingest (FFmpeg scdet + OpenCV Physics + Whisper + SigLIP2 GPU)"]
    E --> F["Tang 3b: understand (Story Bible: FilmScene + Cast + VideoDigest)"]
    F --> G["Tang 3c: graph-index (EventArc + prev/next + temporal_embedding + story_embedding)"]
    G --> H["Tang 4a: cut Stage-1 (3-Vector Beam Search Solver)"]
    H --> I["Tang 4b: edit-pack (Contact Sheet + 3-Layer Context Brief)"]
    I --> J["LLM Director Visual QC -> lock.json (picks + reject_atoms)"]
    J --> K["Tang 4c: cut --lock (+ Lazy Sniper download)"]
    K --> L["Tang 5: design-audio + gfx (Chrome CDP HTML5/SVG 1080p)"]
    L --> M["Tang 6: audit / critique (4-Axis Critic + audit_reel.jpg)"]
    M -->|"Score thap / thieu video"| C
    M -->|"Dat chuan"| N["Tang 7: export (13-Track CapCut Project + root_meta_info.json)"]
```

---

## 2. Bản đồ Workspace (9 Rust Crates + GPU Worker + Plugins)

| Thành phần | Đường dẫn chính | Trách nhiệm cốt lõi |
|---|---|---|
| **IR & Blueprint** | `crates/cinecore-ir/src/{lib.rs, planner.rs}` | Định nghĩa cấu trúc dữ liệu chia sẻ (`DirectorBlueprint`, `StoryNode` kèm `VisualStrategy`, `visual_mood`, `pre_pause_ms`/`post_pause_ms`, `SolvedNode` kèm `SpeedProfile` & `best_in_offset_ms`, `MediaAtom` kèm telemetry `cam_vec`/`eye_start`/`eye_end`/`gaze_dir`/`action_curve`, `CartridgeSpec` kèm Content ID & `enable_macro_pacing`) và trình biên dịch SRT đa ngôn ngữ. |
| **Hunter & Sniper** | `crates/cinecore-hunter/src/{lib.rs, providers.rs, entities.rs, firewall.rs, sniffer.rs, sniper.rs, net.rs, ram_probe.rs, cdp_sniffer.rs}` | Stealth UA sạch + polite domain jitter + persistent `cookie_jar.json` + cache 14 ngày `url_cache.json`, Chrome CDP Network Interception thuần Rust (`cdp-sniff`, nhận diện URL chữ ký ngắn hạn `ephemeral`), `SearXNG` local (`docker-compose.searxng.yml`), Pool-then-Bind `origin_packs`, `HostPermit` (2 conn/host) + `CircuitBreaker` (300s), In-RAM Zero-SSD Probe (`probe-ram`), và Sniper `avc1` + `--force-keyframes-at-cuts`. |
| **Vault & Context Graph** | `crates/cinecore-vault/src/{lib.rs, story_bible.rs, graph.rs, dense_2fps.rs, virtual_media.rs, inventory.rs, global_vault.rs}` | FFmpeg `scdet` tách cảnh, `enrich-vault` (optical flow, acoustic tags, word timestamps, VLM OCR), `detect-objects` (`DetectedObject` Tier 1 vào `context_text`), 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), `vault_inventory.md` (`inventory`), và Global Compounding Vault + Offline Catalog không daemon (`global-sync`, `global-search`, `catalog-import` `<20ms`). |
| **3-Vector Solver** | `crates/cinecore-solver/src/lib.rs` | Chấm điểm kết hợp `v_visual + v_temporal + v_story`, Pool-then-Bind `PackFit` (`+1.5`) & `ObjectMatch` (`+3.0 max`), Eye-Trace & Directional Match Cut continuity, `compute_cut_on_action_offset_ms`, `macro_pacing_target_ms`, tự gán `SpeedProfile`, tách bạch `VisualStrategy`, phạt `has_burned_subs`/`has_streamer_pip`, và Beam Search với `content_id_penalty`. |
| **Pro Audio Engine** | `crates/cinecore-audio/src/{lib.rs, planner.rs, prosody.rs, sfx_pack.rs, stem.rs, master.rs, beats.rs, foley.rs}` | Phân tích prosody + khoảng thở, nhận diện phách mạnh nhạc nền thuần Rust (`detect_bgm_downbeats` & snap ±180ms), tổng hợp & ghép 8 âm thanh hiện trường Diegetic Foley (`foley.rs`), tách stem thoại `Quote`, tách room-tone (`extract_room_tone_wav`) và Dynamic EQ 3 băng tần (`-16 LUFS`). |
| **HTML5/WebGL GFX** | `crates/cinecore-gfx/src/{batch.rs, html_renderer.rs, templates.rs, planner.rs, renderer.rs, keyframes.rs, saliency.rs}` | Render 1080p MP4/WebM qua Chrome CDP với `WordEvent` sync + 11 template: 7 template đồ họa gốc + `parallax_25d`, `archival_frame`, `split_diptych`, và `tracked_callout` (WebM nền trong suốt bám hộp bao SAM2.1). |
| **Honest Critic & Patches** | `crates/cinecore-critic/src/{lib.rs, patches.rs}` | Kiểm định 4 trục, phạt Hard-Sub, Streamer PiP, Content ID vượt ngưỡng, anti-slideshow guardrails, và bộ thực thi patch có cấu trúc `apply_critic_patches` (`InsertBreather`, `AdjustPause`, `RejectAndReswap`, `ShiftGfxCue`, `SetVisualStrategy`). |
| **CapCut Exporter** | `crates/cinecore-export/src/lib.rs` | Xuất dự án **13 track** chuẩn CapCut Desktop 9.x kèm opt-in SAM2.1 (`spotlight`/`text_behind` trên `V1`, `tracked_callout` WebM trên `V5_MotionGfxOverlay`), CapCut `curve_speed` Speed Ramp, điểm vào `best_in_offset_ms`, `FoleyCue` không chồng lấn trên `A3`, auto `--studio-visuals`, cắt `A1` + room-tone `A5`, `--separate-quote-stems`, `--master-audio`, và `root_meta_info.json`. |
| **CLI & Director UI** | `crates/cinecore-cli/src/{main.rs, commands/*.rs, studio_ui.rs}` | Hợp nhất pipeline gồm `cdp-sniff`, `probe-ram`, `enrich-vault`, `detect-objects`, `track-object`, `inventory`, `global-sync`, `global-search`, `catalog-import`, `preview-render`, `apply-patches`, `watch-critic`, và `export`. |
| **GPU & CV Workers** | `workers/{analyze/*.py, sam2_track.py, deep_analyze.py, depth_parallax.py, color_match.py, watch_critic.py}` | `sam2_track.py` (`GroundingDINO-tiny` + torchvision-free `facebook/sam2.1-hiera-tiny`), `deep_analyze.py` (`faster-whisper`, SigLIP2, HOG+profile ShotSize, Eye-Trace + `cam_vec` + `action_curve`, Hard-Sub/PiP), `depth_parallax.py`, `color_match.py`, và `watch_critic.py`. |
| **Plugins & Cartridges** | `plugins/*/plugin.toml`, `cartridges/*.toml` | Cấu hình luật biên tập theo thể loại: `top15_docu`, `phephim_recap`, `investigative_news`, `tstudio_tribute` (`min_clip_ms`, `max_clip_ms`, trọng số `semantic_weight`, `chronological_weight`, `grain_opacity`, `bgm_volume`, v.v.). |

---

## 3. Data Model & Schemas Cốt lõi (`cinecore-ir`)

### 3.1 `DirectorBlueprint` & `StoryNode` (`blueprint.json`)

Mỗi dòng kịch bản / nhịp dựng là một `StoryNode` liên tục theo trục thời gian (`start_ms` đến `end_ms` không có khoảng hở):

- **Nhịp & Nội dung**: `id`, `start_ms`, `end_ms`, `narration`, `visual_cue` (nếu rỗng, `effective_cue()` tự dùng `narration`), `search_queries` (danh sách query riêng cho từng beat do LLM gợi ý).
- **Phân tầng & Ràng buộc**:
  - `tier`: `hero` (cảnh đắt/chốt), `quote` (giữ âm gốc thoại phim/phỏng vấn), `broll` (cảnh minh họa, tắt tiếng gốc).
  - `media_mode`: `film` (chỉ video), `photo` (chỉ ảnh), `interview` (chỉ phỏng vấn), `auto` (cả video lẫn ảnh, Solver tự ưu tiên video động).
  - `mood`: `reflective`, `nostalgic`, `tense`, `action`, `warm`, `neutral`, `funny`, `curious`, `sad`, `upbeat`.
  - `intent`: `standard_broll`, `hook_curiosity`, `comedy_punchline`, `upbeat_fun`, `emotional_breathe`, `dramatic_action`, `explainer_story`.
  - `channel`: `"main"` hoặc `"gfx"` (đánh dấu beat dùng đồ họa HTML5/SVG).
- **Khóa ngữ cảnh cứng & mềm**:
  - `required_source_id`: ép chỉ lấy từ 1 nguồn video/phim cụ thể (áp dụng cho `BeatTier::Hero`).
  - `required_scope`: ép atom phải có tag tương ứng trong `atom.tags` (ví dụ: tên nhân vật, tên tựa game, giai đoạn — **bắt buộc đảm bảo `vault` có đủ atom mang tag đó**).
  - `required_phase`: `"then"` / `"now"` / `"interview"`.
  - `required_scene_id` / `preferred_scene_ids` / `required_characters` / `visual_block_id` / `narrative_arc`.
  - `pinned_atom_id`: khóa cứng 1 `atom_id` duy nhất (điểm cộng `1000.0`, thường nạp từ `lock.json`).
- **Âm thanh cấp độ Node**: `j_cut_ms` (đưa tiếng clip kế tiếp vào sớm trước cut), `comedy_silence_ms`, `bgm_path` & `bgm_by_mood` (ở cấp `DirectorBlueprint` — **đặt rỗng nếu voice input đã trộn sẵn nhạc nền**).

### 3.2 `SourceManifest` (`sources.json`)

```json
{
  "topic": "Chủ đề tổng của dự án — dùng trực tiếp cho SigLIP2 Topic Gate",
  "sources": [
    {
      "id": "yt_aoe1_orig_a_w1",
      "title": "Age of Empires 1997 gameplay",
      "path": "projects\\aoe\\hunted_media\\videos\\yt_aoe1_orig_a_w1.mp4",
      "phase": "then",
      "tags": ["youtube", "video", "aoe1"],
      "context_text": "Classic 1997 Age of Empires gameplay Stone Age Bronze Age",
      "source_url": "https://www.youtube.com/watch?v=..."
    }
  ]
}
```
> **Quan trọng**: Trường `"topic"` ở đầu `sources.json` được `workers/deep_analyze.py` truyền vào `apply_semantic_topic_gate` để lọc ảnh web lạc đề. Khi chạy nhiều lệnh `hunt-v3` nối tiếp, phải kiểm tra `"topic"` phản ánh đúng chủ đề tổng (không để câu truy vấn đơn lẻ làm lệch bộ lọc).

### 3.3 `VaultStore` & `MediaAtom` (`vault/vault.json`)

Mỗi đoạn cắt cảnh (`scdet`) hoặc mỗi ảnh tải về là một `MediaAtom` chứa 4 nhóm thông tin:
1. **Định danh & Vật lý**: `atom_id`, `source_id`, `source_title`, `uri`, `kind` (`"video"` | `"photo"`), `phase`, `start_ms`, `end_ms`, `width`, `height`, `luma`, `motion_energy`, `shot_size` (`CU`/`MS`/`WS`), `phash`, `focal_x/y`, `crop_zoom`, `letterbox_ratio`, `has_corner_bug`, `has_lip_flap`, `audio_db`, `clean` (`bool`), `tags`, `thumb_path`, `filmstrip_path`.
2. **Ngữ nghĩa 5D & Story Bible**: `transcript` (Whisper), `action_caption`, `dense_labels`, `scene_id`, `characters`, `scene_card` (`SceneCard`: `literal_action`, `vibes`, `camera_movement`, `color_mood`, `footage_type`, `lighting_mood`, `aesthetic_score`).
3. **Đồ thị Ngữ cảnh (Unified Temporal Context Graph)**:
   - `event_arc_id`: cụm diễn biến liên tục bên trong cùng 1 nguồn (không vượt ranh giới cắt cảnh).
   - `prev_atom_id` / `next_atom_id`: con trỏ shot liền trước / liền sau trong cùng `EventArc`.
   - `context_text`: chuỗi ngữ cảnh tổng hợp (SRT trong cửa sổ `±15s` quanh shot, hoặc `caption` + đoạn văn bài báo web).
4. **Không gian 3 Vector**:
   - `embedding`: Vector thị giác SigLIP2-So400m (1152 chiều) từ frame ảnh/video.
   - `temporal_embedding`: Vector pha trộn lân cận thời gian trong cùng `EventArc`.
   - `story_embedding`: Vector văn bản SigLIP2 mã hóa từ `context_text`.

### 3.4 `SolvedTimeline` (`solved.json`) & `lock.json`

- `solved.json`: Lưu danh sách `SolvedNode`, mỗi node ghi `chosen_atom_id`, `top_candidates` (`CandidatePick` gồm `atom_id`, `score`, `reason` dạng `SigLIP=0.154 | WS | ...`), cờ `needs_refill`.
- `lock.json`: Giao thức để LLM chốt cảnh sau khi xem Contact Sheet:
  ```json
  {
    "picks": {
      "1": "atom_id_cho_beat_1",
      "2": "atom_id_cho_beat_2"
    },
    "reject_atoms": ["atom_id_rac_1", "atom_id_watermark_2"],
    "missing_notes": {
      "8": "Ghi chú nếu vẫn thiếu nguồn chuẩn"
    }
  }
  ```

---

## 4. Chi tiết 7 Tầng Xử lý (Pipeline End-to-End)

### Tầng 1 — Voice & Blueprint (`init`, `voice`, `plan-blueprint`)
- `compile_blueprint_from_srt` (`cinecore-ir/src/planner.rs`) đọc SRT đa ngôn ngữ (Việt, Anh, CJK, Nga, Thái, Ả Rập...), đọc tag nội tuyến `[VISUAL: ...]`, `[HERO: ...]`, phát hiện section và suy luận `Mood`.
- `analyze_voice_prosody` & `snap_blueprint_to_prosody` (`cinecore-audio/src/prosody.rs`) tìm điểm lặng thở tự nhiên của giọng đọc (WAV PCM 16-bit) và kéo ranh giới beat khớp về khoảng lặng (trong giới hạn `--max-snap-ms`) mà **không tạo khe hở thời gian (`0ms` gap)**.

### Tầng 2 — Mắt Thần Discovery & Stream Sniper (`cinecore-hunter`)
- **Query Architect 6.0 (`entities.rs` & `lib.rs`)**: Từ một truy vấn/beat, sinh bộ truy vấn phân luồng theo bản chất từng nguồn:
  - Entity/Encyclopedia (`wikipedia`, `wikimedia`, `tvmaze`, optional `tmdb`) -> tên thực thể sạch (không kèm toán tử `-`).
  - Stock/Atmosphere (`openverse`, `mixkit_video`, optional `pexels`, `pixabay_video`) -> từ khóa mô tả cảnh quay sạch.
  - Documentary Archives (`archive_org`, `nasa_media`, `wikimedia_video`) -> truy vấn hành động thị giác.
  - Web/News + HTML Sniffer (`ddg_lite`, `bing_news_rss`, optional `brave_images`, `searxng`) -> trích xuất `<figcaption>`, thuộc tính `alt`, đoạn văn liền kề, JSON-LD và OpenGraph để gắn `context_text` cho ảnh báo chí (`sniffer.rs`).
  - YouTube Video (`youtube_meta`, optional `youtube_api`) -> tự động gắn cookie qua `append_ytdlp_auth_args` nếu có biến môi trường `CINECORE_YTDLP_COOKIES`.
- **Mixkit HD Stock Video (`query_mixkit_videos`)**: Provider zero-key lấy trực tiếp file `-720.mp4` không watermark từ `mixkit.co/free-stock-video/discover/{slug}/`, kèm tiêu đề mô tả cảnh, giải quyết điểm nghẽn thiếu video động khi không dùng YouTube.
- **Tường lửa (`firewall.rs`)**: Chặn domain/URL rác, watermark, và chấm điểm ưu tiên nguồn sạch (`tmdb`, `wikipedia`, `mixkit_video`, `pexels_video`, `wikimedia`, ...).
- **Stream Scout & Lazy Sniper (`sniper.rs`)**: `scout-video` / `virtual-ingest` đọc lưới ảnh Storyboard + phụ đề JSON3 của YouTube (`0 MB` video tải về). Chỉ khi `cut` chốt được `chosen_atom_id` thì `materialize-solved` hoặc `sniper-clip` mới cắt chính xác `[start..end]` giây ở chuẩn HD về cache.

### Tầng 3 — Vault Ingestion, Story Bible & Unified Temporal Context Graph (`cinecore-vault`)
1. **`vault-ingest`**:
   - Dùng `ffmpeg scdet` tự động tách các cú chuyển cảnh tự nhiên trong video thành các `MediaAtom`.
   - `workers/deep_analyze.py`:
     - Chạy `faster-whisper` 1 lần cho mỗi video dài chưa có phụ đề (bỏ qua nếu truyền `--no-whisper` cho clip gameplay/stock câm).
     - Lấy mẫu đa khung hình mỗi atom, đo chuyển động để tìm `peak_idx`, xuất ảnh lưới `[Start | Peak | End]` (`save_three_frame_strip`).
     - Mã hóa vector thị giác bằng **SigLIP2-So400m-384** (`1152-dim`).
     - Lọc ảnh rác bằng `SigLIP2 Visual Trash Gate` và chặn ảnh web lạc chủ đề bằng `apply_semantic_topic_gate` (`threshold = 0.068`, bỏ qua nếu tiêu đề có từ khóa trùng với `topic`).
     - Gắn nhãn 5 chiều `SceneCard` (`run_5d_scene_card_probes`).
2. **`understand` (`story_bible.rs`)**:
   - Gom cụm `FilmScene` khi có bước nhảy thị giác lớn, phân cụm khuôn mặt/nhân vật (`characters`), tạo bản tóm tắt toàn video `VideoDigest` (dominant emotion, color mood, footage type, key topics) và lưu `story_bible.json`.
3. **`graph-index` (`graph.rs`)**:
   - **Thuần Rust siêu tốc (`<5ms` cho 2,000 atoms)**:
     - Gom các atom sạch liên tiếp cùng nguồn thành `EventArc` (tách arc mới nếu mất liên kết >`12,000ms` hoặc tương đồng cosine liền kề `< 0.45`, giữ nguyên `scene_id` nếu đã có).
     - Nối cạnh hai chiều `prev_atom_id` ↔ `next_atom_id` và tổng hợp `context_text` từ lời thoại SRT trong cửa sổ `±15s` (video) hoặc chú thích ảnh/bài báo (photo).
     - Tính **`temporal_embedding`**:
       - Video EventArc (trộn cửa sổ trượt 5 shot, sau đó L2-normalize):
         $$v_{\text{temporal}}(i) = \text{norm}\big(0.045\,e_{i-2} + 0.18\,e_{i-1} + 0.55\,e_i + 0.18\,e_{i+1} + 0.045\,e_{i+2}\big)$$
       - Photo EventArc: $v_{\text{temporal}}(i) = \text{norm}(0.75\,e_i + 0.25\,\bar{e}_{\text{arc}})$.
   - **GPU Text Encoding**: Mã hóa `context_text` thành `story_embedding` (bỏ qua nếu truyền `--skip-story-gpu`).

### Tầng 4 — Biên tập 2 Pha: 3-Vector Beam Search + Contextual LLM Lock (`cinecore-solver`)

**Pha 1 — Chấm điểm & Beam Search (`cut`)**:
Hàm `score_unary_with_digest` lọc cứng theo `clean`, `min_width`, `required_source_id` (`Hero`), `required_scope`, `media_mode`, `required_scene_id`, và ưu tiên tuyệt đối `pinned_atom_id` (`1000.0 + sim * 10.0`). Với ứng viên hợp lệ, điểm đơn vị tổng hợp từ:
1. **3-Vector Hybrid Recall**:
   - $\text{vis\_temp} = 0.70 \cdot \cos(q, v_{\text{visual}}) + 0.30 \cdot \cos(q, v_{\text{temporal}})$.
   - `story_bonus` từ $\cos(q, v_{\text{story}})$ được chuẩn hóa tuyến tính `[0.55..0.90]`, **chỉ kích hoạt khi `vis_sim >= 0.065`** (`visually_grounded`) để tránh ngữ cảnh chữ kéo cảnh mù hình lên đầu.
   - Phạt nặng nếu `vis_sim < 0.08` (`-5.0`), `< 0.05` (`-12.0`), `< 0.02` (`-22.0`).
2. **Transcript / Caption / Metadata Overlap**: So khớp từ khóa `visual_cue` + `quote_keywords` với `transcript`, `dense_labels`, `action_caption`, `source_title`.
3. **Cảm xúc & Chuyển động**: `motion_mood_score` + `mood_vibe_affinity` (từ `SceneCard.vibes`) + luật `lip_flap` (trừ `-4.2` nếu nhân vật nói vào cảnh `Broll`, cộng `+5.0` nếu là cảnh `Quote`).
4. **Ưu tiên Video Động (`MediaMode::Auto`)**: Video sạch được thưởng `+2.2`; ảnh tĩnh trên beat dài bị trừ `-1.8` (`>5000ms`) hoặc `-3.0` (`>7500ms`).
5. **Ràng buộc chuyển cảnh (`transition_penalty` + Beam Search)**:
   - Phạt nối tiếp cùng `ShotSize` (nhất là `CU -> CU`), phạt dùng lại cùng `source_id` trong `<15s` ngoài scene/arc, phạt nhảy lùi thời gian (`cur.start_ms < prev.start_ms`), thưởng tiến tới theo thứ tự kịch bản trong `same_scene` / `visual_block_id` / `narrative_arc`.
   - **Bất biến**: `0` lặp `atom_id` và không cắt chồng đoạn (`ranges_overlap_ms`) trên cùng 1 video nguồn.

**Pha 2 — EditPack & Director Lock (`edit-pack` -> `lock.json`)**:
- `edit-pack` gom từng batch beat thành 1 file ảnh Contact Sheet (`batch_XX_sheet.jpg`: hàng = beat, cột `C1..Ck` = Top K ứng viên, ô xanh là lựa chọn Cosine hiện tại) kèm file `batch_XX_brief.md` ghi rõ: thoại, `visual_cue`, Shot-Chain liên hoàn trong cùng `EventArc`, điểm SigLIP, và `context_text`. Cờ `--smart` tự cho qua các `Broll` rõ ràng (`SigLIP >= 0.175`) để tiết kiệm 30–60% token LLM.
- LLM xem ảnh + brief, tạo `lock.json` (`picks` + `reject_atoms`), rồi chạy `cut --lock lock.json` để áp đặt ý đồ đạo diễn.

### Tầng 5 — Audio Design & Programmable HTML5/SVG Motion Graphics
- **Audio (`cinecore-audio`)**: Tính BGM động theo cảm xúc (`bgm_by_mood`), giảm âm lượng nhạc nền khi gặp `Quote`, tạo `MusicDrop` tại điểm ngoặt (`is_twist_or_reveal_beat`), gắn SFX chuyển cảnh (`Whoosh`, `Boom`, `Riser`, `Shutter`) và J-cut pre-roll (`j_cut_ms`, tối đa `2500ms`).
- **HTML5/SVG GFX (`cinecore-gfx`)**:
  - `html_renderer.rs` gọi trực tiếp trình duyệt Chrome/Edge qua giao thức CDP (WebSocket / localhost headless), gọi hàm JavaScript `window.renderFrame(tSec, progress)` từng frame theo `fps` (30/60) và pipe raw RGBA/PNG qua `ffmpeg` thành MP4 (hoặc WebM transparent).
  - Mẫu HTML nằm trong `assets/gfx_templates/`. Tên gọi và các trường dữ liệu do `templates.rs` xử lý. Các mẫu gồm `titlecard_reveal`, `split_diptych`, `evidence_highlight`, `2d_cutout_collage`, `map_flight_route`, `archival_frame` và `caption_skin`. Xem thêm `tests/gfx_smoke.py`.
  - **Saliency & Ken Burns**: `detect_image_focal_point` định vị gương mặt/chủ thể để `make_smart_ken_burns_keyframes` zoom/pan không cắt cụt đầu.

### Tầng 6 — Kiểm định Trung thực Critic-Refiner (`cinecore-critic`)
- Điểm từng beat: `0.42 * Entity + 0.23 * Cleanliness + 0.18 * Pacing + 0.17 * Polish`.
- **Chống điểm ảo ("Anti-Slideshow Guardrails")**:
  - Mọi ảnh tĩnh ngoài kênh GFX (kể cả `BeatTier::Hero`) bị trừ `pacing`: `-1.8` nếu giữ `>4.8s`, `-2.8` nếu giữ `>7.0s` (`stale_static_photo_hold`).
  - Toàn timeline (`non_gfx_beats >= 4`): nếu tỉ lệ video động `<50%` sẽ trừ tới `2.5` điểm và phát `SLIDESHOW WARNING`; khóa trần xếp loại tối đa **`Grade C`** nếu `<25%` video động, tối đa **`Grade B`** nếu `<45%`.
  - Nếu thời lượng trung bình mỗi beat `>5.5s` (trên cartridge nhịp nhanh `max_clip_ms <= 6000`), trừ điểm pacing và phát `SLOW PACING WARNING`.
  - Xuất báo cáo `audit_report.json` + ảnh toàn tuyến `audit_reel.jpg` ghép khung hình mọi beat kèm phổ sóng âm giọng đọc ở đáy ảnh.

### Tầng 7 — Xuất Project 13-Track CapCut Desktop (`cinecore-export`)
`export_capcut_v9_full` sinh thư mục dự án hoàn chỉnh (`draft_content.json`, `draft_meta_info.json`) gồm **13 track cố định**:
1. `V1_MainFootage` (video/ảnh chính, kèm Ken Burns đồng nhất `scale_x == scale_y`)
2. `V2_FilmGrain` (lớp phủ grain điện ảnh)
3. `V3_Vignette` (viền tối focus)
4. `V4_Watermark` (logo mờ góc)
5. `T1_TitlesAndSections` (tiêu đề mở đầu & tên chương)
6. `T2_LowerThirds` (nhãn chú thích nhân vật/địa điểm)
7. `A1_Voiceover` (giọng đọc gốc không chỉnh sửa cắt ghép)
8. `A2_BackgroundMusic` (BGM theo mood, tự ngắt tại drop)
9. `A3_TransitionSFX` (whoosh chuyển cảnh & J-cut audio pre-roll)
10. `A4_ImpactAndRiserSFX` (riser/boom tại cao trào)
11. `A5_AmbienceBed` (nền không gian)
12. `V5_MotionGfxOverlay` (đồ họa HTML5/SVG, có bộ lọc chống đè: bỏ qua `newspaper_cards` / `split_screens` nếu beat đã có `html_overlays`, và chặn segment chồng thời gian)
13. `T3_KineticCallouts` (chữ nhấn động)

Khi truyền `--register-in-capcut`, engine tự cập nhật `root_meta_info.json` của CapCut Desktop trên Windows để project mới nằm ngay đầu danh sách.

---

## 5. Quy trình vận hành

Dùng [CineCore Director](.agent/skills/cinecore-director/SKILL.md) để chuẩn bị nguồn, chọn preset, khóa cảnh và kiểm tra dự án. Tất cả lệnh và cờ được lập chỉ mục từ CLI tại [docs/CLI.md](docs/CLI.md). Với cảnh có dữ liệu JSON phức tạp, ưu tiên `export --gfx-batch` kèm tệp UTF-8 để giữ nguyên dấu và ký tự đặc biệt trong PowerShell.

Khi đăng ký vào thư viện CapCut trên máy, đóng trình biên tập trước để tránh hai tiến trình cùng thay đổi danh mục. Khi thử nghiệm, đặt `--drafts-root` vào thư mục riêng. Kiểm tra các tệp nguồn và xem bản MP4 để duyệt trước khi mở dự án trên CapCut Desktop.

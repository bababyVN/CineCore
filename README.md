# CineCore (`v10.0`)

**Local-First, Token-Light AI Video Assembly Engine for Film Recap, Tribute, Shorts & Documentary (CapCut Desktop Ready).**

CineCore separates **AI Direction (Brain)** from a deterministic **Rust + Local GPU Execution Engine (Eyes & Hands)** so creators and coding agents can assemble long-form edits (`16:9`) or vertical reels (`9:16`) while keeping API token usage minimal:
- **90% Local & Deterministic**: Natural `scdet` slicing up to 16s + sliding cut-on-action (`±150ms`), word-level Whisper timing, smart YouTube transcript/heatmap seek, Face Recognition (`InsightFace` + `--era`) gate, `SigLIP2` + Stage-2 diverse Top-5 visual reranker (`rerank`), `GroundingDINO` + `SAM2.1`, audio mastering (`Dynamic EQ` + real Pixabay `Foley`/`SFX` + `room-tone` + BGM downbeats), HTML5/SVG Pro 2D overlays & kinetic captions (`Chrome CDP`), and **CapCut Desktop 9.x export**.
- **10% Human Polish**: Opens directly as an editable multi-track CapCut Desktop draft so you can refine the final hooks, audio balance, and emotional timing by hand.

---

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode`, `MediaAtom`, `SourceEntry`, `VisualStrategy`, `SpeedProfile`, `StyleDna`, `CartridgeSpec`) and multilingual SRT planner.
- `crates/cinecore-hunter` — Multi-provider media discovery (`hunt`, `hunt-v3`), smart YouTube transcript/chapter/heatmap seeking (`smart_seek`), web article & captioned-image extraction (`extract-web`), auto reference portrait seeding (`seed-faces`, `face_seed.py`), resilient `InsightFace` + OpenCV fallback identity verification (`face_verify`), persistent `cookie_jar.json` & 14-day `url_cache.json`, pure-Rust Chrome CDP sniffer (`cdp-sniff`), `HostPermit` / `CircuitBreaker`, zero-SSD `probe-ram`, and lazy `yt-dlp` sniper.
- `crates/cinecore-vault` — Natural `scdet` scene slicing up to 16s (`shot_slicer`), dense 2fps sampling, Whisper SRT & SigLIP2 GPU indexing, automatic `story_embedding` & `scene_card` enrichment inside `vault-ingest`, optical-flow / eye-trace enrichment (`enrich-vault`), `DetectedObject` indexing, 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), `vault_inventory.md` (`inventory`), and disk-backed `int8` + inverted-postings Global Compounding Vault (`global_vault.rs`, `global_index.rs`).
- `crates/cinecore-solver` — 3-Vector Beam Search solver (`v_visual + v_temporal + v_story`), strict No See-Say `visual_subtext` reranking + Stage-2 Top-5 diverse contact sheets (`--rerank`), Style DNA pacing adaptation (`--style-dna`), `PackFit` & `ObjectMatch`, `Eye-Trace` & `Directional Match Cut` continuity, `compute_sliding_in_offset_ms` + `--refine-cuts`, `macro_pacing_target_ms`, `SpeedProfile`, Hard-Sub / PiP / Content ID guardrails, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), pure-Rust + FFmpeg/NumPy/librosa `audiomap.json` & `music_vault.json` structure indexer (`beats.rs`, `music_index.py`), 4-stem BGM separation & dynamic envelope arranging (`stems_bgm.rs`, `music_stems.py`), 8-kind Diegetic Foley Engine (`foley.rs`), real Pixabay 19-file SFX pack (`sfx_pack.rs`), lazy `5.1 Center` + `Quote` vocal stem separation (`stem.rs`), multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL 1080p renderer (`16:9` & `9:16`) with `WordEvent` sync, theme tokens (`editorial_dark`, `paper_archive`, `high_energy`), 6 Pro 2D overlays (`kinetic_caption`, `lower_third_pro`, `svg_annotator`, `highlighter_doc`, `counter_ticker`, `chat_social_card`), 7 core templates (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`), 3 animated templates (`caption_skin`, `titlecard_reveal`, `cutout_collage` with subtitle & quote), `parallax_25d`, `archival_frame`, `split_diptych`, transparent WebM `tracked_callout`, and `--preview-strip`.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Cognitive Drop-off Zone detector (`dropoff.rs`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs` including `RefineCut ±160ms` & `missing_beats.json` refill tracking).
- `crates/cinecore-export` — 13-track CapCut Desktop 9.x project generator (plus opt-in `V6_KineticCaptions`), DaVinci Resolve / Premiere Pro FCP7 XML + OpenTimelineIO `.otio` exporter (`xml_export.rs`), `16:9` & `9:16` canvas, `--pro-overlays`, `--master-look`, `--arrange-bgm-stems`, SAM2.1 compositing, `curve_speed` ramps, `best_in_offset_ms`, `FoleyCue`, `Dynamic EQ` mastering, and `root_meta_info.json` registration.
- `crates/cinecore-cli` — Modular CLI & Studio 1-Click Wizard UI (`produce`, `polish-script`, `hook-tournament`, `extract-style-dna`, `seed-faces`, `export-xml`, `serve-ui`, plus `init`..`export`).
- `workers/` — Python CV/AI workers (`workers/analyze/` modular pipeline, `rerank_candidates.py`, `video_read.py`, `media_range.py`, `voice_f5.py` + `voice_humanize.py`, `sam2_cutout.py`, `web_extract.py`, `face_verify.py`, `face_seed.py`, `style_dna.py`, `hook_tournament.py`, `music_index.py`, `music_vault_seed.py`, `music_stems.py`, `sam2_track.py`, `depth_parallax.py`, `color_match.py`, `watch_critic.py` with `auto`/`gemini`/`openai` (`gpt-6.3-astra`)/`ollama`/`local`).
- `mcp/` — Zero-dependency Node.js stdio MCP server (`cinecore-mcp.mjs`) exposing **18 tools** (including `cinecore_produce`, `cinecore_cutout_png`, `cinecore_extract_style_dna`, `cinecore_seed_faces`, `cinecore_export_xml`, `cinecore_video_read`, `cinecore_extract_web`, `cinecore_rerank_sheets`).

---

## Version History & Roadmap

| Version | Legacy Tag / Milestone | Summary |
| :--- | :--- | :--- |
| **`v0.1.0-proto`** | `v2.0.0` | Initial prototype pipeline baseline |
| **`v0.2.0-proto`** | `v3.0.0` | Multi-provider discovery & CapCut export prototype |
| **`v0.3.0-alpha`** | `v6.0.0` | Unified Temporal Context Graph, HTML5 GFX, Honest Critic |
| **`v0.3.1-alpha`** | `v6.1.0` | Zero-SSD RAM probe, breathing pauses, quote stems, word-sync GFX |
| **`v0.4.0-alpha`** | `v7.0.0-alpha` | `avc1` sniper, sub/PiP gate, 2.5D parallax, Dynamic EQ, Watch-Listen-Patch |
| **`v0.4.1-beta`** | `v7.0.0-beta` | Eye-trace / match-cut / curve-speed, diegetic foley & downbeats |
| **`v0.5.0-alpha`** | `v8.0.0-alpha` | SAM2.1 + GroundingDINO vision, Chrome CDP sniffer, Global Vault |
| **`v0.5.1-alpha`** | Stable baseline | SAM2 mask smoothing, aligned versioning & updated documentation |
| **`v0.8.1`** | Base modularization | Modular CLI, source windows, F5-TTS, face model setup, batch graphics |
| **`v9.0`** | Pro Studio Unified | Smart seek, face-verify gate, natural `scdet <=16s`, auto-enriched `vault-ingest`, Top-5 reranker, `16:9`/`9:16` Pro overlays, real SFX, Master Look, `openai` critic, 13-tool MCP |
| **`v9.5`** | 85–90% Core | 1-Command `produce` + Wizard UI, `seed-faces`, `extract-style-dna`, `music_vault` + 4-stem BGM, `export-xml`, Drop-off Audit, `polish-script`, `hook-tournament`, `int8` disk GlobalVault, 17-tool MCP |
| **`v10.0`** | **Full 7-Pillar Studio** | `F5-TTS` 4-mood ref bank + Broadcast EQ + Best-of-N Whisper Hook QC + Kaggle LoRA guide, auto-SAM2 `cutout-png`, `media_range` HTTP 206 `sidx` in `sniper`, real ML packages (`librosa`/`demucs`/`trafilatura`/`insightface`/`f5_tts`), multi-mood `music_vault/`, auto-rerank & auto-BGM `produce`, 18-tool MCP |

---

## Build & Test

```powershell
# Run workspace tests
cargo +stable-x86_64-pc-windows-gnu test --workspace

# Build release CLI
cargo +stable-x86_64-pc-windows-gnu build --release --bin cinecore
```

---

## Requirements

- **Core**: Rust toolchain (`cargo`), `ffmpeg` / `ffprobe`, Google Chrome or Microsoft Edge (for `gfx` CDP rendering).
- **Python Workers**: Python 3.10+ with packages in `requirements.txt` plus ML/CV stack (`torch`, `transformers`, `opencv-python`, `faster-whisper`, `edge-tts`, `Pillow`, `numpy`; optional `demucs`, `librosa`).
- **Optional Environment Variables** (see `.env.example`): `TMDB_API_KEY`, `PEXELS_API_KEY`, `BRAVE_API_KEY`, `SEARXNG_URL`, `YOUTUBE_API_KEY`, `CINECORE_YTDLP_COOKIES`, `CINECORE_COOKIES_BROWSER`, `GEMINI_API_KEY`, `OPENAI_API_KEY`, `HF_HOME`, `CINECORE_PYTHON`.

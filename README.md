# CineCore (`v0.8.1`)

**Local-First, Token-Light AI Video Assembly Engine for Film Recap, Tribute & Documentary (CapCut Desktop Ready).**

CineCore separates **AI Direction (Brain)** from a deterministic **Rust + Local GPU Execution Engine (Eyes & Hands)** so creators and coding agents can assemble long-form edits while keeping API token usage minimal:
- **90% Local & Deterministic**: Scene slicing (`scdet`), ASR word-timing (`Whisper`), visual indexing (`SigLIP2`), object/subject masking (`GroundingDINO` + `SAM2.1`), 3-Vector Beam Search (`Eye-Trace`, `Match-Cut`), audio mastering (`Dynamic EQ` + `Foley` + `room-tone`), HTML5/SVG motion graphics (`Chrome CDP`), and **13-track CapCut Desktop 9.x export**.
- **10% Human Polish**: Opens directly as an editable multi-track CapCut Desktop draft so you can refine the final hooks, audio balance, and emotional timing by hand.

---

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode`, `MediaAtom`, `SourceEntry`, `VisualStrategy`, `SpeedProfile`, `CartridgeSpec`) and multilingual SRT planner.
- `crates/cinecore-hunter` — Multi-provider media discovery (`hunt`, `hunt-v3`), stealth networking with persistent `cookie_jar.json` & 14-day `url_cache.json`, pure-Rust Chrome CDP network sniffer (`cdp-sniff`), optional local `SearXNG`, `HostPermit` / `CircuitBreaker`, zero-SSD `probe-ram`, and lazy `yt-dlp` sniper.
- `crates/cinecore-vault` — FFmpeg `scdet` scene slicing, dense 2fps sampling, Whisper SRT & SigLIP2 GPU indexing, optical-flow / eye-trace enrichment (`enrich-vault`), `DetectedObject` indexing, 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), `vault_inventory.md` (`inventory`), and local Global Compounding Vault (`global_vault.rs`).
- `crates/cinecore-solver` — 3-Vector Beam Search solver (`v_visual + v_temporal + v_story`), `PackFit` & `ObjectMatch`, `Eye-Trace` & `Directional Match Cut` continuity, `compute_cut_on_action_offset_ms`, `macro_pacing_target_ms`, `SpeedProfile`, Hard-Sub / PiP / Content ID guardrails, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), pure-Rust onset autocorrelation beat/downbeat tracker (`beats.rs`), 8-kind procedural Diegetic Foley Engine + bilingual EN/VI matching (`foley.rs`), lazy `Quote` vocal stem separation (`stem.rs`), SFX pack (`sfx_pack.rs`), multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL 1080p motion graphics renderer (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`, `parallax_25d`, `archival_frame`, `split_diptych`, transparent WebM `tracked_callout`), `WordEvent` sync, and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs`).
- `crates/cinecore-export` — 13-track CapCut Desktop 9.x project generator (`V1`–`V5`, `T1`–`T3`, `A1`–`A5`) with SAM2.1 compositing (`spotlight` / `text_behind` / `tracked_callout`), `curve_speed` ramps, `best_in_offset_ms`, `FoleyCue`, `Dynamic EQ` mastering, and `root_meta_info.json` registration.
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`init`, `voice`, `hunt`, `hunt-v3`, `cdp-sniff`, `probe-ram`, `vault-ingest`, `enrich-vault`, `detect-objects`, `track-object`, `understand`, `graph-index`, `inventory`, `global-sync`, `global-search`, `catalog-import`, `gfx`, `cut`, `edit-pack`, `refill`, `audit`, `preview-render`, `apply-patches`, `watch-critic`, `export`, `serve-ui`).
- `workers/` — Python CV/AI workers (`sam2_track.py` with `GroundingDINO-tiny` + `facebook/sam2.1-hiera-tiny`, `deep_analyze.py`, `depth_parallax.py`, `color_match.py`, `source_hunter.py`, `watch_critic.py`), plus optional local SearXNG config (`docker-compose.searxng.yml`, `searxng/settings.yml`).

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
| **`v0.8.1`** | Current | Modular CLI, source windows, F5-TTS, face model setup, music-aware montage, batch graphics, editable captions and composite previews |
| **`v1.0.0`** | *(Planned)* | Production 1-Click Studio UI, full E2E suite, portable packaging |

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
- **Optional Environment Variables** (see `.env.example`): `TMDB_API_KEY`, `PEXELS_API_KEY`, `BRAVE_API_KEY`, `SEARXNG_URL`, `YOUTUBE_API_KEY`, `CINECORE_YTDLP_COOKIES`, `CINECORE_COOKIES_BROWSER`, `GEMINI_API_KEY`, `HF_HOME`.

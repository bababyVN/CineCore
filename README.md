# CineCore 8.0-alpha (SAM2.1 Video Vision + Zero-Cost Eye of God)

Rust-first agentic film & documentary video assembly engine combining **2-Tier SAM2.1 + GroundingDINO Object Intelligence** with a **Zero-Cost Eye of God** (`Mắt Thần 0đ`: stealth net/cookie jar/14d cache, pure-Rust Chrome CDP network interception, local `SearXNG`, Pool-then-Bind, and daemonless Global Compounding Vault + Offline Catalog), on top of a Unified Temporal Context Graph, zero-SSD in-RAM stream probing, micro-editing telemetry, Pure-Rust Downbeat Sync & Diegetic Foley Engine, 2.5D depth-parallax / archival framing & `CIELAB` color normalization, Dynamic EQ + room-tone mastering, autonomous NVENC `watch-critic` screening, and 13-track CapCut Desktop export.

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode` with `pack_id`/`overlay_track_target`/`overlay_track_label`/`overlay_track_mode`/`text_behind_subject`, `MediaAtom` with `DetectedObject`/`origin_packs`, `SourceEntry` with `origin_packs`/`ephemeral`/`page_url`, `VisualStrategy`, `SpeedProfile`, `CartridgeSpec`) and multilingual SRT blueprint planner.
- `crates/cinecore-hunter` — Multi-provider zero-key discovery (`hunt`, `hunt-v3`), stealth clean UA & polite domain jitter, persistent `cookie_jar.json` + 14-day `url_cache.json`, pure-Rust Chrome CDP Network Interception (`cdp_sniffer.rs` / `cdp-sniff`, signed URL `ephemeral` detector), local `SearXNG` (`categories=videos,images,general`), Pool-then-Bind `origin_packs`, `HostPermit` & `CircuitBreaker`, zero-SSD `probe-ram`, and `avc1` lazy YouTube sniper (`CINECORE_YTDLP_COOKIES`).
- `crates/cinecore-vault` — `scdet` scene slicing, dense 2fps sampling, Whisper word/SRT & SigLIP2 GPU indexing, acoustic/optical-flow/eye-trace enrichment (`enrich-vault`), `DetectedObject` indexing, 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), `vault_inventory.md` (`inventory`), and daemonless Global Compounding Vault + Offline Catalog (`global_vault.rs`: `<20ms` recall across prior clean atoms & Archive/Wikimedia JSONL or Panda-70M/HD-VILA TSV/CSV dumps).
- `crates/cinecore-solver` — 3-Vector beam search solver (`v_visual + v_temporal + v_story`), Pool-then-Bind `PackFit` (`+1.5`) & `ObjectMatch` (`+3.0 max`), Eye-Trace & Directional Match Cut continuity, `compute_cut_on_action_offset_ms`, `macro_pacing_target_ms`, `SpeedProfile`, `VisualStrategy` decoupling, Hard-Sub/Streamer-PiP penalties, Content ID guardrail, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), pure-Rust onset autocorrelation beat/downbeat tracker (`beats.rs`), 8-kind procedural Diegetic Foley Engine + bilingual EN/VI matching (`foley.rs`), lazy `Quote` stem separation, SFX pack generation, multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain BGM carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL 1080p motion graphics renderer (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`, `parallax_25d`, `archival_frame`, `split_diptych`, plus transparent WebM `tracked_callout`), `WordEvent` sync, and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs`).
- `crates/cinecore-export` — Full 13-track CapCut Desktop 9.x project generator (`V1`–`V5`, `T1`–`T3`, `A1`–`A5`) with opt-in SAM2.1 per-beat compositing (`spotlight`/`text_behind` on `V1` and transparent `tracked_callout` WebM on `V5_MotionGfxOverlay`), CapCut `curve_speed` ramps, `best_in_offset_ms` action entry, non-overlapping `FoleyCue` on `A3`, auto `--studio-visuals`, breathing `A1_Voiceover` + room-tone on `A5`, `--separate-quote-stems`, `--master-audio`, and `root_meta_info.json` registration.
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`init`, `voice`, `hunt`, `hunt-v3`, `cdp-sniff`, `probe-ram`, `vault-ingest`, `enrich-vault`, `detect-objects`, `track-object`, `understand`, `graph-index`, `inventory`, `global-sync`, `global-search`, `catalog-import`, `gfx`, `cut`, `edit-pack`, `refill`, `audit`, `preview-render`, `apply-patches`, `watch-critic`, `export`, `serve-ui`).
- `workers/` — GPU & CV workers (`sam2_track.py` using native `GroundingDINO-tiny` + torchvision-free `facebook/sam2.1-hiera-tiny`, `deep_analyze.py` with HOG+profile ShotSize & Eye-Trace flow, `depth_parallax.py`, `color_match.py`, and `watch_critic.py`), plus optional local SearXNG config (`docker-compose.searxng.yml`, `searxng/settings.yml`).

## Build & Test

```powershell
# Run workspace tests
cargo +stable-x86_64-pc-windows-gnu test --workspace

# Build release CLI
cargo +stable-x86_64-pc-windows-gnu build --release --bin cinecore
```

## Requirements

- Rust toolchain (`cargo`), `ffmpeg` / `ffprobe`, Google Chrome/Edge (for `gfx` CDP rendering).
- Python packages (see `requirements.txt` and `workers/deep_analyze.py`) for SigLIP2 embeddings, Whisper transcription, and neural TTS (`edge-tts`).
- Optional YouTube cookies path via `CINECORE_YTDLP_COOKIES` and HuggingFace cache via `HF_HOME`.

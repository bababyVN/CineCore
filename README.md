# CineCore 9.0-alpha (Pro 2D Motion Studio + Responsive 16:9/9:16 + `cinecore-mcp`)

Rust-first agentic film & documentary video assembly engine featuring a **zero-VRAM Pro 2D Motion Studio** (`kinetic_caption`, `lower_third_pro`, `svg_annotator`, `highlighter_doc`, `counter_ticker`, `chat_social_card`) with unified **Theme Tokens** (`editorial_dark`, `paper_archive`, `high_energy`), responsive **`16:9` (`1920x1080`) / `9:16` (`1080x1920` Shorts safe zones)**, 3-frame Chrome CDP visual QC strips (`--preview-strip`), Hybrid Auto+Manual CapCut export (`--pro-overlays`, `--kinetic-captions` on dedicated `V6_KineticCaptions`), and a **zero-dependency `cinecore-mcp` stdio server** (`mcp/cinecore-mcp.mjs`). Built on top of SAM2.1 + GroundingDINO Object Intelligence, Zero-Cost Eye of God (`cdp-sniff`, local `SearXNG`, Pool-then-Bind, daemonless Global Compounding Vault), Unified Temporal Context Graph, Pure-Rust Downbeat Sync & Diegetic Foley Engine, Dynamic EQ mastering, and autonomous `watch-critic`.

## Workspace Crates & MCP

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint` & `SolvedTimeline` with `aspect_ratio`, `StoryNode` with `WordTiming`, `OverlayElementSpec`, `pack_id`/SAM2 tracking fields, `MediaAtom` with `DetectedObject`/`origin_packs`, `VisualStrategy`, `SpeedProfile`, `CartridgeSpec`) and multilingual SRT blueprint planner.
- `crates/cinecore-hunter` — Multi-provider zero-key discovery (`hunt`, `hunt-v3`), stealth clean UA & polite domain jitter, persistent `cookie_jar.json` + 14-day `url_cache.json`, pure-Rust Chrome CDP Network Interception (`cdp_sniffer.rs` / `cdp-sniff`, signed URL `ephemeral` detector), local `SearXNG` (`categories=videos,images,general`), Pool-then-Bind `origin_packs`, `HostPermit` & `CircuitBreaker`, zero-SSD `probe-ram`, and `avc1` lazy YouTube sniper (`CINECORE_YTDLP_COOKIES`).
- `crates/cinecore-vault` — `scdet` scene slicing, dense 2fps sampling, Whisper word/SRT & SigLIP2 GPU indexing, acoustic/optical-flow/eye-trace enrichment (`enrich-vault`), `DetectedObject` indexing, 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), `vault_inventory.md` (`inventory`), and daemonless Global Compounding Vault + Offline Catalog (`global_vault.rs`: `<20ms` recall across prior clean atoms & Archive/Wikimedia JSONL or Panda-70M/HD-VILA TSV/CSV dumps).
- `crates/cinecore-solver` — 3-Vector beam search solver (`v_visual + v_temporal + v_story`), Pool-then-Bind `PackFit` (`+1.5`) & `ObjectMatch` (`+3.0 max`), Eye-Trace & Directional Match Cut continuity, `compute_cut_on_action_offset_ms`, `macro_pacing_target_ms`, `SpeedProfile`, `VisualStrategy` decoupling, Hard-Sub/Streamer-PiP penalties, Content ID guardrail, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), pure-Rust onset autocorrelation beat/downbeat tracker (`beats.rs`), 8-kind procedural Diegetic Foley Engine + bilingual EN/VI matching (`foley.rs`), lazy `Quote` stem separation, SFX pack generation, multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain BGM carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL motion graphics & Pro 2D Motion Studio renderer (`kinetic_caption` 4 styles, `lower_third_pro`, `svg_annotator`, `highlighter_doc`, `counter_ticker`, `chat_social_card`, plus `stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`, `parallax_25d`, `archival_frame`, `split_diptych`, transparent WebM `tracked_callout`), Theme Tokens (`pro_overlays.rs`), responsive `16:9`/`9:16` safe areas, fast 3-frame preview strip QC (`render_html_preview_strip`), `WordEvent` sync, and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs`).
- `crates/cinecore-export` — Full 13-track + optional `V6_KineticCaptions` CapCut Desktop 9.x project generator (`16:9` `1920x1080` or `9:16` `1080x1920`) with Hybrid `--pro-overlays` (`overlay_elements` + animated `lower_third_pro` upgrading `T2`), word-synced `--kinetic-captions` on `V6_KineticCaptions`, opt-in SAM2.1 compositing (`spotlight`/`text_behind` on `V1`, `tracked_callout` on `V5`), CapCut `curve_speed` ramps, `best_in_offset_ms`, non-overlapping `FoleyCue` on `A3`, auto `--studio-visuals`, `--separate-quote-stems`, `--master-audio`, and `root_meta_info.json` registration.
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`gfx --aspect --theme --preview-strip --preview-only`, `export --aspect --theme --pro-overlays --kinetic-captions`, plus `init`, `voice`, `hunt`, `hunt-v3`, `cdp-sniff`, `probe-ram`, `vault-ingest`, `enrich-vault`, `detect-objects`, `track-object`, `understand`, `graph-index`, `inventory`, `global-sync`, `global-search`, `catalog-import`, `cut`, `edit-pack`, `refill`, `audit`, `preview-render`, `apply-patches`, `watch-critic`, `serve-ui`).
- `mcp/cinecore-mcp.mjs` — Zero-dependency Node.js MCP stdio server exposing 10 typed tools (`cinecore_preview_overlay`, `cinecore_render_overlay`, `cinecore_hunt`, `cinecore_cdp_sniff`, `cinecore_detect_objects`, `cinecore_track_object`, `cinecore_global_search`, `cinecore_cut`, `cinecore_audit`, `cinecore_export_capcut`) with inline base64 visual feedback (`mcp/README.md`).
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

# CineCore 7.0-alpha (built on 6.1)

Rust-first agentic film & documentary video assembly engine with a Unified Temporal Context Graph, zero-SSD in-RAM stream probing, multi-source media hunting, programmable HTML5/SVG & 2.5D depth-parallax motion graphics, Dynamic EQ + room-tone audio mastering, NVENC proxy video screening & structured critic patching, automated timeline critique, and direct 13-track CapCut Desktop export.

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode`, `VisualStrategy`, `pre_pause_ms`/`post_pause_ms`, `VaultStore`, `MediaAtom`, `CartridgeSpec` Content ID caps) and multilingual SRT blueprint planner.
- `crates/cinecore-hunter` — Multi-provider zero-key discovery (`hunt`, `hunt-v3`), concept-pack clustering, per-host concurrency permits & domain circuit breaker, zero-SSD in-RAM probe (`probe-ram`), and `avc1` + `--force-keyframes-at-cuts` lazy YouTube storyboard/stream sniper (`CINECORE_YTDLP_COOKIES`).
- `crates/cinecore-vault` — `scdet` scene slicing, dense 2fps sampling, Whisper word/SRT & SigLIP2 GPU indexing, acoustic/optical-flow enrichment (`enrich-vault`), 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), and `vault_inventory.md` generator (`inventory`).
- `crates/cinecore-solver` — 3-Vector beam search solver (`v_visual + v_temporal + v_story`), soft resolution penalty (`480p`/`720p` semantic preservation), `VisualStrategy` (`Literal | Metaphor | IronicContrast`) decoupling, Hard-Sub/Streamer-PiP penalties, Content ID continuous-source guardrail, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), lazy `Quote` stem separation, SFX pack generation, multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain BGM carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL 1080p motion graphics renderer (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`, `parallax_25d`, `archival_frame`, `split_diptych`), `WordEvent` sync, and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs`).
- `crates/cinecore-export` — Full 13-track CapCut Desktop 9.x project generator (`V1`–`V5`, `T1`–`T3`, `A1`–`A5`) with breathing `A1_Voiceover` slicing, auto room-tone bed on `A5`, `--separate-quote-stems`, `--master-audio`, and `root_meta_info.json` registration (`--register-in-capcut`).
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`init`, `voice`, `hunt`, `hunt-v3`, `probe-ram`, `vault-ingest`, `enrich-vault`, `understand`, `graph-index`, `inventory`, `gfx`, `cut`, `edit-pack`, `refill`, `audit`, `preview-render`, `apply-patches`, `export`, `serve-ui`).
- `workers/` — GPU & CV workers (`deep_analyze.py`, `depth_parallax.py` using `Depth-Anything-V2-Small-hf`, `color_match.py` using `CIELAB` Reinhard Look Bible normalization).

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

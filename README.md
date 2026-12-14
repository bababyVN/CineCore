# CineCore 6.0

Rust-first agentic film & documentary video assembly engine with a Unified Temporal Context Graph, zero-download stream scouting, multi-source media hunting, programmable HTML5/SVG motion graphics, automated timeline critique, and direct 13-track CapCut Desktop export.

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode`, `VaultStore`, `MediaAtom`, `CartridgeSpec`) and multilingual SRT blueprint planner.
- `crates/cinecore-hunter` — Multi-provider zero-key discovery (`hunt`, `hunt-v3`), Mixkit HD stock video & Wikipedia/Wikimedia/Archive/NASA/DDG/Bing News RSS + web context sniffer, and lazy YouTube storyboard/stream sniper (`CINECORE_YTDLP_COOKIES`).
- `crates/cinecore-vault` — `scdet` scene slicing, dense 2fps sampling, Whisper SRT & SigLIP2 GPU indexing, 5D Story Bible (`understand`), and pure-Rust Unified Temporal Context Graph (`graph-index`).
- `crates/cinecore-solver` — 3-Vector beam search solver (`v_visual + v_temporal + v_story`), strict hero source isolation, zero-repeat constraints, and motion/pacing scoring.
- `crates/cinecore-audio` — Voice prosody analysis, breath-pause cut snapping (`voice`), SFX pack generation, and multi-mood BGM/J-cut sound design.
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG 1080p motion graphics renderer (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`) and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique & auto-refinement (`audit`) enforcing entity match, frame cleanliness, pacing cadence, and moving-video ratio.
- `crates/cinecore-export` — Full 13-track CapCut Desktop 9.x project generator (`V1`–`V5`, `T1`–`T3`, `A1`–`A5`) with `root_meta_info.json` registration (`--register-in-capcut`).
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`init`, `voice`, `hunt`, `hunt-v3`, `vault-ingest`, `understand`, `graph-index`, `gfx`, `cut`, `edit-pack`, `refill`, `audit`, `export`).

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

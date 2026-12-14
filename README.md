# CineCore 7.0-beta (Pro Studio Complete)

Rust-first agentic film & documentary video assembly engine with a Unified Temporal Context Graph, zero-SSD in-RAM stream probing, micro-editing telemetry (HOG+profile multi-angle ShotSize, Eye-Trace, Directional Match Cut, Cut-on-Action, Macro-Pacing Curve & CapCut `curve_speed`), Pure-Rust Downbeat Sync & 8-kind Diegetic Foley Engine, auto-wired 2.5D depth-parallax / archival framing & `CIELAB` color normalization, Dynamic EQ + room-tone mastering, autonomous NVENC `watch-critic` screening & patching, and direct 13-track CapCut Desktop export.

## Workspace Crates

- `crates/cinecore-ir` — Core intermediate representation (`DirectorBlueprint`, `StoryNode`, `VisualStrategy`, `SpeedProfile`, `MediaAtom` micro-editing telemetry `cam_vec`/`eye_start`/`eye_end`/`gaze_dir`/`action_curve`, `CartridgeSpec` Content ID & `enable_macro_pacing`) and multilingual SRT blueprint planner.
- `crates/cinecore-hunter` — Multi-provider zero-key discovery (`hunt`, `hunt-v3`), concept-pack clustering, per-host concurrency permits & domain circuit breaker, zero-SSD in-RAM probe (`probe-ram`), and `avc1` + `--force-keyframes-at-cuts` lazy YouTube storyboard/stream sniper (`CINECORE_YTDLP_COOKIES`).
- `crates/cinecore-vault` — `scdet` scene slicing, dense 2fps sampling, Whisper word/SRT & SigLIP2 GPU indexing, acoustic/optical-flow/eye-trace enrichment (`enrich-vault`), 5D Story Bible (`understand`), Unified Temporal Context Graph (`graph-index`), and `vault_inventory.md` generator (`inventory`).
- `crates/cinecore-solver` — 3-Vector beam search solver (`v_visual + v_temporal + v_story`), Eye-Trace & Directional Match Cut continuity, `compute_cut_on_action_offset_ms`, `macro_pacing_target_ms`, `SpeedProfile` selection, `VisualStrategy` decoupling, Hard-Sub/Streamer-PiP penalties, Content ID continuous-source guardrail, and zero-repeat constraints.
- `crates/cinecore-audio` — Voice prosody & breathing slice planner (`voice`), pure-Rust onset autocorrelation beat/downbeat tracker (`beats.rs`), 8-kind procedural Diegetic Foley Engine + bilingual EN/VI matching (`foley.rs`), lazy `Quote` stem separation, SFX pack generation, multi-mood BGM/J-cut design, and FFmpeg room-tone + 3-band Dynamic EQ sidechain BGM carving (`master.rs`).
- `crates/cinecore-gfx` — Chrome CDP HTML5/SVG/WebGL 1080p motion graphics renderer (`stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`, `parallax_25d`, `archival_frame`, `split_diptych`), `WordEvent` sync, and saliency-aware Ken Burns keyframes.
- `crates/cinecore-critic` — Multi-axis timeline critique (`audit`), Hard-Sub / PiP / Content ID / anti-slideshow guardrails, and structured timeline patch executor (`patches.rs`).
- `crates/cinecore-export` — Full 13-track CapCut Desktop 9.x project generator (`V1`–`V5`, `T1`–`T3`, `A1`–`A5`) with CapCut `curve_speed` ramps, `best_in_offset_ms` action entry, non-overlapping `FoleyCue` export on `A3`, auto `--studio-visuals` (`color_match` + `parallax_25d` + `archival_frame`), breathing `A1_Voiceover` + room-tone on `A5`, `--separate-quote-stems`, `--master-audio`, and `root_meta_info.json` registration.
- `crates/cinecore-cli` — Unified `cinecore` CLI & Studio UI (`init`, `voice`, `hunt`, `hunt-v3`, `probe-ram`, `vault-ingest`, `enrich-vault`, `understand`, `graph-index`, `inventory`, `gfx`, `cut`, `edit-pack`, `refill`, `audit`, `preview-render`, `apply-patches`, `watch-critic`, `export`, `serve-ui`).
- `workers/` — GPU & CV workers (`deep_analyze.py` with HOG+profile ShotSize & Eye-Trace flow, `depth_parallax.py` using `Depth-Anything-V2-Small-hf`, `color_match.py` using `CIELAB` Reinhard Look Bible normalization, and `watch_critic.py` for autonomous multimodal/local patch screening).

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

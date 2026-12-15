# CineCore v0.8.1

CineCore builds editable 13-track CapCut Desktop projects from footage, photos, subtitles, narration and a music library. Rust owns the timeline, validation and export. Python workers handle media analysis, local synthesis and review. The examples below use PowerShell from the repository root.

[All 68 commands](docs/CLI.md) · [Hướng dẫn đạo diễn](.agent/skills/cinecore-director/SKILL.md) · [Architecture](ARCHITECTURE.md) · [Version history](docs/HISTORY.md) · [Configuration](.env.example)

## Run an offline example

Use a current stable Rust toolchain, Python 3.11 or 3.12, and FFmpeg with ffprobe on PATH. The composite preview was tested with FFmpeg 8, libass, libvpx and libx264. The HTML renderer needs Chrome or Edge. The base test creates its own audio, SRT, two videos and three stills. It does not touch the editor library or call a hosted model.

```powershell
python -m venv .venv
$py = (Resolve-Path .\.venv\Scripts\python.exe).Path
$env:CINECORE_PYTHON = $py
$env:PYTHONUTF8 = "1"
& $py -m pip install -e ".[test]"
cargo build --locked --release --bin cinecore
$cc = (Resolve-Path .\target\release\cinecore.exe).Path
& $cc --version
$demo = ".\projects\demo"
& $py tests\golden_e2e.py --cli $cc --out $demo
```

Use a fresh `$demo` directory for each run. The test compares track order, material references, timeline copies, draft metadata, contiguous V1 timing and the final duration. Add real graphics to the same example and inspect the exported project.

```powershell
$p = "$demo\top15_docu"
& $cc export --solved "$p\solved.json" --vault "$p\vault.json" --out-dir "$p\studio" --drafts-root "$demo\drafts" --draft-name Studio --register-in-capcut --gfx-batch docs\scenes.json --captions --master-audio
& $cc draft-preview --draft "$demo\drafts\Studio" --out "$demo\review.mp4"
& $cc video-read --video "$demo\review.mp4" --srt "$demo\media\script.srt" --out-dir "$demo\review"
```

`--drafts-root` points to an isolated library here. `--register-in-capcut` adds a record to **that library's** index. Close CapCut before using the default desktop library. Keep the source media and generated assets in place. Existing names receive a suffix such as `_v2`. The exporter checks the index for concurrent changes before publishing it.

## Select a Python environment

The base installation supplies the media utilities. For all general-purpose worker groups, use `& $py -m pip install -r requirements.txt`. To install selected groups use `& $py -m pip install -e ".[crawler,audio-pro,review]"`. Keep the checkout next to the CLI and run commands from its root.

| Group | Used for |
| --- | --- |
| Base | Draft previews, measurements, image processing and model installation |
| `vision-gpu` | PyTorch, Transformers, faster-whisper, ONNX Runtime and InsightFace. Choose PyTorch wheels compatible with your hardware. |
| `crawler` | yt-dlp, article extraction, OCR bindings and optional browser crawling |
| `audio-pro` | Optional librosa beat analysis |
| `review` | Local MCP server and optional Ollama client |
| `test` | Pytest and Ruff |

Models, system executables and rights to recordings are separate. Install Tesseract for OCR and set `CINECORE_REQUIRE_OCR=1` to reject unverified candidates. Full visual scoring needs a local SigLIP checkpoint. Depth estimation uses cached weights or OpenCV. For optional model setup see `workers/depth_parallax.py --help`. Demucs and SAM2 are optional. [Recorded SFX](assets/sfx/README.md) have a separate manifest and installer.

## Bring your own project

Start with `init --project-dir ... --topic ... --title ... --srt ... --voice ...`. Review the generated blueprint and point its source manifest at authorized media. Run `vault-ingest --manifest ... --vault-dir ...` to analyze the media. Then use `cut --blueprint ... --vault ... --out ...` followed by `validate --solved ... --vault ... --strict`. Keep the same style plugin throughout. List presets with `list-plugins`.

### Sources and face references

Typed `search_queries` can specify `q`, `kind`, `entity` and `era`. Examples of `kind` are `photo_celeb`, `photo_article`, `video_interview` and `video_broll`. Search text retains Vietnamese accents. An empty result is a request for better sources.

```powershell
& $cc ingest-urls --urls "$url" --cue "$cue" --slice-sec 12 --transcript-only --manifest "$p\sources.json" --media-dir "$p\media"
& $cc face-model --research
& $cc face-model
```

Set `$url` and `$cue` to a permitted video and a phrase from its transcript. Transcript-only mode selects a bounded 10–15 second video section from an indexed MP4 with range support. It fails when a reliable section is unavailable. The result is video-only and records `visual_verified=false`. Review the shot before approving it.

The research installer verifies the official buffalo_l ZIP, extracts only the two required ONNX files and records hashes. `CINECORE_FACE_DOWNLOAD=research` opts into installation on first use. For another licensed pack set `CINECORE_FACE_HOME` and `CINECORE_FACE_PACK`. Reference directories use normalized, lower-case names such as `reference_faces/đỗ_mỹ_linh/then/` and `now/`. Use one authorized subject per reference. The filter compares embeddings to the chosen reference set. It does not infer age. [InsightFace model terms](https://github.com/deepinsight/insightface/tree/master/python-package#license) limit the supplied models to non-commercial research.

### Local narration

Run F5-TTS in a separate environment. The following setup uses CPU wheels and the evaluation checkpoint. The installer checks byte counts and SHA-256 digests. An existing local file with the wrong digest stops installation.

```powershell
python -m venv .venv-f5
$f5 = (Resolve-Path .\.venv-f5\Scripts\python.exe).Path
& $f5 -m pip install --index-url https://download.pytorch.org/whl/cpu torch==2.8.0 torchaudio==2.8.0 torchvision==0.23.0
& $f5 -m pip install -r requirements-f5.txt
$env:CINECORE_F5_PYTHON = $f5
& $cc voice-f5 --research --check
& $cc voice-f5 --ref-audio .\reference.wav --ref-text "$referenceTranscript" --script .\script.srt --out .\voice.wav --out-srt .\voice.srt --device cpu
```

Use a 1–12 second recording you have permission to use and its exact transcript. New output paths are required. SRT input keeps the original timestamps, including silence. Plain UTF-8 paragraphs produce measured cue times. Supply `--ckpt-file`, `--vocab-file` and `--vocoder-dir` to use compatible local assets. Language quality depends on the checkpoint. The supplied [F5-TTS pretrained weights](https://github.com/SWivid/F5-TTS#license) are for non-commercial use.

### Music and dialogue

Store cleared music in `music_vault/<mood>/`. A sibling `track.music.json` can supply `mood`, `license` and `credit`. Index once, then reuse a track's `maps/<track_id>/audiomap.json`. Review licensing before publishing.

```powershell
& $py workers\music_index.py .\music_vault --librosa
& $cc hunt-bgm --music-index .\music_vault\music_vault.json --mood nostalgic --climax-ms 52000
& $cc dialogue-montage --source .\film.mkv --srt .\film.srt --music-map "$map" --project-dir .\projects\tribute --plugin tstudio_tribute --title "Across the Fog" --quotes 12
```

Set `$map` to the selected audio map. Dialogue montage builds a blueprint, vault and solved timeline directly from the film and subtitles. Music phrases and hard stops guide quote placement, J-cuts, tails and pauses. A declared center channel enables FFmpeg dialogue extraction. A stereo source requires a different separation path. Check the resulting mix by ear.

### Graphics and local review

- `--auto-gfx` produces opening and section titles when eligible. `--gfx-batch` accepts a JSON array such as [scenes.json](docs/scenes.json). Use `--gfx-plan` for previously rendered assets.
- A scene starts inside the referenced beat. Scene times are absolute milliseconds. Word times are offsets within the scene. Image paths are relative to the JSON file. Use 8–60 fps and 400–30000 ms per scene. Scenes may not overlap. Opaque scenes use MP4 and transparent ones use VP9 WebM.
- `--captions` adds editable T3 narration. Karaoke occupies V5 and suppresses duplicate T3 subtitles. `--max-render` caps V5 rendering and studio still animation separately. Zero disables new renders of those kinds. `--studio-visuals` adds color matching and eligible still animations. `CINECORE_FAST_GFX=1` speeds up opaque capture and samples studio still animation at 12 fps.
- `draft-preview` composites CineCore V1–V5, text, scale and position keyframes, fades and mixed A1–A5. `--proxy` renders V1 and audio. The preview approximates transitions and speed interpolation. Check final typography, motion and alpha in the desktop editor.
- `video-read` generates up to 16 timed frames, audio metrics, a rhythm chart and supplied subtitle text. Limit overview windows to 420 seconds. Zoom supports up to 5 seconds at 8–15 fps. `--refine-ms` inspects movement and audio near a proposed cut.
- `& $py workers\video_read_mcp.py --root $demo` starts the stdio MCP server. Call `cinecore_video_read` with project-relative paths. The server writes review results under `.cinecore-review`. It does not modify source media.
- `watch-critic --targeted --backend local --apply false` reviews selected windows without applying edits. Add `--video` to inspect a completed preview. For a locally installed Ollama model, use `--backend ollama --model <name>`. Text-only models receive timing and measurements. Image review requires a vision-capable model.

## Verification

Use the full worker environment for the complete test suite. The commands below operate on fixtures and temporary draft libraries.

```powershell
cargo test --workspace --locked
& $py -m pytest -q tests
& $py tests\batch_e2e.py $cc
& $py tests\gfx_smoke.py $cc .\projects\gfx-smoke
& $py tests\mcp_smoke.py "$demo\media" one.mp4
& $py tools\cli_reference.py $cc --check
```

See [the acceptance notes](docs/ACCEPTANCE.md) for coverage and limitations. Model weights, third-party audio and private projects are excluded from Git. See [the repository notice](LICENSE) for usage rights.

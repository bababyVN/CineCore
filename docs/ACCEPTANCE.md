# CineCore v0.8.1 acceptance notes

These measurements describe a Windows CPU run. Fixtures use generated media, original illustrations, synthetic narration, test signals and local sound effects. Model assets and recordings are absent from the repository.

## Repeatable checks

- `cargo test --workspace --locked` passed 111 tests. `python -m pytest -q tests` passed 24 tests. The Python suite includes corrupt downloads, full-response rejection, gallery updates, invalid SRT, waveform validation and editorial locks.
- `tests/cli_compat.py` compared a build of `4c6ac47` with this CLI. All 61 earlier subcommands and 443 earlier flags remained present. `tools/cli_reference.py` found 68 commands.
- `tests/golden_e2e.py` exported a 20-second draft. The ordered track and timestamp signature matched the baseline. This comparison excludes random IDs, paths and creation dates.
- `tests/batch_e2e.py` rendered real title and transparent caption graphics. It checked invalid scene timing, cache reuse, name collisions, zero render limits pixel differences between the proxy and composite, and all 600 frame timestamps across mixed input color matrices.
- `tests/gfx_smoke.py` decoded seven 1920×1080 renders and checked the word marker. Subject extraction used the CPU fallback. `tests/mcp_smoke.py` tested the stdio handshake, two images and rejection of a path outside the configured root.
- A separate 20-second run with `--studio-visuals --master-audio --auto-gfx --captions` took 59.3 seconds using the default render settings. Three stills used parallax with OpenCV depth. This timing depends on hardware, caches and source duration.

## Longer projects

Four projects were tested in a single isolated CapCut library. All contained 13 tracks. Preview output was H.264, 1280×720 at 30 fps with stereo AAC at 48 kHz. Measurements were taken on the encoded MP4.

| Preset | Seconds | V1 shots | V5 assets | Editable T3 | LUFS-I | dBTP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `phephim_recap` | 60 | 15 | 4 | 15 | −16.12 | −1.86 |
| `top15_docu` | 60 | 15 | 4 | 15 | −15.70 | −1.99 |
| `tstudio_tribute` | 100 | 61 | 4 | 12 | −17.20 | −1.92 |
| `investigative_news` | 60 | 15 | 5 | 15 | −15.22 | −1.99 |

The Tribute edit placed 15 dialogue clips 600 ms before the matching picture, with five 1.2-second tails and five one-second music stops. Three of its subtitles were transparent karaoke overlays. Riser ends matched the selected 52 or 92 second drops. The MP4s contained 8,400 frames in total. No clipped samples were reported by `video-read`.

## Model and network checks

The optional `tests/face_smoke.py` check requires installed ONNX weights. The official F5-TTS v1 Base model produced English PCM at 24 kHz from synthetic reference speech and preserved a supplied SRT interval. The four longer edits used offline synthetic speech, independent of the F5 test. A separate InsightFace check used the package's multi-face fixture at two detector resolutions. This does not validate real-world identity, age or Vietnamese voice quality.

A live test selected a 12.012-second 720p section by timed subtitles from a roughly 25-minute source. The indexed MP4 requested 2,192,352 of 170,342,327 media bytes. This excludes subtitle and metadata requests. The test recorded `visual_verified=false`. The local Ollama test used a text-only model.

## Remaining human checks

The four longer projects passed draft structure and preview checks. Opening these exact projects inside CapCut Desktop, reviewing native interpolation and fonts, clearing rights, and measuring Content ID or retention are separate steps. The tests make no claim about these outcomes.

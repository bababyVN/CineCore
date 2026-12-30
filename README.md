# CineCore v0.10.0

**[Tiếng Việt · Cài và làm video chỉ từ kịch bản](docs/START_HERE.vi.md)** · [Install or upgrade](docs/BEGINNER_INSTALL_PROMPT.md) · [Send your script](docs/BEGINNER_PRODUCTION_PROMPT.md)

<p align="center">
  <strong>Source-grounded video production for AI agents.</strong><br>
  A local-first source engine for choosing footage, timing cuts, shaping sound and keeping every decision reviewable.
</p>

<p align="center">
  <a href="https://www.youtube.com/watch?v=nrqTkDcdCsY"><img src="docs/showcase/youtube/v090.jpg" alt="Watch CineCore v0.9.0 on YouTube" width="920"></a>
</p>

<p align="center"><strong><a href="https://www.youtube.com/watch?v=nrqTkDcdCsY">▶ Watch CineCore v0.9.0 · 76 seconds</a></strong><br>
<a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4">Download the Full HD file</a></p>

<p align="center">
  <a href="README.vi.md">Tiếng Việt</a> ·
  <a href="https://github.com/bababyVN/CineCore/releases/tag/showcase-2026-12-18">Showcase release</a> ·
  <a href="docs/START_HERE.md">Start here for beginners</a> ·
  <a href="docs/RELEASE_0.10.0.md">v0.10.0 release notes</a> ·
  <a href="docs/STUDIO.md">Studio contract</a> ·
  <a href="docs/PRODUCTION_MODES.md">Production modes</a>
</p>

## Three more films

Click any card to stream it on YouTube. The repository keeps the thumbnails in `docs/showcase/youtube/` so the landing page remains readable even when YouTube changes its preview service.

<table>
  <tr>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=KO48yMx47tM"><img src="docs/showcase/youtube/those-who-stayed.jpg" alt="Those Who Stayed" width="300"></a><br><strong>Those Who Stayed</strong><br><sub>Tribute · 84 seconds</sub></td>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=fIlDTrIDh4g"><img src="docs/showcase/youtube/shot-that-moves.jpg" alt="The Shot That Moves" width="300"></a><br><strong>The Shot That Moves</strong><br><sub>Cinema essay · 81 seconds</sub></td>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=mTbZc0oQw2k"><img src="docs/showcase/youtube/market-street.jpg" alt="Market Street" width="300"></a><br><strong>Market Street</strong><br><sub>Historical essay · 80 seconds</sub></td>
  </tr>
</table>

## 3D showcases

These two references highlight 3D-driven visual direction and motion design. Click a card to stream it on YouTube.

<table>
  <tr>
    <td align="center" width="50%"><a href="https://www.youtube.com/watch?v=OpPFo6nZ2Pg"><img src="https://i.ytimg.com/vi/OpPFo6nZ2Pg/hqdefault.jpg" alt="Lines of Power 3D showcase" width="420"></a><br><strong>Lines of Power</strong><br><sub>3D / motion design · <a href="https://www.youtube.com/watch?v=OpPFo6nZ2Pg">Watch on YouTube</a></sub></td>
    <td align="center" width="50%"><a href="https://www.youtube.com/watch?v=8doBwYbroX0"><img src="https://i.ytimg.com/vi/8doBwYbroX0/hqdefault.jpg" alt="The Missing Bar 3D showcase" width="420"></a><br><strong>The Missing Bar</strong><br><sub>3D / motion design · <a href="https://www.youtube.com/watch?v=8doBwYbroX0">Watch on YouTube</a></sub></td>
  </tr>
</table>

## What CineCore does

CineCore is the production layer an AI agent can use after the creative brief is agreed. The agent supplies intent, audience, genre rules and hard decisions. CineCore turns that direction into a source-aware plan and keeps the evidence behind the edit.

- **Source discovery** builds a local index of candidate footage, documents, music and sound effects.
- **Scene selection** ties every visual proposition to an observed source window and a sentence or chapter.
- **Editorial timing** keeps action, evidence, quotes and graphics on their required clock while allowing measured emotional holds where the brief permits them.
- **Sound planning** checks voice timing, music mood and level data, then protects speech from SFX collisions.
- **Rights and provenance** store origin, attribution, status and SHA-256 for every release asset.
- **Release checks** return `PASS`, `REVIEW` or `BLOCK` instead of silently filling a missing beat.

CineCore is designed to be called by an agent. It records and enforces the plan. It does not replace the agent's creative direction or the operator's final review.

## What the v0.9.0 film proves

The hero film is the Orbit source-audit run. It is a measured local case study, rather than a claim about the whole Internet.

| Measure | Result |
| --- | ---: |
| Approved search queries | 12 |
| Ranked appearances | 524 |
| Distinct URLs after deduplication | 302 |
| Candidate videos selected for inspection | 24 |
| Source footage inspected | 23 min 1 s |
| Overview frames and zoom samples | 382 + 955 |
| Candidate windows inspected | 31 |
| Ranked windows after rejection | 28 |
| Final shots | 9 |
| Final picture | H.264, 1920×1080, 24 fps |
| Final sound | AAC stereo, 48 kHz, −14.9 LUFS |

Read the [Orbit audit](docs/showcase/orbit-audit.md) for the selection trail and its limitations. The run used local planning, public catalogues and local FFmpeg, Blender and audio tooling. It did not call a paid AI service.

## How a project moves through CineCore

```text
brief + script + word clock
              │
              ▼
local source index → observed candidate windows → agent decision
              │                                      │
              └──────── rights + hashes + notes ◄────┘
                                                       │
                                                       ▼
          Studio plan → check → export → draft preview
                                                       │
                                                       ▼
                 timeline · cue sheet · subtitles · audit
```

### The contracts

| Contract | It protects |
| --- | --- |
| Picture clock | A beat stays tied to its approved sentence, chapter and source time. |
| Evidence | A factual visual claim has an observed source window. |
| Voice clock | Transcript, speaker identity, accent and pronunciation remain measurable. |
| Music map | Mood, LUFS, peak, downbeats, phrases and hard stops are recorded. |
| Sound gate | SFX onset stays outside protected speech and approved gaps. |
| Rights record | Source origin, attribution, status and hash survive export. |
| Release gate | Unresolved source, timing, voice or rights decisions block the final export. |

## Production modes

The mode is the agent's effort budget. Every mode keeps evidence, rights, timing and release gates active.

| Mode | Best for | Planning target for a 30-minute project | Candidates / beat | Research / critique |
| --- | --- | ---: | ---: | ---: |
| **Max** | Hard research or one-off experiments with high value of information | 96M tokens, 160M soft ceiling | 32 / 10 alternatives | 6 / 6 passes, final review required |
| **XHigh** | Flagship films after adaptive routing | 48M tokens, 80M soft ceiling | 18 / 6 alternatives | 4 / 4 passes, final review required |
| **High** | Flagship films, difficult acting, contested facts | 24M tokens, 40M soft ceiling | 12 / 4 alternatives | 3 / 3 passes |
| **Medium** | A skilled individual's normal release | 6M tokens, 10M soft ceiling | 6 / 2 alternatives | 2 / 2 passes |
| **Low** | Clear beats and high-volume production | 1.2M tokens, 2M soft ceiling | 3 / 0 alternatives | 1 / 1 pass |

These are planning budgets, not provider invoices. Local indexing, ASR, frame inspection and rendering sit outside the model-context figure. See the [full mode guide](docs/PRODUCTION_MODES.md).

## Quick start

If you are new to video production, start with [Start here](docs/START_HERE.md).
You can give the agent only a script. It will discuss the intent, ask before public source
search, build a grounded plan and iterate on a workprint without requiring a footage library.

### Requirements

- Python 3.11 or newer
- Rust and Cargo with the locked workspace dependencies
- Node.js for the MCP server
- FFmpeg for media stages

### Install or update

Use the [same installation message](docs/BEGINNER_INSTALL_PROMPT.md) in Codex, Claude Code or Antigravity. New projects start in High. For a manual installation use the official checkout and replace `<HOST>` with `codex`, `claude` or `antigravity`.

```text
python tools/install.py --full --client <HOST>
```

Check `install-report.json` for status, the `binary` path and the active package. Full installation checks hardware, six local models including English Kokoro, SFX, the skill, MCP, text intake, frame search, scene reuse and missing searches late in a simulated 20-minute project. Verify the connection after reloading the app.

Build a reusable local evidence index before asking an agent to choose media:

```bash
<CINECORE_BIN> media-index \
  --input /path/to/media \
  --out /path/to/media/.cinecore/media_index.json
```

The index covers video, audio and images, stores hashes and stream facts, and
reuses unchanged files. Media stays local during this stage.

### From a script to real footage

Give your agent the [English production prompt](docs/BEGINNER_PRODUCTION_PROMPT.md) or [prompt tiếng Việt](docs/BEGINNER_PRODUCTION_PROMPT.vi.md). Studio plans the queries. The agent runs approved searches, registers actual clips, and checks the exact windows before editing.

- **Find.** Review `video-queries.json` and run `studio-discover` with a local catalog or authorized `--online` searches. Check each minute and resume with revised public phrases for missing beats. A URL is only a lead.
- **Acquire.** Run `studio-acquire` on a local folder or on individually cleared picks. Attach successful batches in `studio.json`, use `studio-find` and compare the actual actions, including rejected alternatives. [See the workflow and JSON fields](docs/FOOTAGE.md).
- **Verify.** `media_mix` reports footage, stills, graphics and unresolved **duration**. Studio blocks export below the agreed footage target, 80% by default overall and per minute. A declared still or title card inside an MP4 contributes zero footage.

Run the metadata example with a fresh output directory. This fixture has two video shots and one four-second chart. Its explicit 55% threshold is specific to the example.

```bash
<CINECORE_BIN> studio-plan \
  --project-dir examples/studio \
  --out-dir .local/studio-plan

<CINECORE_BIN> studio-check \
  --project-dir examples/studio \
  --solved .local/studio-plan/solved.json
```

Windows uses `target\\release\\cinecore.exe` for the binary path. The planner and checker do not decode media, call a model or search the web by default. Media inspection, ASR, online discovery and export are explicit stages.

## Agent integration

CineCore includes an MCP server for agents that can run local processes.

```text
command: node
args:    mcp/cinecore-mcp.mjs
env:     CINECORE_HOME=<checkout>
         CINECORE_MCP_MODE=studio
```

The default plan profile removes `OPENAI_API_KEY` and `GEMINI_API_KEY` from child processes. Cloud AI is opt-in through an explicit environment setting. `plan` exposes planning and checks. `all` adds the legacy tools and export stages.

## Cost and local operation

- Rust planning, hashing, checks and timeline solving run locally.
- The showcase voice uses local Kokoro inference.
- Blender, FFmpeg, Pillow, OpenCV, SciPy and SoundFile handle local motion, mix and export.
- No paid search API, audience telemetry or fixed token percentage is required for the included examples.
- Actual cost depends on source volume, local models, GPU, storage and render time.

## Boundaries that stay visible

CineCore can make a traceable, carefully authored cut. It cannot independently guarantee taste, factual completeness, legal clearance or audience response. A source that is available can still be artistically wrong. A beautiful frame can still fail the story. Those cases remain visible to the agent and operator.

The showcase is evidence of a working workflow. It is not a guarantee that every unattended project will reach studio quality.

## Documentation

- [Studio contract](docs/STUDIO.md)
- [CLI reference](docs/CLI.md)
- [Production modes](docs/PRODUCTION_MODES.md)
- [ROI roadmap](docs/ROADMAP_ROI.vi.md)
- [MCP server](mcp/README.md)
- [Showcase demos](docs/demos/README.md)
- [Orbit source audit](docs/showcase/orbit-audit.md)
- [Acceptance boundaries](docs/ACCEPTANCE.md)
- [Beginner installation prompt](docs/BEGINNER_INSTALL_PROMPT.md)
- [All-in-one installation prompt](docs/INSTALL_ALL_PROMPT.md)
- [Prompt cài đặt cho người mới](docs/BEGINNER_INSTALL_PROMPT.vi.md)
- [Prompt all-in-one cài toàn bộ CineCore](docs/INSTALL_ALL_PROMPT.vi.md)
- [Beginner 20–30 minute production prompt](docs/BEGINNER_PRODUCTION_PROMPT.md)
- [Prompt sản xuất video 20–30 phút cho người mới](docs/BEGINNER_PRODUCTION_PROMPT.vi.md)

## Rights and license

NASA footage is attributed and presented without implying NASA endorsement. The archival films and the San Francisco material retain the rights stated in their source manifests. Audio samples and voices retain their own licenses. Check the manifest before redistribution or commercial use.

The CineCore source tree currently has no open-source license. See [LICENSE](LICENSE) and the asset manifests before copying or redistributing code or media.

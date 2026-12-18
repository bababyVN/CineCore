# CineCore

<p align="center">
  <img src="docs/showcase/cinecore-showcase-poster.png" alt="CineCore showcase poster" width="920">
</p>

<p align="center">
  <a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4"><img src="docs/showcase/orbit-demo-thumbnail.jpg" alt="Watch CineCore source search, scene selection and editing demo" width="920"></a>
</p>

<p align="center"><strong><a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4">▶ Watch the 76-second CineCore source-to-edit demo</a></strong></p>

## Watch on YouTube

Click a thumbnail to stream the showcase on YouTube without downloading a local MP4. The duplicate Market Street URL was kept as one card.

<table>
  <tr>
    <td align="center"><a href="https://www.youtube.com/watch?v=nrqTkDcdCsY"><img src="https://i.ytimg.com/vi/nrqTkDcdCsY/hqdefault.jpg" alt="CineCore v0.9.0" width="300"></a><br><strong>CineCore v0.9.0</strong></td>
    <td align="center"><a href="https://www.youtube.com/watch?v=KO48yMx47tM"><img src="https://i.ytimg.com/vi/KO48yMx47tM/hqdefault.jpg" alt="Those Who Stayed" width="300"></a><br><strong>Those Who Stayed</strong></td>
  </tr>
  <tr>
    <td align="center"><a href="https://www.youtube.com/watch?v=fIlDTrIDh4g"><img src="https://i.ytimg.com/vi/fIlDTrIDh4g/hqdefault.jpg" alt="The Shot That Moves" width="300"></a><br><strong>The Shot That Moves</strong></td>
    <td align="center"><a href="https://www.youtube.com/watch?v=mTbZc0oQw2k"><img src="https://i.ytimg.com/vi/mTbZc0oQw2k/hqdefault.jpg" alt="Market Street" width="300"></a><br><strong>Market Street</strong></td>
  </tr>
</table>


<p align="center"><strong>Local-first editorial control for source-grounded video.</strong><br>
CineCore turns an agent's creative brief into a reviewable plan of shots, timing, sound, provenance and release checks.</p>

<p align="center">
  <a href="#showcase">Showcase</a> · <a href="#how-it-works">How it works</a> · <a href="#quick-start">Quick start</a> · <a href="#design-boundaries">Design boundaries</a> · <a href="README.vi.md">Tiếng Việt</a>
</p>

> CineCore is an editing and source engine. An AI agent supplies intent, constraints and difficult decisions. CineCore materializes the plan, checks its contracts and records what happened. It does not promise that an automated render is a masterpiece.

## Showcase

The showcase is an inspectable set of English shorts created for this repository. The films use local Kokoro voice synthesis, locally authored scores and effects, public-domain archival footage, NASA media with attribution, and original 3D motion design.

| Film | Form | What it demonstrates |
| --- | --- | --- |
| **An Orbit of Light** | 76 s, 1920×1080, 24 fps | A complete CineCore source-audit case study and an English reconstruction of the original Orbit film |
| **Lines of Power** | 78 s, original 3D | A fictional 25-voter map that makes boundary effects visible |
| **The Missing Bar** | 78 s, original 3D | A physical explanation of shrinkflation using weight and unit price |
| **Market Street** | 80 s, archive essay | Before and after views of San Francisco, 1906 |
| **Close to Transport** | 81 s, comedy remix | A new English narration and score for One Week (1920) |
| **The Shot That Moves** | 81 s, cinema essay | How placing the same close-up at a different point changes its meaning |
| **Those Who Stayed** | 83.5 s, tribute | NASA Artemis I footage shaped around the people and work behind the launch |

The MP4 files and subtitles are attached to the CineCore Short Films release at https://github.com/bababyVN/CineCore/releases/tag/showcase-2026-12-18. The release includes a provenance manifest for every film. Historical and NASA material keeps its original limitations. The 1906 aftermath transfer is visibly lower resolution, and the presentation preserves that fact.

<p align="center">
  <img src="docs/showcase/source-map.jpg" alt="CineCore archive source contact sheet" width="48%">
  <img src="docs/showcase/engineering-sources.jpg" alt="CineCore NASA source contact sheet" width="48%">
</p>

### Production modes

High is for flagship or difficult beats. Medium is the default quality-per-token setting. Low is for clear, high-volume work. The mode changes research and critique effort while all grounding and release gates stay active. See [the full mode guide](docs/PRODUCTION_MODES.md). A labelled comparison video is attached to the release as `CineCore-Modes-Comparison-60s.mp4`.

### Orbit, measured end to end

The Orbit case study is a real local run, not a claimed corpus-size estimate.

- 12 search queries
- 524 ranked hits
- 302 distinct URLs
- Internet Archive 155, Wikimedia Commons 42, imported NASA catalog 105
- 24 NASA files sampled, 23 minutes 1 second of footage and 382 overview frames
- 31 candidate ranges inspected, 3 rejected and 28 ranked
- 9 final shots, 1 original score and 2 timed effects
- CineCore 0.9.0 studio-plan, studio-check, studio-export and draft-preview

The Orbit audit at outputs/CineCore-Orbit/KET-QUA.md contains the source counts, candidate decisions and limits. CineCore records observations and rights data, while the agent and operator remain responsible for editorial judgment.

## How it works

    brief + script + word clock
              │
              ▼
    local source index → observed candidate windows → agent decision
              │                                      │
              └──────── rights + hashes + notes ◄────┘
                                                       │
                                                       ▼
                 CineCore Studio plan → check → export → draft preview
                                                       │
                                                       ▼
                            timeline, cue sheet, subtitles, audit

### The contracts

- Picture clock keeps every beat contiguous and tied to the approved sentence or chapter.
- Evidence contract requires an observed source window for a factual visual claim.
- Voice clock checks transcript, speaker profile, accent, authorization and word timing.
- Music map requires measured LUFS, peak, energy, downbeats, phrases and hard stops.
- Sound gate rejects an effect when its onset overlaps protected speech or exceeds the approved gap.
- Rights record stores origin, attribution, status and SHA-256 for every source.
- Release gate blocks the final export while a source, voice, timing or rights decision is unresolved.

## Quick start

CineCore is local-first. A clean checkout can build the Rust CLI and install the Python workers.

    python tools/install.py --python-venv
    cargo build --locked --release --bin cinecore
    target/release/cinecore doctor

Plan and check a metadata project.

    target/release/cinecore studio-plan --project-dir examples/studio --out-dir .local/studio-plan
    target/release/cinecore studio-check --project-dir examples/studio --solved .local/studio-plan/solved.json

The default Studio planner reads project metadata. It does not silently search the web or upload media. Video inspection, ASR and rendering are explicit worker stages. See docs/STUDIO.md, docs/CLI.md and ARCHITECTURE.md.

## Agent boundary

CineCore is a tool used by an agent, similar to a source engine. The agent gives the project its genre rules, story intent, visual propositions, limits and decisions. CineCore chooses only within that locked scope, reports difficult cases and preserves the decision record. A person still needs to review the actual picture and sound before calling a release finished.

## Cost and models

- Rust planning, hashing, checks and timeline solving run locally.
- The showcase uses local Kokoro 82M English voice inference.
- Local Blender, FFmpeg, Pillow, OpenCV, SciPy and SoundFile handle motion, grading, mix and export.
- No paid search API, cloud model or audience telemetry is required for the included examples.
- Runtime cost depends on the machine, source volume and chosen local models. The repository does not claim a fixed token percentage or a guaranteed studio-equivalence score.

## Rights and credits

- NASA clips are used with source attribution and the NASA non-endorsement boundary.
- A Trip Down Market Street Before the Fire and the selected early films are public-domain archive files. Check the manifest before redistribution.
- VSCO-2-CE percussion and orchestral samples used in the showcase are CC0.
- Salamander Grand Piano samples are credited under CC BY 3.0.
- Kokoro weights are Apache-2.0. Voice selection remains subject to the model and voice documentation.
- CineCore itself currently has no open-source license in this repository. Do not assume that a source license also licenses CineCore code.

## Current limits

CineCore can make a traceable, carefully authored cut. It cannot independently guarantee taste, factual completeness, legal clearance or audience response. A source that is technically available can still be artistically wrong. A beautiful frame can still fail the story. Those cases remain visible to the agent and operator instead of being hidden behind a confident export.

## License

No license has been granted for the CineCore source tree. See the source and asset manifests before copying, redistributing or commercializing anything.

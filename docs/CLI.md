# CineCore CLI 0.10.0

The 108 commands below come from `cinecore --help`. Use `cinecore <command> --help` for defaults and allowed values.

Regenerate from the repository root after a release build with `python tools/cli_reference.py target/release/cinecore.exe`.

## analyze-prosody

Analyze voiceover energy/pauses and optionally snap DirectorBlueprint cuts to natural breath pauses.

`cinecore analyze-prosody [OPTIONS] --voice <VOICE> --out <OUT>`

`--voice` · `--out` · `--blueprint` · `--out-blueprint` · `--max-snap-ms` · `--min-clip-ms`

## apply-director-lock

Apply Antigravity VLM lock JSON (override picks, permanently reject dirty atoms, output missing checklist).

`cinecore apply-director-lock [OPTIONS] --solved <SOLVED> --vault <VAULT> --lock-json <LOCK_JSON>`

`--solved` · `--vault` · `--lock-json` · `--out-checklist`

## apply-patches

Apply structured critic_patches.json operations (insert_breather, adjust_pause, reject_and_reswap, shift_gfx_cue, set_visual_strategy).

`cinecore apply-patches [OPTIONS] --patches <PATCHES>`

`--patches` · `--blueprint` · `--solved` · `--gfx-plan` · `--vault` · `--out-blueprint` · `--out-solved` · `--out-gfx-plan`

## audio-audit

Audit a master audio file for loudness-adjacent safety checks.

`cinecore audio-audit --input <INPUT> --out <OUT>`

`--input` · `--out`

## audio-review-packet

Export compact audio clips and a multimodal review prompt for an agent that can listen.

`cinecore audio-review-packet [OPTIONS] --input <INPUT> --out <OUT>`

`--input` · `--plan` · `--out` · `--mode`

## audio-strategy

Recommend a source-control or independent audio path from measured local media.

`cinecore audio-strategy --input <INPUT> --out <OUT>`

`--input` · `--out`

## audit

Audit a rough cut and render an image strip with a waveform.

`cinecore audit [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--plugin` · `--plugins-dir` · `--out-dir` · `--sound-plan` · `--gfx-plan` · `--threshold`

## build-sfx-pack

Generate/verify clean procedural studio Micro-SFX WAV pack (respecting existing custom files).

`cinecore build-sfx-pack [OPTIONS]`

`--out-dir`

## catalog-import

Import Archive/Wikimedia JSONL or Panda-70M/HD-VILA TSV/CSV metadata dumps into the Offline Catalog.

`cinecore catalog-import [OPTIONS] --input <INPUT>`

`--input` · `--kind` · `--global-dir`

## cdp-sniff

List images and video streams loaded by a public web page in Chromium.

`cinecore cdp-sniff [OPTIONS] --url <URL>`

`--url` · `--timeout` · `--out`

## cinematic-score

Render a phrase-based score from reviewed local samples.

`cinecore cinematic-score [OPTIONS] --out <OUT> --duration <DURATION>`

`--plan` · `--out` · `--duration` · `--mood` · `--sample-dir` · `--manifest`

## creative-layers

Validate voice timing and timed text/GFX constraints before rendering.

`cinecore creative-layers --input <INPUT> --out <OUT>`

`--input` · `--out`

## critique

Score edits and propose changes to weak shots.

`cinecore critique [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-json <OUT_JSON>`

`--solved` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--sound-plan` · `--gfx-plan` · `--threshold` · `--auto-refine` · `--out-json` · `--out-md`

## cut

Solve the timeline with optional director locks and music structure.

`cinecore cut [OPTIONS] --blueprint <BLUEPRINT> --vault <VAULT> --out <OUT>`

`--blueprint` · `--align-voice` · `--premixed` · `--word-timings` · `--music-map` · `--vault` · `--plugin` · `--plugins-dir` · `--out` · `--lock` · `--materialize-dir` · `--beam-width` · `--pad-sec` · `--cookies` · `--cookies-from-browser` · `--no-repace` · `--auto-pace` · `--refine-cuts` · `--rerank` · `--rerank-model` · `--style-dna`

## cutout-png

Segment subject into transparent RGBA PNG via GroundingDINO + SAM2.1 (+ GrabCut fallback).

`cinecore cutout-png [OPTIONS] --input <INPUT> --out <OUT>`

`--input` · `--out` · `--target` · `--border-px`

## dense-slice

On-Demand 2fps Dense Action Slicing inside a single FilmScene.

`cinecore dense-slice [OPTIONS] --bible <BIBLE> --vault <VAULT> --scene-id <SCENE_ID> --cue <CUE>`

`--bible` · `--vault` · `--scene-id` · `--cue` · `--max-clips`

## design-audio

Plan multi-track Pro Sound Design (dynamic BGM arc, music drops, risers, booms, shutters).

`cinecore design-audio [OPTIONS] --solved <SOLVED> --vault <VAULT> --out <OUT>`

`--solved` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--prosody` · `--sfx-dir` · `--out`

## design-gfx

Plan split screens, evidence cards, kinetic captions and punch-ins.

`cinecore design-gfx [OPTIONS] --solved <SOLVED> --vault <VAULT> --out <OUT>`

`--solved` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--prosody` · `--hunt-index` · `--render` · `--render-dir` · `--max-render` · `--out`

## detect-objects

Detect zero-shot objects on clean Vault atoms (GroundingDINO Tier 1), then rebuild graph + inventory.

`cinecore detect-objects [OPTIONS] --vault <VAULT>`

`--vault` · `--labels` · `--max-atoms`

## dialogue-montage

Build a four-act tribute blueprint, vault and solved edit from a local film, subtitles and audiomap.

`cinecore dialogue-montage [OPTIONS] --source <SOURCE> --srt <SRT> --music-map <MUSIC_MAP> --project-dir <PROJECT_DIR>`

`--source` · `--srt` · `--music-map` · `--bgm` · `--project-dir` · `--plugin` · `--plugins-dir` · `--title` · `--cue-ids` · `--quotes` · `--vault`

## doctor

Check installation paths and optional capabilities. No model loads, network or decoders.

`cinecore doctor`

## draft-preview

Render a local review MP4 with captions, overlays, motion keyframes and mastered audio.

`cinecore draft-preview [OPTIONS] --draft <DRAFT> --out <OUT>`

`--draft` · `--out` · `--height` · `--fps` · `--proxy` · `--max-seconds`

## edit-pack

Build a compact summary for contextual editing.

`cinecore edit-pack [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--out-dir` · `--batch-size` · `--top-k` · `--start-beat` · `--end-beat` · `--smart` · `--auto-accept-siglip`

## edit-plan

Inspect the editorial constraints and recording clock using JSON only.

`cinecore edit-plan [OPTIONS] <--blueprint <BLUEPRINT>|--solved <SOLVED>>`

`--blueprint` · `--solved` · `--vault` · `--manifest` · `--recording-ms` · `--agent-dir` · `--hunt-index` · `--cartridge` · `--prosody` · `--out` · `--strict`

## enrich-bible

Apply LLM/VLM character names & scene summaries into Story Bible and Vault atoms.

`cinecore enrich-bible --bible <BIBLE> --vault <VAULT> --enrichment <ENRICHMENT>`

`--bible` · `--vault` · `--enrichment`

## enrich-vault

Enrich clean Vault atoms with in-RAM acoustic tags, optical flow direction, and optional VLM OCR/action, then rebuild graph + inventory.

`cinecore enrich-vault [OPTIONS] --vault <VAULT>`

`--vault` · `--vlm-backend` · `--vlm-model` · `--max-atoms`

## export

Export a 13-track CapCut draft with optional V5 graphics, captions and mastered audio.

`cinecore export [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--plugin` · `--plugins-dir` · `--out-dir` · `--voice` · `--premixed` · `--gfx-plan` · `--gfx-batch` · `--auto-gfx` · `--captions` · `--draft-name` · `--drafts-root` · `--register-in-capcut` · `--max-render` · `--separate-quote-stems` · `--master-audio` · `--studio-visuals` · `--aspect` · `--theme` · `--pro-overlays` · `--kinetic-captions` · `--master-look` · `--arrange-bgm-stems` · `--export-xml`

## export-capcut

Export SolvedTimeline into CapCut Desktop 9.x draft.

`cinecore export-capcut [OPTIONS] --solved <SOLVED> --vault <VAULT>`

`--solved` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--draft-name` · `--register-in-capcut` · `--strict` · `--sound-plan` · `--gfx-plan` · `--separate-quote-stems` · `--master-audio` · `--studio-visuals` · `--aspect` · `--theme` · `--pro-overlays` · `--kinetic-captions` · `--master-look`

## export-xml

Export SolvedTimeline as FCP7 XML (DaVinci Resolve / Premiere Pro) + OpenTimelineIO (.otio).

`cinecore export-xml [OPTIONS] --solved <SOLVED> --vault <VAULT>`

`--solved` · `--vault` · `--gfx-plan` · `--out-xml` · `--out-otio`

## extract-style-dna

Extract Style DNA (pacing curves, shot ratios, warmth look) from a reference video (0 AI tokens).

`cinecore extract-style-dna --video <VIDEO> --out <OUT>`

`--video` · `--out`

## extract-web

Extract clean Markdown + captioned evidence images from any article URL or saved HTML via web_extract.py.

`cinecore extract-web [OPTIONS] --url <URL> --out <OUT>`

`--url` · `--html` · `--out`

## face-model

Check local InsightFace weights or install a verified research pack.

`cinecore face-model [OPTIONS]`

`--research` · `--home` · `--archive`

## factory-intake

Create a compact route manifest for an idea, script, song, footage file or folder.

`cinecore factory-intake [OPTIONS] --out <OUT>`

`--input` · `--idea` · `--out` · `--mode` · `--title`

## gfx

Render a named template or HTML scene into a motion graphics asset.

`cinecore gfx [OPTIONS]`

`--html` · `--template` · `--data` · `--out` · `--width` · `--height` · `--duration` · `--fps` · `--transparent` · `--aspect` · `--theme` · `--preview-strip` · `--preview-only` · `--gfx-plan` · `--beat-id` · `--start-ms` · `--word-events`

## global-search

Query the Global Compounding Vault (and optionally Offline Catalog dumps).

`cinecore global-search [OPTIONS] --query <QUERY>`

`--query` · `--global-dir` · `--max-results` · `--include-catalog`

## global-sync

Sync clean Vault atoms + sources into the Global Compounding Vault.

`cinecore global-sync [OPTIONS] --vault <VAULT>`

`--vault` · `--global-dir`

## graph-index

Build temporal links and contextual embeddings for a vault.

`cinecore graph-index [OPTIONS] --vault <VAULT>`

`--vault` · `--skip-story-gpu`

## hook-tournament

Run Pairwise A/B 30s Hook Tournament (renders hook_ab_sheet.jpg & hook_winner.json).

`cinecore hook-tournament [OPTIONS] --blueprint <BLUEPRINT> --vault <VAULT>`

`--blueprint` · `--vault` · `--out-dir` · `--backend` · `--model`

## hunt

Discover local and web media for a project.

`cinecore hunt [OPTIONS] --project-dir <PROJECT_DIR>`

`--project-dir` · `--query` · `--blueprint` · `--local-dir` · `--youtube-top` · `--no-whisper` · `--cookies` · `--cookies-from-browser` · `--promote-top` · `--drop-cache`

## hunt-bgm

Select indexed local music by mood and distance to the requested climax.

`cinecore hunt-bgm [OPTIONS]`

`--mood` · `--out-dir` · `--music-index` · `--climax-ms`

## hunt-gaps

Find extra sources for weak beats, update the vault and solve again.

`cinecore hunt-gaps [OPTIONS] --solved <SOLVED> --manifest <MANIFEST> --vault-dir <VAULT_DIR> --blueprint <BLUEPRINT> --cartridge <CARTRIDGE>`

`--solved` · `--manifest` · `--vault-dir` · `--blueprint` · `--cartridge` · `--media-dir` · `--siglip-threshold` · `--max-beats` · `--cookies` · `--cookies-from-browser` · `--no-video`

## hunt-sources

Hunt clean multi-tier sources (Local + Wikimedia/Wikipedia/Openverse/TMDB/Pexels + yt-dlp slices).

`cinecore hunt-sources [OPTIONS] --topic <TOPIC> --manifest <MANIFEST>`

`--topic` · `--manifest` · `--media-dir` · `--local-dir` · `--photos` · `--videos` · `--cookies` · `--cookies-from-browser` · `--no-video`

## hunt-v3

Find sources for a topic or entity, optionally using configured providers.

`cinecore hunt-v3 [OPTIONS] --out-index <OUT_INDEX>`

`--query` · `--search-plan` · `--query-offset` · `--blueprint` · `--solved` · `--siglip-threshold` · `--scope` · `--phase` · `--max-queries` · `--limit` · `--out-index` · `--materialize` · `--manifest` · `--media-dir` · `--max-photos` · `--max-videos` · `--min-short-side` · `--no-youtube` · `--no-sniff` · `--no-cluster-beats` · `--gap-fill` · `--no-cache` · `--article-url` · `--article-index` · `--seed-faces`

## index-film

Build a film story bible, cast clusters and scene sheets.

`cinecore index-film [OPTIONS] --vault <VAULT> --out-bible <OUT_BIBLE>`

`--vault` · `--out-bible` · `--sheets-dir` · `--srt` · `--film-title` · `--whisper-cache-dir` · `--max-scenes`

## ingest-urls

Ingest URLs. Use --transcript-only for a bounded, subtitle-matched MP4 section.

`cinecore ingest-urls [OPTIONS] --urls <URLS> --manifest <MANIFEST>`

`--urls` · `--cue` · `--scope` · `--phase` · `--manifest` · `--vault-dir` · `--media-dir` · `--slice-sec` · `--transcript-only` · `--cookies` · `--cookies-from-browser`

## init

Create a project directory, source manifest and starter or SRT-based blueprint.

`cinecore init [OPTIONS] --project-dir <PROJECT_DIR> --topic <TOPIC> --title <TITLE>`

`--project-dir` · `--topic` · `--title` · `--plugin` · `--plugins-dir` · `--srt` · `--voice` · `--bgm`

## inspect-clip

Sample timestamped frames and a waveform for clip review.

`cinecore inspect-clip [OPTIONS] --input <INPUT> --out <OUT>`

`--input` · `--start` · `--end` · `--fps` · `--out` · `--json`

## install-skill

Install a standalone CineCore Studio operator skill for another agent host.

`cinecore install-skill [OPTIONS]`

`--client` · `--skills-dir`

## inventory

Generate compact LLM-readable vault_inventory.md from VaultStore (+ optional StoryBible).

`cinecore inventory [OPTIONS] --vault <VAULT>`

`--vault` · `--bible` · `--out`

## list-plugins

List modular Style Plugins (cartridge + director rules + quote policy).

`cinecore list-plugins [OPTIONS]`

`--plugins-dir`

## master-program

Normalize the final audio mix to a local PCM WAV.

`cinecore master-program --input <INPUT> --out <OUT>`

`--input` · `--out`

## materialize-solved

Retrieve selected virtual atoms and update paths in the project vault.

`cinecore materialize-solved [OPTIONS] --solved <SOLVED> --vault <VAULT> --media-dir <MEDIA_DIR>`

`--solved` · `--vault` · `--media-dir` · `--pad-sec` · `--cookies` · `--cookies-from-browser`

## materialize-v3

Materialize & verify clean candidates from a UniversalHuntIndex JSON into manifest + media_dir.

`cinecore materialize-v3 [OPTIONS] --index <INDEX> --manifest <MANIFEST>`

`--index` · `--manifest` · `--media-dir` · `--max-photos-per-query` · `--max-videos-per-query` · `--min-short-side`

## media-index

Build one local evidence index for video, audio and image assets.

`cinecore media-index --input <INPUT> --out <OUT>`

`--input` · `--out`

## missing-report

Generate Human Missing-Source Checklist for beats below SigLIP threshold.

`cinecore missing-report [OPTIONS] --solved <SOLVED> --vault <VAULT>`

`--solved` · `--vault` · `--siglip-threshold` · `--out-md`

## plan-blueprint

Compile a DirectorBlueprint automatically from SRT (or Whisper-transcribe voice audio first).

`cinecore plan-blueprint [OPTIONS] --project-name <PROJECT_NAME> --video-title <VIDEO_TITLE> --cartridge <CARTRIDGE> --out <OUT>`

`--project-name` · `--video-title` · `--srt` · `--voice` · `--bgm` · `--cartridge` · `--out`

## polish-script

Run 2-pass Writer -> Harsh Editor script polish (No See-Say subtext + breather hooks).

`cinecore polish-script [OPTIONS] --blueprint <BLUEPRINT>`

`--blueprint` · `--out` · `--backend` · `--model`

## polish-v3

Run prosody, sound, graphics and editorial review before CapCut export.

`cinecore polish-v3 [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--voice` · `--hunt-index` · `--out-dir` · `--draft-name` · `--drafts-root` · `--register-in-capcut` · `--max-render` · `--threshold` · `--no-refine`

## preview-render

Render a review MP4 with the exported layers, trims and soundtrack, plus an optional beat HUD.

`cinecore preview-render [OPTIONS] --solved <SOLVED> --vault <VAULT> --out <OUT>`

`--solved` · `--vault` · `--out` · `--gfx-plan` · `--fps` · `--height` · `--no-hud` · `--max-seconds`

## probe-ram

Evaluate frames from remote MP4 or M3U8 sources in memory.

`cinecore probe-ram [OPTIONS] --urls <URLS> --topic <TOPIC>`

`--urls` · `--topic` · `--cue` · `--min-short-side`

## produce

1-Command Pro Production Pipeline: init -> polish -> seed-faces -> hunt-v3 -> vault-ingest -> cut -> targeted watch-critic -> CapCut + XML export.

`cinecore produce [OPTIONS] --project-dir <PROJECT_DIR>`

`--project-dir` · `--topic` · `--title` · `--plugin` · `--plugins-dir` · `--srt` · `--voice` · `--align-voice` · `--word-timings` · `--auto-bgm` · `--premixed` · `--bgm` · `--media-dir` · `--style-dna` · `--auto-hunt` · `--seed-faces` · `--rerank` · `--backend` · `--aspect` · `--theme` · `--master-look` · `--arrange-bgm-stems` · `--export-xml` · `--register-in-capcut` · `--editorial-strict` · `--render-review` · `--review-height`

## production-mix

Mix approved voice, music, SFX and room tone with dialogue ducking and QC.

`cinecore production-mix --plan <PLAN> --out <OUT>`

`--plan` · `--out`

## promote-internet

Promote Filter-1 winning Internet videos into first-class scdet (threshold=11) + 5-frame 1.0fps Salience sources.

`cinecore promote-internet [OPTIONS] --vault <VAULT>`

`--vault` · `--blueprint` · `--source-ids` · `--top` · `--in-ram` · `--no-ram` · `--drop-cache` · `--max-shots` · `--no-whisper` · `--out-bible` · `--sheets-dir` · `--cookies` · `--cookies-from-browser`

## quality-loop

Run bounded render, critic and safe audio-policy patches until the mix passes.

`cinecore quality-loop [OPTIONS] --plan <PLAN> --out <OUT>`

`--plan` · `--out` · `--max-iterations` · `--min-score` · `--mode`

## quote-stem

Extract dialogue from the center channel or use a stereo fallback.

`cinecore quote-stem [OPTIONS] --input <INPUT> --out <OUT>`

`--input` · `--start-ms` · `--duration-ms` · `--out` · `--reverb`

## reference-compare

Compare a candidate workprint with a local reference Style DNA report (0 AI tokens).

`cinecore reference-compare [OPTIONS] --reference <REFERENCE> --candidate <CANDIDATE> --out <OUT>`

`--reference` · `--candidate` · `--out` · `--mode`

## refill

Fill weak or missing beats and write a report.

`cinecore refill [OPTIONS] --solved <SOLVED> --blueprint <BLUEPRINT> --vault <VAULT> --project-dir <PROJECT_DIR>`

`--solved` · `--blueprint` · `--vault` · `--project-dir` · `--siglip-threshold` · `--max-queries` · `--promote-top` · `--no-whisper` · `--out-report` · `--cookies` · `--cookies-from-browser`

## render-proof

Render a proof timeline for review.

`cinecore render-proof --solved <SOLVED> --vault <VAULT> --out-jpg <OUT_JPG>`

`--solved` · `--vault` · `--out-jpg`

## render-vlm-sheets

Render batch contact sheets (Top 5 candidates [A..E] per beat) for Antigravity VLM picture lock.

`cinecore render-vlm-sheets [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--out-dir` · `--rows-per-sheet` · `--only-priority`

## run-project

Plan, search, ingest, solve, refill gaps and export a CapCut draft.

`cinecore run-project [OPTIONS] --project-dir <PROJECT_DIR> --topic <TOPIC> --video-title <VIDEO_TITLE> --cartridge <CARTRIDGE>`

`--project-dir` · `--topic` · `--video-title` · `--srt` · `--voice` · `--bgm` · `--local-dir` · `--cartridge` · `--draft-name` · `--no-video-hunt`

## scout-video

Inspect available YouTube storyboards and transcripts before selecting sections.

`cinecore scout-video [OPTIONS] --query <QUERY> --out-dir <OUT_DIR>`

`--query` · `--top` · `--max-sheets` · `--out-dir` · `--cookies` · `--cookies-from-browser`

## see

Render candidate contact sheets for review.

`cinecore see [OPTIONS] --out <OUT>`

`--mode` · `--solved` · `--vault` · `--out` · `--rows-per-sheet` · `--only-priority` · `--input` · `--start` · `--end` · `--fps`

## seed-faces

Auto-seed clean reference portraits into reference_faces/ via Wikipedia, Wikimedia & optional TMDB.

`cinecore seed-faces [OPTIONS]`

`--entity` · `--era` · `--blueprint` · `--out-dir` · `--max-photos`

## serve-ui

Start the local Director Studio web UI for a solved project.

`cinecore serve-ui [OPTIONS] --solved <SOLVED> --vault <VAULT>`

`--solved` · `--vault` · `--blueprint` · `--manifest` · `--cartridge` · `--cartridges-dir` · `--media-dir` · `--addr`

## sniff-url

Extract article evidence and media candidates from a public web page.

`cinecore sniff-url [OPTIONS] --url <URL> --out <OUT>`

`--url` · `--query` · `--scope` · `--phase` · `--out` · `--manifest` · `--media-dir` · `--max-photos`

## sniper-clip

Retrieve a timed section and optionally register it in a source manifest.

`cinecore sniper-clip [OPTIONS] --url <URL> --start <START> --end <END> --out <OUT>`

`--url` · `--start` · `--end` · `--out` · `--manifest` · `--scope` · `--phase` · `--title` · `--vault` · `--literal` · `--vibes` · `--camera` · `--color-mood` · `--aesthetic` · `--intents` · `--cookies` · `--cookies-from-browser`

## solve

Solve optimal shot sequence using Rust Beam Search + CartridgeSpec or Style Plugin.

`cinecore solve [OPTIONS] --blueprint <BLUEPRINT> --vault <VAULT> --out <OUT>`

`--blueprint` · `--vault` · `--cartridge` · `--plugin` · `--plugins-dir` · `--out` · `--beam-width`

## sound-critic

Score a rendered soundtrack against its editorial sound plan.

`cinecore sound-critic [OPTIONS] --input <INPUT> --plan <PLAN> --out <OUT>`

`--bed` · `--mix-report` · `--input` · `--plan` · `--out`

## sound-editorial

Build an editorial sound spotting plan with intentional drops and action-locked SFX.

`cinecore sound-editorial --input <INPUT> --out <OUT>`

`--input` · `--out`

## sound-reel-bridge

Bind selected reel trims to local production sound candidates.

`cinecore sound-reel-bridge [OPTIONS] --plan <PLAN> --out <OUT>`

`--audition` · `--policy` · `--mode` · `--plan` · `--word-clock` · `--out`

## studio-acquire

Register local video files or fetch individually reviewed discovery picks into a fresh batch.

`cinecore studio-acquire [OPTIONS] --out-dir <OUT_DIR>`

`--local-dir` · `--discovery` · `--picks` · `--online` · `--out-dir` · `--max-file-mib` · `--max-total-mib`

## studio-check

Recompute the Studio gate from current project metadata. Nonzero on REVIEW or BLOCK.

`cinecore studio-check [OPTIONS] --project-dir <PROJECT_DIR>`

`--project-dir` · `--solved` · `--full` · `--beat` · `--minute`

Use `--minute N` to read that minute with two adjacent lines, each beat's status and comparison gap. It is a local review handoff and does not search the web.

## studio-discover

Query local catalogs or opt in to public metadata search for reviewed research jobs.

`cinecore studio-discover [OPTIONS] --plan <PLAN> --out <OUT>`

`--plan` · `--out` · `--catalog` · `--online` · `--language` · `--max-requests` · `--offset` · `--batch` · `--limit` · `--duration-minutes` · `--candidate-target` · `--sweep` · `--resume`

## studio-export

Recheck an approved plan, then build the editable CapCut draft, XML and OTIO.

`cinecore studio-export [OPTIONS] --project-dir <PROJECT_DIR> --solved <SOLVED> --out-dir <OUT_DIR>`

`--project-dir` · `--solved` · `--out-dir` · `--drafts-root` · `--register-in-capcut`

## studio-genres

List the built-in Studio genre policies as JSON.

`cinecore studio-genres`

## studio-guide

Print the machine-readable first-run Studio handoff for an AI agent.

`cinecore studio-guide [OPTIONS]`

`--project-dir` · `--topic`

## studio-index

Index local JSONL sources for later offline full-text retrieval.

`cinecore studio-index --input <INPUT> --catalog <CATALOG>`

`--input` · `--catalog`

## studio-init

Attach Studio to a blueprint or start from SRT, without reading media.

`cinecore studio-init [OPTIONS] --project-dir <PROJECT_DIR> --genre <GENRE> --intent <INTENT>`

`--project-dir` · `--genre` · `--mode` · `--min-video-percent` · `--intent` · `--srt` · `--title` · `--voice`

## studio-mcp

Expose only Studio tools over an optional local MCP stdio session.

`cinecore studio-mcp [OPTIONS]`

`--workspace` · `--profile`

## studio-modes

List the Max, XHigh, High, Medium and Low editorial effort policies.

`cinecore studio-modes`

## studio-plan

Choose witnessed shots and licensed cues, then write a local agent folder. Metadata only.

`cinecore studio-plan [OPTIONS] --project-dir <PROJECT_DIR>`

`--project-dir` · `--out-dir` · `--query-offset` · `--strict`

## studio-reel

Render an agent-authored frame-accurate local workprint with an optional cached picture edit.

`cinecore studio-reel [OPTIONS] --plan <PLAN> --out-dir <OUT_DIR>`

`--plan` · `--out-dir` · `--mode` · `--cache`

## studio-route

Route a Studio report to Low, Medium, High, XHigh or Max by measured risk.

`cinecore studio-route [OPTIONS] --report <REPORT>`

`--report` · `--out` · `--escalation-mode` · `--high-fraction` · `--low-fraction`

## studio-start

Start or resume a movie project without exposing CineCore internals.

`cinecore studio-start [OPTIONS] --project-dir <PROJECT_DIR>`

`--project-dir` · `--genre` · `--intent` · `--mode` · `--title` · `--srt` · `--voice` · `--min-video-percent`

## sync-check

Verify the final encode against source trims, picture timing and a local audio reference.

`cinecore sync-check [OPTIONS] --solved <SOLVED> --vault <VAULT> --program <PROGRAM>`

`--solved` · `--vault` · `--draft` · `--program` · `--reference` · `--compare-slices` · `--pictures` · `--tolerance` · `--out`

## tag-scene-card

Attach scene descriptions to vault atoms and update their review state.

`cinecore tag-scene-card --vault <VAULT> --cards-json <CARDS_JSON>`

`--vault` · `--cards-json`

## track-object

Run opt-in SAM2.1 video segmentation + bounding-box tracking (callout | spotlight | text_behind).

`cinecore track-object [OPTIONS] --video <VIDEO> --out-json <OUT_JSON>`

`--video` · `--start-ms` · `--duration-ms` · `--target` · `--mode` · `--label` · `--text-behind` · `--out-json` · `--out-video` · `--fps`

## understand

Index long-form footage and produce a story bible.

`cinecore understand [OPTIONS] --vault <VAULT> --out-bible <OUT_BIBLE>`

`--vault` · `--out-bible` · `--sheets-dir` · `--srt` · `--film-title` · `--whisper-cache-dir` · `--max-scenes` · `--enrichment`

## validate

Run strict timeline invariant audit (0ms drift, 0 repeats, Hero source integrity).

`cinecore validate [OPTIONS] --solved <SOLVED> --vault <VAULT>`

`--solved` · `--vault` · `--strict`

## vault-ingest

Slice curated sources via scdet & deep-analyze with Whisper + OpenCV + SigLIP2-So400m (incremental by default).

`cinecore vault-ingest [OPTIONS] --manifest <MANIFEST> --vault-dir <VAULT_DIR>`

`--manifest` · `--vault-dir` · `--model` · `--max-shots` · `--no-whisper` · `--force-rebuild`

## video-read

Generate local contact sheets and a synchronized audio chart, or refine a cut.

`cinecore video-read [OPTIONS] --video <VIDEO>`

`--video` · `--out-dir` · `--mode` · `--start-ms` · `--end-ms` · `--fps` · `--srt` · `--refine-ms`

## virtual-ingest

Index a video using storyboard images and SigLIP embeddings.

`cinecore virtual-ingest [OPTIONS] --query <QUERY> --vault-dir <VAULT_DIR>`

`--query` · `--top` · `--scope` · `--phase` · `--vault-dir` · `--max-sheets` · `--frames-per-atom` · `--model` · `--cookies` · `--cookies-from-browser`

## virtual-materialize

Retrieve selected sections from a virtual index into a cache and manifest.

`cinecore virtual-materialize [OPTIONS] --index <INDEX> --picks <PICKS> --manifest <MANIFEST>`

`--index` · `--picks` · `--manifest` · `--media-dir`

## virtual-search

Search web video metadata and transcripts.

`cinecore virtual-search [OPTIONS] --query <QUERY> --out <OUT>`

`--query` · `--out` · `--limit`

## voice

Transcribe or analyze narration and align cuts to breath pauses.

`cinecore voice [OPTIONS] --voice <VOICE> --blueprint <BLUEPRINT>`

`--voice` · `--blueprint` · `--out-prosody` · `--out-blueprint` · `--transcribe-srt` · `--words-out` · `--max-snap-ms` · `--min-clip-ms`

## voice-f5

Synthesize local narration from text or timed SRT with F5-TTS and an authorized reference voice.

`cinecore voice-f5 [OPTIONS]`

`--check` · `--research` · `--ref-audio` · `--ref-text` · `--text` · `--script` · `--out` · `--out-srt` · `--model` · `--ckpt-file` · `--vocab-file` · `--vocoder-dir` · `--home` · `--speed` · `--steps` · `--seed` · `--device` · `--ref-bank` · `--humanize` · `--hook-qc-n`

## voice-omni

Check or explicitly synthesize with an installed local OmniVoice model. No fine-tuning.

`cinecore voice-omni [OPTIONS] --model-dir <MODEL_DIR> --ref-audio <REF_AUDIO> --ref-text <REF_TEXT>`

`--check` · `--model-dir` · `--ref-audio` · `--ref-text` · `--text` · `--out` · `--device`

## watch-critic

Review a proxy or completed video and optionally apply editorial changes.

`cinecore watch-critic [OPTIONS] --solved <SOLVED> --vault <VAULT> --out-dir <OUT_DIR>`

`--solved` · `--vault` · `--blueprint` · `--gfx-plan` · `--plugin` · `--plugins-dir` · `--out-dir` · `--backend` · `--targeted` · `--model` · `--video` · `--max-seconds` · `--apply`

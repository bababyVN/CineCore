use crate::studio_ui::{serve_director_ui, StudioConfig};
use anyhow::{bail, Result};
use cinecore_audio::{
    analyze_voice_prosody, build_sound_design_plan, build_sound_design_plan_with_grid,
    detect_bgm_downbeats, ensure_sfx_pack, snap_blueprint_to_prosody, SoundDesignPlan,
    VoiceProsodyProfile,
};
use cinecore_critic::{
    apply_critic_patches, critique_and_refine, parse_critic_patches, CriticPatchOp,
    TimelineCritiqueReport,
};
use cinecore_export::{
    export_capcut_v9, export_capcut_v9_full, export_capcut_v9_studio, validate_solved_timeline,
    CapCutExportOptions,
};
use cinecore_gfx::{
    build_motion_gfx_plan, detect_image_focal_point, render_gfx_plan_assets,
    render_html_preview_strip, render_html_to_video, render_template_html, GfxStats, HtmlGfxCue,
    HtmlRenderOptions, MotionGfxPlan, WordEvent,
};
use cinecore_hunter::{
    build_virtual_internet_atoms, cdp_sniff_page_media, download_youtube_source_native,
    filter_ram_frames_with_gpu, hunt_blueprint, hunt_blueprint_with_history, hunt_universal,
    inspect_clip_filmstrip, load_article_index_candidates, materialize_index, norm_query_key,
    probe_url_in_ram, scout_youtube_storyboard, sniff_webpage, sniper_download_clip, stable_id,
    trim_local_clip_fast, verify_downloaded_media, HunterConfig, RamProbeConfig,
    UniversalHuntIndex,
};
use cinecore_ir::{
    compile_blueprint_from_srt, list_style_plugins, load_style_plugin, BeatTier, CartridgeSpec,
    DirectorBlueprint, DirectorIntent, FilmStoryBible, MediaAtom, MediaMode, SceneCard, SolvedNode,
    SolvedTimeline, SourceEntry, SourceManifest, VaultStore, VideoDigest,
};
use cinecore_solver::{detect_shot_chains, solve_sequence, ShotChainSuggestion};
use cinecore_vault::{
    analyze_atoms_gpu, build_deep_vault, build_temporal_context_graph, default_global_vault_dir,
    dense_2fps::dense_slice_scene_2fps,
    encode_blueprint_cues, enrich_vault_deep, generate_vault_inventory_md, import_offline_catalog,
    populate_story_embeddings, promote_internet_sources_to_scdet, python_gpu_exe,
    query_global_vault, query_offline_catalog, run_source_hunter,
    select_top_internet_sources_for_promotion,
    story_bible::{enrich_story_bible, index_film_to_story_bible},
    sync_project_to_global_vault, transcribe_voice_to_srt, transcribe_voice_to_srt_with_words,
    virtual_media::{virtual_materialize, virtual_search},
    worker_script_path,
};
use clap::{Parser, Subcommand};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

mod audit_support;
use audit_support::*;
mod project;
use project::*;
mod preview;
use preview::*;
mod edit_support;
use edit_support::*;
mod refill_support;
use refill_support::*;
mod analyze_prosody;
mod apply_director_lock;
mod apply_patches;
mod audit;
mod build_sfx_pack;
mod catalog_import;
mod cdp_sniff;
mod critique;
mod dialogue_montage;
mod draft_preview;
mod sync_check;
mod studio;
mod studio_workers;
mod face_model;
mod voice_f5;
mod cut;
mod edit_plan;
mod agent_folder;
mod cutout_png;
mod dense_slice;
mod design_audio;
mod design_gfx;
mod detect_objects;
mod edit_pack;
mod enrich_bible;
mod enrich_vault;
mod export;
mod export_capcut;
mod export_xml;
mod extract_style_dna;
mod reference_compare;
mod extract_web;
mod gfx;
mod global_search;
mod global_sync;
mod graph_index;
mod hook_tournament;
mod hunt;
mod hunt_bgm;
mod hunt_gaps;
mod hunt_sources;
mod hunt_v3;
mod index_film;
mod ingest_urls;
mod init;
mod inspect_clip;
mod inventory;
mod operator;
mod skill;
mod list_plugins;
mod master_program;
mod materialize_solved;
mod materialize_v3;
mod missing_report;
mod plan_blueprint;
mod polish_script;
mod polish_v3;
mod preview_render;
mod probe_ram;
mod produce;
mod music_choice;
mod promote_internet;
mod quote_stem;
mod refill;
mod render_proof;
mod render_vlm_sheets;
mod run_project;
mod scout_video;
mod seed_faces;
mod see;
mod serve_ui;
mod sniff_url;
mod sniper_clip;
mod solve;
mod tag_scene_card;
mod track_object;
mod understand;
mod validate;
mod vault_ingest;
mod video_read;
mod virtual_ingest;
mod virtual_materialize;
mod virtual_search;
mod voice;
mod watch_critic;
mod voice_omni;

#[cfg(test)]
mod tests;

#[derive(Parser)]
#[command(
    name = "cinecore",
    version,
    about = "CineCore — local-first video assembly and CapCut export"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List the built-in Studio genre policies as JSON.
    StudioGenres,
    /// List the Max, XHigh, High, Medium and Low editorial effort policies.
    StudioModes,
    /// Print the machine-readable first-run Studio handoff for an AI agent.
    StudioGuide(operator::Guide),
    /// Expose only Studio tools over an optional local MCP stdio session.
    StudioMcp(skill::Mcp),
    /// Start or resume a movie project without exposing CineCore internals.
    StudioStart(operator::Start),
    /// Install a standalone CineCore Studio operator skill for another agent host.
    InstallSkill(skill::Install),
    /// Check installation paths and optional capabilities. No model loads, network or decoders.
    Doctor,
    /// Index local JSONL sources for later offline full-text retrieval.
    StudioIndex(studio_workers::Index),
    /// Build one local evidence index for video, audio and image assets.
    MediaIndex(studio_workers::MediaIndex),
    /// Recommend a source-control or independent audio path from measured local media.
    AudioStrategy(studio_workers::AudioStrategy),
    /// Create a compact route manifest for an idea, script, song, footage file or folder.
    FactoryIntake(studio_workers::FactoryIntake),
    /// Audition English stock narration offline from approved plain text.
    StudioVoice(studio_workers::Voice),
    /// Mix approved voice, music, SFX and room tone with dialogue ducking and QC.
    ProductionMix(studio_workers::ProductionMix),
    /// Render a phrase-based score from reviewed local samples.
    CinematicScore(studio_workers::CinematicScore),
    /// Audit a master audio file for loudness-adjacent safety checks.
    AudioAudit(studio_workers::AudioAudit),
    /// Build an editorial sound spotting plan with intentional drops and action-locked SFX.
    SoundEditorial(studio_workers::SoundEditorial),
    /// Score a rendered soundtrack against its editorial sound plan.
    SoundCritic(studio_workers::SoundCritic),
    /// Bind selected reel trims to local production sound candidates.
    SoundReelBridge(studio_workers::SoundReelBridge),
    /// Export compact audio clips and a multimodal review prompt for an agent that can listen.
    AudioReviewPacket(studio_workers::AudioReviewPacket),
    /// Validate voice timing and timed text/GFX constraints before rendering.
    CreativeLayers(studio_workers::CreativeLayers),
    /// Run bounded render, critic and safe audio-policy patches until the mix passes.
    QualityLoop(studio_workers::QualityLoop),
    /// Render an agent-authored frame-accurate local workprint with an optional cached picture edit.
    StudioReel(studio_workers::Reel),
    /// Route a Studio report to Low, Medium, High, XHigh or Max by measured risk.
    StudioRoute(studio_workers::Route),
    /// Query local catalogs or opt in to public metadata search for reviewed research jobs.
    StudioDiscover(studio_workers::Discover),
    /// Register local video files or fetch individually reviewed discovery picks into a fresh batch.
    StudioAcquire(studio_workers::Acquire),
    /// Find actions inside local videos. Save ranked frame sheets for inspection.
    StudioFind(studio_workers::Find),
    /// Attach Studio to a blueprint or start from SRT, without reading media.
    StudioInit(studio::Init),
    /// Choose witnessed shots and licensed cues, then write a local agent folder. Metadata only.
    StudioPlan(studio::Plan),
    /// Recompute the Studio gate from current project metadata. Nonzero on REVIEW or BLOCK.
    StudioCheck(studio::Check),
    /// Recheck an approved plan, then build the editable CapCut draft, XML and OTIO.
    StudioExport(studio::Export),
    /// Inspect the editorial constraints and recording clock using JSON only.
    EditPlan(edit_plan::Options),
    /// Synthesize local narration from text or timed SRT with F5-TTS and an authorized reference voice.
    VoiceF5(voice_f5::Options),
    /// Check or explicitly synthesize with an installed local OmniVoice model. No fine-tuning.
    VoiceOmni(voice_omni::Options),
    /// Check local InsightFace weights or install a verified research pack.
    FaceModel(face_model::Options),
    /// Render a local review MP4 with captions, overlays, motion keyframes and mastered audio.
    DraftPreview(draft_preview::Options),
    /// Verify the final encode against source trims, picture timing and a local audio reference.
    SyncCheck(sync_check::Options),
    /// Build a four-act tribute blueprint, vault and solved edit from a local film, subtitles and audiomap.
    DialogueMontage(dialogue_montage::Options),
    /// Normalize the final audio mix to a local PCM WAV.
    MasterProgram(master_program::Options),
    /// Extract dialogue from the center channel or use a stereo fallback.
    QuoteStem(quote_stem::Options),
    /// Generate local contact sheets and a synchronized audio chart, or refine a cut.
    VideoRead(video_read::Options),
    /// Compile a DirectorBlueprint automatically from SRT (or Whisper-transcribe voice audio first)
    PlanBlueprint(plan_blueprint::Options),
    /// Hunt clean multi-tier sources (Local + Wikimedia/Wikipedia/Openverse/TMDB/Pexels + yt-dlp slices)
    HuntSources(hunt_sources::Options),
    /// Find extra sources for weak beats, update the vault and solve again.
    HuntGaps(hunt_gaps::Options),
    /// Ingest URLs. Use --transcript-only for a bounded, subtitle-matched MP4 section.
    IngestUrls(ingest_urls::Options),
    /// Select indexed local music by mood and distance to the requested climax
    HuntBgm(hunt_bgm::Options),
    /// Slice curated sources via scdet & deep-analyze with Whisper + OpenCV + SigLIP2-So400m (incremental by default)
    VaultIngest(vault_ingest::Options),
    /// Solve optimal shot sequence using Rust Beam Search + CartridgeSpec or Style Plugin
    Solve(solve::Options),
    /// Run strict timeline invariant audit (0ms drift, 0 repeats, Hero source integrity)
    Validate(validate::Options),
    /// Export SolvedTimeline into CapCut Desktop 9.x draft
    ExportCapcut(export_capcut::Options),
    /// Render a proof timeline for review.
    RenderProof(render_proof::Options),
    /// Render batch contact sheets (Top 5 candidates [A..E] per beat) for Antigravity VLM picture lock
    RenderVlmSheets(render_vlm_sheets::Options),
    /// Apply Antigravity VLM lock JSON (override picks, permanently reject dirty atoms, output missing checklist)
    ApplyDirectorLock(apply_director_lock::Options),
    /// Generate Human Missing-Source Checklist for beats below SigLIP threshold
    MissingReport(missing_report::Options),
    /// Start the local Director Studio web UI for a solved project.
    ServeUi(serve_ui::Options),
    /// Plan, search, ingest, solve, refill gaps and export a CapCut draft.
    RunProject(run_project::Options),
    /// Build a film story bible, cast clusters and scene sheets.
    IndexFilm(index_film::Options),
    /// Apply LLM/VLM character names & scene summaries into Story Bible and Vault atoms
    EnrichBible(enrich_bible::Options),
    /// On-Demand 2fps Dense Action Slicing inside a single FilmScene
    DenseSlice(dense_slice::Options),
    /// List modular Style Plugins (cartridge + director rules + quote policy)
    ListPlugins(list_plugins::Options),
    /// Search web video metadata and transcripts.
    VirtualSearch(virtual_search::Options),
    /// Retrieve selected sections from a virtual index into a cache and manifest.
    VirtualMaterialize(virtual_materialize::Options),
    /// Find sources for a topic or entity, optionally using configured providers.
    HuntV3(hunt_v3::Options),
    /// Extract article evidence and media candidates from a public web page.
    SniffUrl(sniff_url::Options),
    /// Materialize & verify clean candidates from a UniversalHuntIndex JSON into manifest + media_dir
    MaterializeV3(materialize_v3::Options),
    /// Analyze voiceover energy/pauses and optionally snap DirectorBlueprint cuts to natural breath pauses
    AnalyzeProsody(analyze_prosody::Options),
    /// Generate/verify clean procedural studio Micro-SFX WAV pack (respecting existing custom files)
    BuildSfxPack(build_sfx_pack::Options),
    /// Plan multi-track Pro Sound Design (dynamic BGM arc, music drops, risers, booms, shutters)
    DesignAudio(design_audio::Options),
    /// Plan split screens, evidence cards, kinetic captions and punch-ins.
    DesignGfx(design_gfx::Options),
    /// Score edits and propose changes to weak shots.
    Critique(critique::Options),
    /// Run prosody, sound, graphics and editorial review before CapCut export.
    PolishV3(polish_v3::Options),
    /// Inspect available YouTube storyboards and transcripts before selecting sections.
    ScoutVideo(scout_video::Options),
    /// Retrieve a timed section and optionally register it in a source manifest.
    SniperClip(sniper_clip::Options),
    /// Attach scene descriptions to vault atoms and update their review state.
    TagSceneCard(tag_scene_card::Options),
    /// Index a video using storyboard images and SigLIP embeddings.
    VirtualIngest(virtual_ingest::Options),
    /// Retrieve selected virtual atoms and update paths in the project vault.
    MaterializeSolved(materialize_solved::Options),
    /// Sample timestamped frames and a waveform for clip review.
    InspectClip(inspect_clip::Options),
    /// Create a project directory, source manifest and starter or SRT-based blueprint.
    Init(init::Options),
    /// Transcribe or analyze narration and align cuts to breath pauses.
    Voice(voice::Options),
    /// Discover local and web media for a project.
    Hunt(hunt::Options),
    /// Promote Filter-1 winning Internet videos into first-class scdet (threshold=11) + 5-frame 1.0fps Salience sources
    PromoteInternet(promote_internet::Options),
    /// Index long-form footage and produce a story bible.
    Understand(understand::Options),
    /// Render candidate contact sheets for review.
    See(see::Options),
    /// Render a named template or HTML scene into a motion graphics asset.
    Gfx(gfx::Options),
    /// Solve the timeline with optional director locks and music structure.
    Cut(cut::Options),
    /// Build a compact summary for contextual editing.
    EditPack(edit_pack::Options),
    /// Build temporal links and contextual embeddings for a vault.
    GraphIndex(graph_index::Options),
    /// Fill weak or missing beats and write a report.
    Refill(refill::Options),
    /// Audit a rough cut and render an image strip with a waveform.
    Audit(audit::Options),
    /// Export a 13-track CapCut draft with optional V5 graphics, captions and mastered audio.
    Export(export::Options),
    /// Review a proxy or completed video and optionally apply editorial changes.
    WatchCritic(watch_critic::Options),
    /// Render a review MP4 with the exported layers, trims and soundtrack, plus an optional beat HUD
    PreviewRender(preview_render::Options),
    /// Apply structured critic_patches.json operations (insert_breather, adjust_pause, reject_and_reswap, shift_gfx_cue, set_visual_strategy)
    ApplyPatches(apply_patches::Options),
    /// Generate compact LLM-readable vault_inventory.md from VaultStore (+ optional StoryBible)
    Inventory(inventory::Options),
    /// Evaluate frames from remote MP4 or M3U8 sources in memory.
    ProbeRam(probe_ram::Options),
    /// Enrich clean Vault atoms with in-RAM acoustic tags, optical flow direction, and optional VLM OCR/action, then rebuild graph + inventory
    EnrichVault(enrich_vault::Options),
    /// Detect zero-shot objects on clean Vault atoms (GroundingDINO Tier 1), then rebuild graph + inventory
    DetectObjects(detect_objects::Options),
    /// Run opt-in SAM2.1 video segmentation + bounding-box tracking (callout | spotlight | text_behind)
    TrackObject(track_object::Options),
    /// List images and video streams loaded by a public web page in Chromium.
    CdpSniff(cdp_sniff::Options),
    /// Sync clean Vault atoms + sources into the Global Compounding Vault
    GlobalSync(global_sync::Options),
    /// Query the Global Compounding Vault (and optionally Offline Catalog dumps)
    GlobalSearch(global_search::Options),
    /// Import Archive/Wikimedia JSONL or Panda-70M/HD-VILA TSV/CSV metadata dumps into the Offline Catalog
    CatalogImport(catalog_import::Options),
    /// Extract clean Markdown + captioned evidence images from any article URL or saved HTML via web_extract.py
    ExtractWeb(extract_web::Options),
    /// Auto-seed clean reference portraits into reference_faces/ via Wikipedia, Wikimedia & optional TMDB
    SeedFaces(seed_faces::Options),
    /// Extract Style DNA (pacing curves, shot ratios, warmth look) from a reference video (0 AI tokens)
    ExtractStyleDna(extract_style_dna::Options),
    /// Compare a candidate workprint with a local reference Style DNA report (0 AI tokens).
    ReferenceCompare(reference_compare::Options),
    /// Export SolvedTimeline as FCP7 XML (DaVinci Resolve / Premiere Pro) + OpenTimelineIO (.otio)
    ExportXml(export_xml::Options),
    /// Run 2-pass Writer -> Harsh Editor script polish (No See-Say subtext + breather hooks)
    PolishScript(polish_script::Options),
    /// Run Pairwise A/B 30s Hook Tournament (renders hook_ab_sheet.jpg & hook_winner.json)
    HookTournament(hook_tournament::Options),
    /// 1-Command Pro Production Pipeline: init -> polish -> seed-faces -> hunt-v3 -> vault-ingest -> cut -> targeted watch-critic -> CapCut + XML export
    Produce(produce::Options),
    /// Segment subject into transparent RGBA PNG via GroundingDINO + SAM2.1 (+ GrabCut fallback)
    CutoutPng(cutout_png::Options),
}

pub(crate) fn run() -> Result<()> {
    match skill::parse()?.cmd {
        Commands::StudioGenres => studio::profiles(),
        Commands::StudioModes => {
            use cinecore_studio::ProductionMode::{High, Low, Max, Medium, XHigh};
            let modes = [Max.policy(), XHigh.policy(), High.policy(), Medium.policy(), Low.policy()];
            println!("{}", serde_json::to_string_pretty(&modes)?);
            Ok(())
        }
        Commands::StudioGuide(args) => operator::guide(args),
        Commands::StudioMcp(args) => skill::mcp(args),
        Commands::StudioStart(args) => operator::start(args),
        Commands::InstallSkill(args) => skill::install(args),
        Commands::Doctor => studio_workers::doctor(),
        Commands::StudioIndex(args) => studio_workers::index(args),
        Commands::MediaIndex(args) => studio_workers::media_index(args),
        Commands::AudioStrategy(args) => studio_workers::audio_strategy(args),
        Commands::FactoryIntake(args) => studio_workers::factory_intake(args),
        Commands::StudioVoice(args) => studio_workers::voice(args),
        Commands::ProductionMix(args) => studio_workers::production_mix(args),
        Commands::CinematicScore(args) => studio_workers::cinematic_score(args),
        Commands::AudioAudit(args) => studio_workers::audio_audit(args),
        Commands::SoundEditorial(args) => studio_workers::sound_editorial(args),
        Commands::SoundCritic(args) => studio_workers::sound_critic(args),
        Commands::SoundReelBridge(args) => studio_workers::sound_reel_bridge(args),
        Commands::QualityLoop(args) => studio_workers::quality_loop(args),
        Commands::AudioReviewPacket(args) => studio_workers::audio_review_packet(args),
        Commands::CreativeLayers(args) => studio_workers::creative_layers(args),
        Commands::StudioReel(args) => studio_workers::reel(args),
        Commands::StudioRoute(args) => studio_workers::route(args),
        Commands::StudioDiscover(args) => studio_workers::discover(args),
        Commands::StudioAcquire(args) => studio_workers::acquire(args),
        Commands::StudioFind(args) => studio_workers::find_frames(args),
        Commands::StudioInit(args) => studio::init(args),
        Commands::StudioPlan(args) => studio::plan(args),
        Commands::StudioCheck(args) => studio::check(args),
        Commands::StudioExport(args) => studio::export(args),
        Commands::VoiceF5(args) => voice_f5::run(args),
        Commands::VoiceOmni(args) => voice_omni::run(args),
        Commands::FaceModel(args) => face_model::run(args),
        Commands::DraftPreview(args) => draft_preview::run(args),
        Commands::SyncCheck(args) => sync_check::run(args),
        Commands::DialogueMontage(args) => dialogue_montage::run(args),
        Commands::MasterProgram(args) => master_program::run(args),
        Commands::QuoteStem(args) => quote_stem::run(args),
        Commands::VideoRead(args) => video_read::run(args),
        Commands::PlanBlueprint(args) => plan_blueprint::run(args),
        Commands::HuntSources(args) => hunt_sources::run(args),
        Commands::HuntGaps(args) => hunt_gaps::run(args),
        Commands::IngestUrls(args) => ingest_urls::run(args),
        Commands::HuntBgm(args) => hunt_bgm::run(args),
        Commands::VaultIngest(args) => vault_ingest::run(args),
        Commands::Solve(args) => solve::run(args),
        Commands::Validate(args) => validate::run(args),
        Commands::ExportCapcut(args) => export_capcut::run(args),
        Commands::RenderProof(args) => render_proof::run(args),
        Commands::RenderVlmSheets(args) => render_vlm_sheets::run(args),
        Commands::ApplyDirectorLock(args) => apply_director_lock::run(args),
        Commands::MissingReport(args) => missing_report::run(args),
        Commands::ServeUi(args) => serve_ui::run(args),
        Commands::RunProject(args) => run_project::run(args),
        Commands::IndexFilm(args) => index_film::run(args),
        Commands::EnrichBible(args) => enrich_bible::run(args),
        Commands::DenseSlice(args) => dense_slice::run(args),
        Commands::ListPlugins(args) => list_plugins::run(args),
        Commands::VirtualSearch(args) => virtual_search::run(args),
        Commands::VirtualMaterialize(args) => virtual_materialize::run(args),
        Commands::HuntV3(args) => hunt_v3::run(args),
        Commands::SniffUrl(args) => sniff_url::run(args),
        Commands::MaterializeV3(args) => materialize_v3::run(args),
        Commands::AnalyzeProsody(args) => analyze_prosody::run(args),
        Commands::BuildSfxPack(args) => build_sfx_pack::run(args),
        Commands::DesignAudio(args) => design_audio::run(args),
        Commands::DesignGfx(args) => design_gfx::run(args),
        Commands::Critique(args) => critique::run(args),
        Commands::PolishV3(args) => polish_v3::run(args),
        Commands::ScoutVideo(args) => scout_video::run(args),
        Commands::SniperClip(args) => sniper_clip::run(args),
        Commands::TagSceneCard(args) => tag_scene_card::run(args),
        Commands::VirtualIngest(args) => virtual_ingest::run(args),
        Commands::MaterializeSolved(args) => materialize_solved::run(args),
        Commands::InspectClip(args) => inspect_clip::run(args),
        Commands::Init(args) => init::run(args),
        Commands::Voice(args) => voice::run(args),
        Commands::Hunt(args) => hunt::run(args),
        Commands::Understand(args) => understand::run(args),
        Commands::PromoteInternet(args) => promote_internet::run(args),
        Commands::See(args) => see::run(args),
        Commands::Gfx(args) => gfx::run(args),
        Commands::Cut(args) => cut::run(args),
        Commands::EditPlan(args) => edit_plan::run(args),
        Commands::EditPack(args) => edit_pack::run(args),
        Commands::GraphIndex(args) => graph_index::run(args),
        Commands::Refill(args) => refill::run(args),
        Commands::Audit(args) => audit::run(args),
        Commands::Export(args) => export::run(args),
        Commands::WatchCritic(args) => watch_critic::run(args),
        Commands::PreviewRender(args) => preview_render::run(args),
        Commands::ApplyPatches(args) => apply_patches::run(args),
        Commands::Inventory(args) => inventory::run(args),
        Commands::ProbeRam(args) => probe_ram::run(args),
        Commands::EnrichVault(args) => enrich_vault::run(args),
        Commands::DetectObjects(args) => detect_objects::run(args),
        Commands::TrackObject(args) => track_object::run(args),
        Commands::CdpSniff(args) => cdp_sniff::run(args),
        Commands::GlobalSync(args) => global_sync::run(args),
        Commands::GlobalSearch(args) => global_search::run(args),
        Commands::CatalogImport(args) => catalog_import::run(args),
        Commands::ExtractWeb(args) => extract_web::run(args),
        Commands::SeedFaces(args) => seed_faces::run(args),
        Commands::ExtractStyleDna(args) => extract_style_dna::run(args),
        Commands::ReferenceCompare(args) => reference_compare::run(args),
        Commands::ExportXml(args) => export_xml::run(args),
        Commands::PolishScript(args) => polish_script::run(args),
        Commands::HookTournament(args) => hook_tournament::run(args),
        Commands::Produce(args) => produce::run(args),
        Commands::CutoutPng(args) => cutout_png::run(args),
    }
}

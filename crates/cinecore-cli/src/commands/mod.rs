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
    /// Inspect the editorial constraints and recording clock using JSON only.
    EditPlan(edit_plan::Options),
    /// Synthesize local narration from text or timed SRT with F5-TTS and an authorized reference voice.
    VoiceF5(voice_f5::Options),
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
    /// Closed-loop gap refill: hunt extra sources ONLY for weak beats (< siglip-threshold), then incremental re-ingest & re-solve
    HuntGaps(hunt_gaps::Options),
    /// Paste any public URL(s) -> Zero-Download Stream Inspection + precision slice + global cache + optional incremental vault ingest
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
    RenderProof(render_proof::Options),
    /// Render batch contact sheets (Top 5 candidates [A..E] per beat) for Antigravity VLM picture lock
    RenderVlmSheets(render_vlm_sheets::Options),
    /// Apply Antigravity VLM lock JSON (override picks, permanently reject dirty atoms, output missing checklist)
    ApplyDirectorLock(apply_director_lock::Options),
    /// Generate Human Missing-Source Checklist for beats below SigLIP threshold
    MissingReport(missing_report::Options),
    /// Launch CineCore v1.0 Director Studio Web UI
    ServeUi(serve_ui::Options),
    /// End-to-end 1-command project runner: plan -> hunt -> ingest -> solve -> gap-refill -> export CapCut
    RunProject(run_project::Options),
    /// Build Hierarchical Film Story Bible + Character Cast Clusters + Scene Sheets (CineCore 2.0)
    IndexFilm(index_film::Options),
    /// Apply LLM/VLM character names & scene summaries into Story Bible and Vault atoms
    EnrichBible(enrich_bible::Options),
    /// On-Demand 2fps Dense Action Slicing inside a single FilmScene
    DenseSlice(dense_slice::Options),
    /// List modular Style Plugins (cartridge + director rules + quote policy)
    ListPlugins(list_plugins::Options),
    /// 0-MB Virtual Web Media metadata & transcript search
    VirtualSearch(virtual_search::Options),
    /// Lazily download ONLY chosen slices from VirtualMediaIndex into Global Cache + Manifest
    VirtualMaterialize(virtual_materialize::Options),
    /// Zero-Key Universal Web + Entity Media Discovery (with optional API key boost)
    HuntV3(hunt_v3::Options),
    /// Sniff any public webpage URL for clean OpenGraph/JSON-LD ArticleEvidence + watermark-free media
    SniffUrl(sniff_url::Options),
    /// Materialize & verify clean candidates from a UniversalHuntIndex JSON into manifest + media_dir
    MaterializeV3(materialize_v3::Options),
    /// Analyze voiceover energy/pauses and optionally snap DirectorBlueprint cuts to natural breath pauses
    AnalyzeProsody(analyze_prosody::Options),
    /// Generate/verify clean procedural studio Micro-SFX WAV pack (respecting existing custom files)
    BuildSfxPack(build_sfx_pack::Options),
    /// Plan multi-track Pro Sound Design (dynamic BGM arc, music drops, risers, booms, shutters)
    DesignAudio(design_audio::Options),
    /// Plan Motion Graphics (THEN|NOW Split-Screens, Newspaper Evidence Cards, Kinetic Callouts, Punch-Ins) and optionally render MP4 overlays
    DesignGfx(design_gfx::Options),
    /// Critic and refiner: score every beat, swap weak/dirty atoms cleanly, list missing hunt queries
    Critique(critique::Options),
    /// 1-Command Studio Finishing Pipeline: Prosody -> Sound Design -> Motion GFX + MP4 Render -> Critic-Refiner -> 13-Track CapCut Export
    PolishV3(polish_v3::Options),
    /// CineCore 4.0 Eyes: Zero-Download YouTube Storyboard Grid + Transcript Scout (visually inspect timestamps before downloading!)
    ScoutVideo(scout_video::Options),
    /// CineCore 4.0 Hands: Precision download ONLY [start..end] seconds at 1080p MP4, optionally registering in manifest + SceneCard
    SniperClip(sniper_clip::Options),
    /// CineCore 4.0 Brain: Attach VLM-authored SceneCards JSON onto VaultStore atoms & sync clean status
    TagSceneCard(tag_scene_card::Options),
    /// CineCore 4.0 Unified Vault: Index YouTube videos/movies directly via storyboard sprites + GPU SigLIP2 (0 MB MP4 downloaded!)
    VirtualIngest(virtual_ingest::Options),
    /// CineCore 4.0 Lazy Sniper: Download ONLY winning virtual atoms in solved.json at 1080p MP4 & link them in vault.json
    MaterializeSolved(materialize_solved::Options),
    /// CineCore 4.0 Real Video Watcher: Render 2-5fps timestamped frames + Audio Waveform for precision cut/emotion inspection
    InspectClip(inspect_clip::Options),
    /// [5.0 Verb 1/8] Initialize project workspace + clean sources.json + starter/SRT blueprint.json
    Init(init::Options),
    /// [5.0 Verb 2/8] Transcribe/analyze voiceover prosody & snap DirectorBlueprint cuts to breath pauses
    Voice(voice::Options),
    /// [5.0 Verb 3/8] Unified Discovery (Local + Web + 0-MB YouTube Storyboards + Auto Focal-Point Analysis)
    Hunt(hunt::Options),
    /// Promote Filter-1 winning Internet videos into first-class scdet (threshold=11) + 5-frame 1.0fps Salience sources
    PromoteInternet(promote_internet::Options),
    /// [5.0 Verb 4/9] Story Bible Brain: index long video (>=3m) into Story Scenes + Cast Clusters + Dialogue SRT, and optionally enrich Vault atoms
    Understand(understand::Options),
    /// [5.0 Verb 4/8] Director Eyes: render 3-frame VLM sheets (--mode sheets) OR 2-5fps waveform clip strip (--mode clip)
    See(see::Options),
    /// [5.0 Verb 5/8] Programmable HTML5/SVG 1080p60 Motion Graphics renderer (pure Rust Chrome CDP -> MP4/WebM alpha)
    Gfx(gfx::Options),
    /// [5.0 Verb 6/8] Solve sequence + apply VLM Lock JSON + lazy sniper-download winning 1080p clips
    Cut(cut::Options),
    /// [6.0 Verb] Build compact token-saving Contextual Edit Packs (1 contact sheet + 3-layer SRT/Internet context brief per batch) for LLM Director shot selection
    EditPack(edit_pack::Options),
    /// [6.0 Verb] Build Pure-Rust Temporal Context Graph (prev/next EventArc links + temporal_embedding + context_text) and optional GPU story_embedding on any Vault
    GraphIndex(graph_index::Options),
    /// [5.5 Verb 10/10] Closed-loop Auto-Refill ONLY for weak/missing non-GFX beats + Refill Report
    Refill(refill::Options),
    /// [5.0 Verb 7/8] Critic audit + pure-Rust FFmpeg Rough-Cut Review Strip (audit_reel.jpg + voice waveform)
    Audit(audit::Options),
    /// [5.0 Verb 8/8] Studio Finish -> 13-Track CapCut Project (Smart Face Ken Burns + HTML GFX + J-Cut + Multi-Mood BGM)
    Export(export::Options),
    /// Autonomous Watch-Listen-Patch loop: render 480p proxy -> audit -> multimodal/local critic -> apply patches -> re-audit
    WatchCritic(watch_critic::Options),
    /// Render a review MP4 with the exported layers, trims and soundtrack, plus an optional beat HUD
    PreviewRender(preview_render::Options),
    /// Apply structured critic_patches.json operations (insert_breather, adjust_pause, reject_and_reswap, shift_gfx_cue, set_visual_strategy)
    ApplyPatches(apply_patches::Options),
    /// Generate compact LLM-readable vault_inventory.md from VaultStore (+ optional StoryBible)
    Inventory(inventory::Options),
    /// Zero-SSD In-RAM Probe & SigLIP2 GPU Filter for remote MP4/M3U8 URLs (allows 480p/720p with soft penalty)
    ProbeRam(probe_ram::Options),
    /// Enrich clean Vault atoms with in-RAM acoustic tags, optical flow direction, and optional VLM OCR/action, then rebuild graph + inventory
    EnrichVault(enrich_vault::Options),
    /// Detect zero-shot objects on clean Vault atoms (GroundingDINO Tier 1), then rebuild graph + inventory
    DetectObjects(detect_objects::Options),
    /// Run opt-in SAM2.1 video segmentation + bounding-box tracking (callout | spotlight | text_behind)
    TrackObject(track_object::Options),
    /// Sniff live webpage video/image streams via Chrome CDP Network Interception (Zero-Cost Eye of God Tier 2)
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
    match Cli::parse().cmd {
        Commands::VoiceF5(args) => voice_f5::run(args),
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
        Commands::ExportXml(args) => export_xml::run(args),
        Commands::PolishScript(args) => polish_script::run(args),
        Commands::HookTournament(args) => hook_tournament::run(args),
        Commands::Produce(args) => produce::run(args),
        Commands::CutoutPng(args) => cutout_png::run(args),
    }
}

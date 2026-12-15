mod studio_ui;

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
    export_capcut_v9, export_capcut_v9_full, export_capcut_v9_studio,
    validate_solved_timeline, CapCutExportOptions,
};
use cinecore_gfx::{
    build_motion_gfx_plan, detect_image_focal_point, render_gfx_plan_assets,
    render_html_preview_strip, render_html_to_video, render_template_html, GfxStats, HtmlGfxCue,
    HtmlRenderOptions, MotionGfxPlan, WordEvent,
};
use cinecore_hunter::{
    build_virtual_internet_atoms, cdp_sniff_page_media, filter_ram_frames_with_gpu,
    download_youtube_source_native, hunt_blueprint, hunt_blueprint_with_history, hunt_universal,
    inspect_clip_filmstrip, materialize_index, norm_query_key, probe_url_in_ram,
    scout_youtube_storyboard, sniff_webpage, sniper_download_clip, stable_id, trim_local_clip_fast,
    verify_downloaded_media, HunterConfig, RamProbeConfig, UniversalHuntIndex,
};
use cinecore_ir::{
    compile_blueprint_from_srt, list_style_plugins, load_style_plugin, BeatTier, CartridgeSpec,
    DirectorBlueprint, DirectorIntent, FilmStoryBible, MediaAtom, MediaMode, SceneCard, SolvedNode,
    SolvedTimeline, SourceEntry, SourceManifest, VaultStore, VideoDigest,
};
use cinecore_solver::{detect_shot_chains, solve_sequence, ShotChainSuggestion};
use cinecore_vault::{
    analyze_atoms_gpu, build_deep_vault, build_temporal_context_graph,
    default_global_vault_dir, dense_2fps::dense_slice_scene_2fps, encode_blueprint_cues,
    enrich_vault_deep, generate_vault_inventory_md, import_offline_catalog,
    populate_story_embeddings, promote_internet_sources_to_scdet, python_gpu_exe,
    query_global_vault, query_offline_catalog, run_source_hunter,
    select_top_internet_sources_for_promotion,
    story_bible::{enrich_story_bible, index_film_to_story_bible},
    sync_project_to_global_vault, transcribe_voice_to_srt, transcribe_voice_to_srt_with_words,
    virtual_media::{virtual_materialize, virtual_search},
    worker_script_path,
};
use clap::{Parser, Subcommand};
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use studio_ui::{serve_director_ui, StudioConfig};

#[derive(Parser)]
#[command(name = "cinecore", version = "5.0.0-alpha.1", about = "CineCore 5.0 — Agentic Film & Content Source Engine (8-Verb Director API + HTML5/SVG 1080p60 GFX + Face-Aware Ken Burns)")]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile a DirectorBlueprint automatically from SRT (or Whisper-transcribe voice audio first)
    PlanBlueprint {
        #[arg(long)]
        project_name: String,
        #[arg(long)]
        video_title: String,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        voice: String,
        #[arg(long, default_value = "")]
        bgm: String,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Hunt clean multi-tier sources (Local + Wikimedia/Wikipedia/Openverse/TMDB/Pexels + yt-dlp slices)
    HuntSources {
        #[arg(long)]
        topic: String,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long)]
        local_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 6)]
        photos: usize,
        #[arg(long, default_value_t = 2)]
        videos: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
        #[arg(long)]
        no_video: bool,
    },
    /// Closed-loop gap refill: hunt extra sources ONLY for weak beats (< siglip-threshold), then incremental re-ingest & re-solve
    HuntGaps {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: PathBuf,
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 0.085)]
        siglip_threshold: f64,
        #[arg(long, default_value_t = 6)]
        max_beats: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
        #[arg(long)]
        no_video: bool,
    },
    /// Paste any public URL(s) -> Zero-Download Stream Inspection + precision slice + global cache + optional incremental vault ingest
    IngestUrls {
        #[arg(long)]
        urls: String,
        #[arg(long, default_value = "")]
        cue: String,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: Option<PathBuf>,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 12)]
        slice_sec: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// Hunt CC0 / Public Domain royalty-free background music from Internet Archive
    HuntBgm {
        #[arg(long, default_value = "nostalgic")]
        mood: String,
        #[arg(long, default_value = "bgm_vault")]
        out_dir: PathBuf,
    },
    /// Slice curated sources via scdet & deep-analyze with Whisper + OpenCV + SigLIP2-So400m (incremental by default)
    VaultIngest {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: PathBuf,
        #[arg(long, default_value = "google/siglip2-so400m-patch14-384")]
        model: String,
        #[arg(long, default_value_t = 0)]
        max_shots: usize,
        #[arg(long)]
        no_whisper: bool,
        #[arg(long)]
        force_rebuild: bool,
    },
    /// Solve optimal shot sequence using Rust Beam Search + CartridgeSpec or Style Plugin
    Solve {
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 8)]
        beam_width: usize,
    },
    /// Run strict timeline invariant audit (0ms drift, 0 repeats, Hero source integrity)
    Validate {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        strict: bool,
    },
    /// Export SolvedTimeline into CapCut Desktop 9.x draft
    ExportCapcut {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        register_in_capcut: bool,
        #[arg(long)]
        strict: bool,
        #[arg(long)]
        sound_plan: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long)]
        separate_quote_stems: bool,
        #[arg(long)]
        master_audio: bool,
        #[arg(long)]
        studio_visuals: bool,
        #[arg(long, default_value = "")]
        aspect: String,
        #[arg(long, default_value = "auto")]
        theme: String,
        #[arg(long)]
        pro_overlays: bool,
        #[arg(long)]
        kinetic_captions: bool,
    },
    RenderProof {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_jpg: PathBuf,
    },
    /// Render batch contact sheets (Top 5 candidates [A..E] per beat) for Antigravity VLM picture lock
    RenderVlmSheets {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 8)]
        rows_per_sheet: usize,
        #[arg(long)]
        only_priority: bool,
    },
    /// Apply Antigravity VLM lock JSON (override picks, permanently reject dirty atoms, output missing checklist)
    ApplyDirectorLock {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        lock_json: PathBuf,
        #[arg(long, default_value = "missing_sources_checklist.md")]
        out_checklist: PathBuf,
    },
    /// Generate Human Missing-Source Checklist for beats below SigLIP threshold
    MissingReport {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 0.085)]
        siglip_threshold: f64,
        #[arg(long)]
        out_md: Option<PathBuf>,
    },
    /// Launch CineCore v1.0 Director Studio Web UI
    ServeUi {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long, default_value = "cartridges")]
        cartridges_dir: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8787")]
        addr: String,
    },
    /// End-to-end 1-command project runner: plan -> hunt -> ingest -> solve -> gap-refill -> export CapCut
    RunProject {
        #[arg(long)]
        project_dir: PathBuf,
        #[arg(long)]
        topic: String,
        #[arg(long)]
        video_title: String,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        voice: String,
        #[arg(long, default_value = "")]
        bgm: String,
        #[arg(long)]
        local_dir: Option<PathBuf>,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        no_video_hunt: bool,
    },
    /// Build Hierarchical Film Story Bible + Character Cast Clusters + Scene Sheets (CineCore 2.0)
    IndexFilm {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_bible: PathBuf,
        #[arg(long, default_value = "scene_sheets")]
        sheets_dir: PathBuf,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        film_title: String,
        #[arg(long, default_value = "story_cache")]
        whisper_cache_dir: PathBuf,
        #[arg(long, default_value_t = 48)]
        max_scenes: usize,
    },
    /// Apply LLM/VLM character names & scene summaries into Story Bible and Vault atoms
    EnrichBible {
        #[arg(long)]
        bible: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        enrichment: PathBuf,
    },
    /// On-Demand 2fps Dense Action Slicing inside a single FilmScene
    DenseSlice {
        #[arg(long)]
        bible: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        scene_id: String,
        #[arg(long)]
        cue: String,
        #[arg(long, default_value_t = 6)]
        max_clips: usize,
    },
    /// List modular Style Plugins (cartridge + director rules + quote policy)
    ListPlugins {
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
    },
    /// 0-MB Virtual Web Media metadata & transcript search
    VirtualSearch {
        #[arg(long)]
        query: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 6)]
        limit: usize,
    },
    /// Lazily download ONLY chosen slices from VirtualMediaIndex into Global Cache + Manifest
    VirtualMaterialize {
        #[arg(long)]
        index: PathBuf,
        #[arg(long)]
        picks: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
    },
    /// CineCore 3.0 Mắt Thần v3: Zero-Key Universal Web + Entity Media Discovery (with optional API key boost)
    HuntV3 {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        solved: Option<PathBuf>,
        #[arg(long, default_value_t = 0.088)]
        siglip_threshold: f64,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long, default_value_t = 12)]
        max_queries: usize,
        #[arg(long, default_value_t = 6)]
        limit: usize,
        #[arg(long)]
        out_index: PathBuf,
        #[arg(long)]
        materialize: bool,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 3)]
        max_photos: usize,
        #[arg(long, default_value_t = 1)]
        max_videos: usize,
        #[arg(long, default_value_t = 500)]
        min_short_side: u32,
        #[arg(long)]
        no_youtube: bool,
        #[arg(long)]
        no_sniff: bool,
        #[arg(long)]
        no_cluster_beats: bool,
        #[arg(long)]
        gap_fill: bool,
        #[arg(long)]
        no_cache: bool,
    },
    /// Sniff any public webpage URL for clean OpenGraph/JSON-LD ArticleEvidence + watermark-free media
    SniffUrl {
        #[arg(long)]
        url: String,
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 3)]
        max_photos: usize,
    },
    /// Materialize & verify clean candidates from a UniversalHuntIndex JSON into manifest + media_dir
    MaterializeV3 {
        #[arg(long)]
        index: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 3)]
        max_photos_per_query: usize,
        #[arg(long, default_value_t = 1)]
        max_videos_per_query: usize,
        #[arg(long, default_value_t = 500)]
        min_short_side: u32,
    },
    /// Analyze voiceover energy/pauses and optionally snap DirectorBlueprint cuts to natural breath pauses
    AnalyzeProsody {
        #[arg(long)]
        voice: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        out_blueprint: Option<PathBuf>,
        #[arg(long, default_value_t = 280)]
        max_snap_ms: u64,
        #[arg(long, default_value_t = 1500)]
        min_clip_ms: u64,
    },
    /// Generate/verify clean procedural studio Micro-SFX WAV pack (respecting existing custom files)
    BuildSfxPack {
        #[arg(long, default_value = "sfx_pack")]
        out_dir: PathBuf,
    },
    /// Plan multi-track Pro Sound Design (dynamic BGM arc, music drops, risers, booms, shutters)
    DesignAudio {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        prosody: Option<PathBuf>,
        #[arg(long)]
        sfx_dir: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Plan Motion Graphics (THEN|NOW Split-Screens, Newspaper Evidence Cards, Kinetic Callouts, Punch-Ins) and optionally render MP4 overlays
    DesignGfx {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        prosody: Option<PathBuf>,
        #[arg(long)]
        hunt_index: Option<PathBuf>,
        #[arg(long)]
        render: bool,
        #[arg(long, default_value = "gfx_assets")]
        render_dir: PathBuf,
        #[arg(long, default_value_t = 8)]
        max_render: usize,
        #[arg(long)]
        out: PathBuf,
    },
    /// CineCore 3.0 Critic-Refiner Self-Audit Loop: score every beat, swap weak/dirty atoms cleanly, list missing hunt queries
    Critique {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        sound_plan: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long, default_value_t = 8.5)]
        threshold: f64,
        #[arg(long)]
        auto_refine: bool,
        #[arg(long)]
        out_json: PathBuf,
        #[arg(long)]
        out_md: Option<PathBuf>,
    },
    /// 1-Command Studio Finishing Pipeline: Prosody -> Sound Design -> Motion GFX + MP4 Render -> Critic-Refiner -> 13-Track CapCut Export
    PolishV3 {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        voice: Option<PathBuf>,
        #[arg(long)]
        hunt_index: Option<PathBuf>,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        drafts_root: Option<PathBuf>,
        #[arg(long)]
        register_in_capcut: bool,
        #[arg(long, default_value_t = 6)]
        max_render: usize,
        #[arg(long, default_value_t = 8.5)]
        threshold: f64,
        #[arg(long)]
        no_refine: bool,
    },
    /// CineCore 4.0 Eyes: Zero-Download YouTube Storyboard Grid + Transcript Scout (visually inspect timestamps before downloading!)
    ScoutVideo {
        /// Search keywords OR direct YouTube URL
        #[arg(long)]
        query: String,
        #[arg(long, default_value_t = 2)]
        top: usize,
        #[arg(long, default_value_t = 4)]
        max_sheets: usize,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// CineCore 4.0 Hands: Precision download ONLY [start..end] seconds at 1080p MP4, optionally registering in manifest + SceneCard
    SniperClip {
        #[arg(long)]
        url: String,
        #[arg(long)]
        start: f64,
        #[arg(long)]
        end: f64,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        vault: Option<PathBuf>,
        #[arg(long)]
        literal: Option<String>,
        #[arg(long)]
        vibes: Option<String>,
        #[arg(long)]
        camera: Option<String>,
        #[arg(long)]
        color_mood: Option<String>,
        #[arg(long)]
        aesthetic: Option<f32>,
        #[arg(long)]
        intents: Option<String>,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// CineCore 4.0 Brain: Attach VLM-authored SceneCards JSON onto VaultStore atoms & sync clean status
    TagSceneCard {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cards_json: PathBuf,
    },
    /// CineCore 4.0 Unified Vault: Index YouTube videos/movies directly via storyboard sprites + GPU SigLIP2 (0 MB MP4 downloaded!)
    VirtualIngest {
        #[arg(long)]
        query: String,
        #[arg(long, default_value_t = 3)]
        top: usize,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long)]
        vault_dir: PathBuf,
        #[arg(long, default_value_t = 6)]
        max_sheets: usize,
        #[arg(long, default_value_t = 3)]
        frames_per_atom: usize,
        #[arg(long, default_value = "google/siglip2-so400m-patch14-384")]
        model: String,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// CineCore 4.0 Lazy Sniper: Download ONLY winning virtual atoms in solved.json at 1080p MP4 & link them in vault.json
    MaterializeSolved {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 0.5)]
        pad_sec: f64,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// CineCore 4.0 Real Video Watcher: Render 2-5fps timestamped frames + Audio Waveform for precision cut/emotion inspection
    InspectClip {
        #[arg(long)]
        input: PathBuf,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long, default_value_t = 8.0)]
        end: f64,
        #[arg(long, default_value_t = 4.0)]
        fps: f64,
        #[arg(long)]
        out: PathBuf,
    },
    /// [5.0 Verb 1/8] Initialize project workspace + clean sources.json + starter/SRT blueprint.json
    Init {
        #[arg(long)]
        project_dir: PathBuf,
        #[arg(long)]
        topic: String,
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "top15_docu")]
        plugin: String,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        voice: String,
        #[arg(long, default_value = "")]
        bgm: String,
    },
    /// [5.0 Verb 2/8] Transcribe/analyze voiceover prosody & snap DirectorBlueprint cuts to breath pauses
    Voice {
        #[arg(long)]
        voice: PathBuf,
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        out_prosody: Option<PathBuf>,
        #[arg(long)]
        out_blueprint: Option<PathBuf>,
        #[arg(long)]
        transcribe_srt: Option<PathBuf>,
        #[arg(long)]
        words_out: Option<PathBuf>,
        #[arg(long, default_value_t = 280)]
        max_snap_ms: u64,
        #[arg(long, default_value_t = 1500)]
        min_clip_ms: u64,
    },
    /// [5.0 Verb 3/8] Unified Discovery (Local + Web + 0-MB YouTube Storyboards + Auto Focal-Point Analysis)
    Hunt {
        #[arg(long)]
        project_dir: PathBuf,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        local_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 3)]
        youtube_top: usize,
        #[arg(long)]
        no_whisper: bool,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
        #[arg(long, default_value_t = 0)]
        promote_top: usize,
        #[arg(long)]
        drop_cache: bool,
    },
    /// Promote Filter-1 winning Internet videos into first-class scdet (threshold=11) + 5-frame 1.0fps Salience sources
    PromoteInternet {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        source_ids: Option<String>,
        #[arg(long, default_value_t = 3)]
        top: usize,
        #[arg(long)]
        in_ram: bool,
        #[arg(long)]
        no_ram: bool,
        #[arg(long)]
        drop_cache: bool,
        #[arg(long, default_value_t = 0)]
        max_shots: usize,
        #[arg(long)]
        no_whisper: bool,
        #[arg(long)]
        out_bible: Option<PathBuf>,
        #[arg(long)]
        sheets_dir: Option<PathBuf>,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// [5.0 Verb 4/9] Story Bible Brain: index long video (>=3m) into Story Scenes + Cast Clusters + Dialogue SRT, and optionally enrich Vault atoms
    Understand {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_bible: PathBuf,
        #[arg(long, default_value = "scene_sheets")]
        sheets_dir: PathBuf,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        film_title: String,
        #[arg(long, default_value = "story_cache")]
        whisper_cache_dir: PathBuf,
        #[arg(long, default_value_t = 48)]
        max_scenes: usize,
        #[arg(long)]
        enrichment: Option<PathBuf>,
    },
    /// [5.0 Verb 4/8] Director Eyes: render 3-frame VLM sheets (--mode sheets) OR 2-5fps waveform clip strip (--mode clip)
    See {
        #[arg(long, default_value = "sheets")]
        mode: String,
        #[arg(long)]
        solved: Option<PathBuf>,
        #[arg(long)]
        vault: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 8)]
        rows_per_sheet: usize,
        #[arg(long)]
        only_priority: bool,
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long, default_value_t = 8.0)]
        end: f64,
        #[arg(long, default_value_t = 4.0)]
        fps: f64,
    },
    /// [5.0 Verb 5/8] Programmable HTML5/SVG 1080p60 Motion Graphics renderer (pure Rust Chrome CDP -> MP4/WebM alpha)
    Gfx {
        #[arg(long)]
        html: Option<PathBuf>,
        #[arg(long)]
        template: Option<String>,
        #[arg(long, default_value = "{}")]
        data: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 3.5)]
        duration: f64,
        #[arg(long, default_value_t = 30)]
        fps: u32,
        #[arg(long)]
        transparent: bool,
        #[arg(long, default_value = "16:9")]
        aspect: String,
        #[arg(long, default_value = "auto")]
        theme: String,
        #[arg(long)]
        preview_strip: Option<PathBuf>,
        #[arg(long)]
        preview_only: bool,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long)]
        beat_id: Option<usize>,
        #[arg(long, default_value_t = 0)]
        start_ms: u64,
        #[arg(long)]
        word_events: Option<String>,
    },
    /// [5.0 Verb 6/8] Solve sequence + apply VLM Lock JSON + lazy sniper-download winning 1080p clips
    Cut {
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value = "top15_docu")]
        plugin: String,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        lock: Option<PathBuf>,
        #[arg(long)]
        materialize_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 8)]
        beam_width: usize,
        #[arg(long, default_value_t = 0.5)]
        pad_sec: f64,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// [6.0 Verb] Build compact token-saving Contextual Edit Packs (1 contact sheet + 3-layer SRT/Internet context brief per batch) for LLM Director shot selection
    EditPack {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        batch_size: usize,
        #[arg(long, default_value_t = 5)]
        top_k: usize,
        #[arg(long)]
        start_beat: Option<usize>,
        #[arg(long)]
        end_beat: Option<usize>,
        /// Auto-pass crystal-clear non-Hero B-roll beats to save 30-60% LLM vision & text tokens
        #[arg(long, default_value_t = false)]
        smart: bool,
        #[arg(long, default_value_t = 0.175)]
        auto_accept_siglip: f64,
    },
    /// [6.0 Verb] Build Pure-Rust Temporal Context Graph (prev/next EventArc links + temporal_embedding + context_text) and optional GPU story_embedding on any Vault
    GraphIndex {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = false)]
        skip_story_gpu: bool,
    },
    /// [5.5 Verb 10/10] Closed-loop Auto-Refill ONLY for weak/missing non-GFX beats + Refill Report
    Refill {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        project_dir: PathBuf,
        #[arg(long, default_value_t = 0.085)]
        siglip_threshold: f64,
        #[arg(long, default_value_t = 8)]
        max_queries: usize,
        #[arg(long, default_value_t = 0)]
        promote_top: usize,
        #[arg(long)]
        no_whisper: bool,
        #[arg(long)]
        out_report: Option<PathBuf>,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// [5.0 Verb 7/8] Critic audit + pure-Rust FFmpeg Rough-Cut Review Strip (audit_reel.jpg + voice waveform)
    Audit {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value = "top15_docu")]
        plugin: String,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long)]
        sound_plan: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long, default_value_t = 8.5)]
        threshold: f64,
    },
    /// [5.0 Verb 8/8] Studio Finish -> 13-Track CapCut Project (Smart Face Ken Burns + HTML GFX + J-Cut + Multi-Mood BGM)
    Export {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value = "top15_docu")]
        plugin: String,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long)]
        voice: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        drafts_root: Option<PathBuf>,
        #[arg(long)]
        register_in_capcut: bool,
        #[arg(long, default_value_t = 8)]
        max_render: usize,
        #[arg(long)]
        separate_quote_stems: bool,
        #[arg(long)]
        master_audio: bool,
        #[arg(long)]
        studio_visuals: bool,
        #[arg(long, default_value = "")]
        aspect: String,
        #[arg(long, default_value = "auto")]
        theme: String,
        #[arg(long)]
        pro_overlays: bool,
        #[arg(long)]
        kinetic_captions: bool,
    },
    /// Autonomous Watch-Listen-Patch loop: render 480p proxy -> audit -> multimodal/local critic -> apply patches -> re-audit
    WatchCritic {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long, default_value = "top15_docu")]
        plugin: String,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value = "auto")]
        backend: String,
        #[arg(long)]
        max_seconds: Option<f64>,
        #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true")]
        apply: bool,
    },
    /// Fast 480p@15fps NVENC proxy preview render with optional Beat HUD, GFX overlays & voice+BGM mix for multimodal critic screening
    PreviewRender {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long, default_value_t = 15)]
        fps: u32,
        #[arg(long, default_value_t = 480)]
        height: u32,
        #[arg(long)]
        no_hud: bool,
        #[arg(long)]
        max_seconds: Option<f64>,
    },
    /// Apply structured critic_patches.json operations (insert_breather, adjust_pause, reject_and_reswap, shift_gfx_cue, set_visual_strategy)
    ApplyPatches {
        #[arg(long)]
        patches: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        solved: Option<PathBuf>,
        #[arg(long)]
        gfx_plan: Option<PathBuf>,
        #[arg(long)]
        vault: Option<PathBuf>,
        #[arg(long)]
        out_blueprint: Option<PathBuf>,
        #[arg(long)]
        out_solved: Option<PathBuf>,
        #[arg(long)]
        out_gfx_plan: Option<PathBuf>,
    },
    /// Generate compact LLM-readable vault_inventory.md from VaultStore (+ optional StoryBible)
    Inventory {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        bible: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Zero-SSD In-RAM Probe & SigLIP2 GPU Filter for remote MP4/M3U8 URLs (allows 480p/720p with soft penalty)
    ProbeRam {
        #[arg(long)]
        urls: String,
        #[arg(long)]
        topic: String,
        #[arg(long, default_value = "")]
        cue: String,
        #[arg(long, default_value_t = 240)]
        min_short_side: u32,
    },
    /// Enrich clean Vault atoms with in-RAM acoustic tags, optical flow direction, and optional VLM OCR/action, then rebuild graph + inventory
    EnrichVault {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value = "auto")]
        vlm_backend: String,
        #[arg(long)]
        vlm_model: Option<String>,
        #[arg(long, default_value_t = 0)]
        max_atoms: usize,
    },
    /// Detect zero-shot objects on clean Vault atoms (GroundingDINO Tier 1), then rebuild graph + inventory
    DetectObjects {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value = "")]
        labels: String,
        #[arg(long, default_value_t = 0)]
        max_atoms: usize,
    },
    /// Run opt-in SAM2.1 video segmentation + bounding-box tracking (callout | spotlight | text_behind)
    TrackObject {
        #[arg(long)]
        video: PathBuf,
        #[arg(long, default_value_t = 0)]
        start_ms: u64,
        #[arg(long, default_value_t = 3500)]
        duration_ms: u64,
        #[arg(long, default_value = "person")]
        target: String,
        #[arg(long, default_value = "callout")]
        mode: String,
        #[arg(long, default_value = "")]
        label: String,
        #[arg(long, default_value = "")]
        text_behind: String,
        #[arg(long)]
        out_json: PathBuf,
        #[arg(long)]
        out_video: Option<PathBuf>,
        #[arg(long, default_value_t = 15)]
        fps: u32,
    },
    /// Sniff live webpage video/image streams via Chrome CDP Network Interception (Zero-Cost Eye of God Tier 2)
    CdpSniff {
        #[arg(long)]
        url: String,
        #[arg(long, default_value_t = 12)]
        timeout: u64,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Sync clean Vault atoms + sources into the Global Compounding Vault
    GlobalSync {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        global_dir: Option<PathBuf>,
    },
    /// Query the Global Compounding Vault (and optionally Offline Catalog dumps)
    GlobalSearch {
        #[arg(long)]
        query: String,
        #[arg(long)]
        global_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 12)]
        max_results: usize,
        #[arg(long, default_value_t = false)]
        include_catalog: bool,
    },
    /// Import Archive/Wikimedia JSONL or Panda-70M/HD-VILA TSV/CSV metadata dumps into the Offline Catalog
    CatalogImport {
        #[arg(long)]
        input: PathBuf,
        #[arg(long, default_value = "auto")]
        kind: String,
        #[arg(long)]
        global_dir: Option<PathBuf>,
    },
}

fn resolve_cartridge_or_plugin(
    cartridge: Option<PathBuf>,
    plugin: Option<String>,
    plugins_dir: &Path,
) -> Result<CartridgeSpec> {
    if let Some(pname) = plugin {
        let (_sp, cart, _rules) = load_style_plugin(plugins_dir, &pname)?;
        return Ok(cart);
    }
    if let Some(cp) = cartridge {
        return CartridgeSpec::load(&cp);
    }
    bail!("Specify either --plugin <name> or --cartridge <path>")
}

fn parse_siglip_reason(reason: &str) -> f64 {
    let re = Regex::new(r"SigLIP=([-0-9.]+)").unwrap();
    re.captures(reason)
        .and_then(|c| c[1].parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn run_vlm_sheet_renderer(
    solved: &Path,
    vault: &Path,
    out_dir: &Path,
    rows_per_sheet: usize,
    only_priority: bool,
) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"));
    let script = r#"
import json, math, re, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

solved = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8-sig'))
vault = json.loads(Path(sys.argv[2]).read_text(encoding='utf-8-sig'))
out_dir = Path(sys.argv[3])
rows_per = max(1, int(sys.argv[4]))
only_prio = sys.argv[5] == '1'

atoms = {a['atom_id']: a for a in vault['atoms']}
nodes = solved['nodes']
selected = []
for sn in nodes:
    n = sn['node']
    cands = sn.get('top_candidates') or []
    sig = 0.0
    if cands:
        m = re.search(r'SigLIP=([-0-9.]+)', cands[0].get('reason', ''))
        sig = float(m.group(1)) if m else 0.0
    if only_prio:
        if n['tier'] in ('hero', 'quote') or sig < 0.095 or sn.get('chosen_atom_id') is None:
            selected.append(sn)
    else:
        selected.append(sn)

out_dir.mkdir(parents=True, exist_ok=True)
if not selected:
    print("No nodes matched VLM sheet filter.")
    sys.exit(0)

labels = ['A', 'B', 'C', 'D', 'E']
tile_w, tile_h = 330, 96
left_w = 370
cell_w = tile_w + 14
row_h = tile_h + 76
total_sheets = math.ceil(len(selected) / rows_per)
font = ImageFont.load_default()

for s_idx in range(total_sheets):
    chunk = selected[s_idx * rows_per : (s_idx + 1) * rows_per]
    w = left_w + 5 * cell_w + 16
    h = 42 + len(chunk) * row_h
    im_sheet = Image.new('RGB', (w, h), (16, 18, 24))
    draw = ImageDraw.Draw(im_sheet)
    draw.text((12, 12), f"CineCore 4.0 3-Frame Filmstrip Review {s_idx+1}/{total_sheets} | Project: {solved['project_name']} | Cartridge: {solved['cartridge_name']}", fill=(250, 210, 80), font=font)

    for r_i, sn in enumerate(chunk):
        y = 40 + r_i * row_h
        n = sn['node']
        chosen_id = sn.get('chosen_atom_id')
        draw.line([(8, y - 4), (w - 8, y - 4)], fill=(45, 50, 62), width=1)
        vo = (n.get('narration') or '')[:54]
        cue = (n.get('visual_cue') or '')[:54]
        intent = n.get('intent', 'standard_broll')
        info_txt = (
            f"Beat N{n['id']:02d} [{n['tier'].upper()} | {n['mood']} | {intent}]\n"
            f"{n['start_ms']/1000:.1f}s - {n['end_ms']/1000:.1f}s ({n['media_mode']})\n"
            f"VO:  {vo}\n"
            f"Cue: {cue}\n"
            f"Pick: {chosen_id}"
        )
        draw.text((12, y + 6), info_txt, fill=(235, 238, 245), font=font)

        cands = (sn.get('top_candidates') or [])[:5]
        for c_i, cand in enumerate(cands):
            x = left_w + c_i * cell_w
            aid = cand['atom_id']
            atom = atoms.get(aid, {})
            is_cur = (aid == chosen_id)
            border_col = (250, 204, 21) if is_cur else (65, 72, 88)
            draw.rectangle([x - 2, y + 2, x + tile_w + 2, y + tile_h + 4], outline=border_col, width=2 if is_cur else 1)
            fp = atom.get('filmstrip_path', '')
            tp = atom.get('thumb_path', '')
            vis_p = fp if (fp and Path(fp).is_file()) else tp
            is_strip = bool(fp and Path(fp).is_file())
            if vis_p and Path(vis_p).is_file():
                with Image.open(vis_p) as tim:
                    rgb = tim.convert('RGB')
                    rgb.thumbnail((tile_w, tile_h), Image.Resampling.LANCZOS)
                    can = Image.new('RGB', (tile_w, tile_h), (10, 10, 14))
                    can.paste(rgb, ((tile_w - rgb.width) // 2, (tile_h - rgb.height) // 2))
                    im_sheet.paste(can, (x, y + 3))
            # Tag badge [A]..[E]
            badge_bg = (250, 204, 21) if is_cur else (30, 34, 42)
            badge_fg = (15, 15, 20) if is_cur else (245, 245, 250)
            draw.rectangle([x + 3, y + 5, x + 54, y + 21], fill=badge_bg)
            draw.text((x + 6, y + 7), f"[{labels[c_i]}]{' 3F' if is_strip else ' 1P'}", fill=badge_fg, font=font)

            m = re.search(r'SigLIP=([-0-9.]+)', cand.get('reason', ''))
            sig_s = m.group(1) if m else '?'
            crop_s = f"{atom.get('crop_zoom', 1.0):.2f}x"
            bug_s = "BUG" if atom.get('has_corner_bug', False) else "OK"
            src_t = (atom.get('source_title') or '')[:26]
            tr_s = (atom.get('transcript') or '').replace('\n', ' ').strip()[:38]
            db_s = f"{atom.get('audio_db', -60.0):.0f}dB" if atom.get('kind') == 'video' else 'IMG'
            cap1 = f"{aid[:26]} ({db_s})"
            cap2 = f"Sig={sig_s} | {atom.get('shot_size','?')} | {crop_s} {bug_s}"
            cap3 = f"{src_t} | {tr_s}" if tr_s else src_t
            draw.text((x, y + tile_h + 7), f"{cap1}\n{cap2}\n{cap3[:48]}", fill=(210, 215, 225) if is_cur else (160, 168, 180), font=font)

    out_p = out_dir / f"vlm_sheet_{s_idx+1:02d}.jpg"
    im_sheet.save(out_p, 'JPEG', quality=90)
    print(f"Saved VLM sheet -> {out_p}")
"#;
    let status = Command::new(py)
        .args(["-c", script])
        .arg(solved)
        .arg(vault)
        .arg(out_dir)
        .arg(rows_per_sheet.to_string())
        .arg(if only_priority { "1" } else { "0" })
        .status()?;
    if !status.success() {
        anyhow::bail!("VLM contact sheet renderer failed");
    }
    Ok(())
}

pub fn apply_director_lock_impl(
    tl: &mut SolvedTimeline,
    vs: &mut VaultStore,
    lock_val: &serde_json::Value,
) -> Result<(usize, usize, HashMap<usize, String>)> {
    let mut rejected_cnt = 0usize;
    let mut picked_cnt = 0usize;

    if let Some(rejs) = lock_val.get("reject_atoms").and_then(|v| v.as_array()) {
        let rej_set: std::collections::HashSet<&str> = rejs.iter().filter_map(|x| x.as_str()).collect();
        for a in &mut vs.atoms {
            if rej_set.contains(a.atom_id.as_str()) && a.clean {
                a.clean = false;
                rejected_cnt += 1;
            }
        }
    }

    if let Some(picks) = lock_val.get("picks").and_then(|v| v.as_object()) {
        for (k, v) in picks {
            if let (Ok(nid), Some(aid)) = (k.parse::<usize>(), v.as_str()) {
                if let Some(sn) = tl.nodes.iter_mut().find(|s| s.node.id == nid) {
                    sn.chosen_atom_id = Some(aid.to_string());
                    picked_cnt += 1;
                }
            }
        }
    }

    let mut notes = HashMap::new();
    if let Some(mnotes) = lock_val.get("missing_notes").and_then(|v| v.as_object()) {
        for (k, v) in mnotes {
            if let (Ok(nid), Some(txt)) = (k.parse::<usize>(), v.as_str()) {
                notes.insert(nid, txt.to_string());
            }
        }
    }
    Ok((picked_cnt, rejected_cnt, notes))
}

pub fn build_missing_checklist_md(
    tl: &SolvedTimeline,
    threshold: f64,
    notes: &HashMap<usize, String>,
) -> (usize, String) {
    let mut lines = vec![
        format!("# CineCore Missing-Source Checklist — {}", tl.project_name),
        String::new(),
        format!(
            "Các beat dưới ngưỡng `SigLIP < {:.3}` hoặc được đạo diễn đánh dấu thiếu nguồn sạch. Hãy thả thêm phim gốc (kèm `.srt` nếu có), clip, hoặc ảnh vào `local_sources/` rồi bấm **Ingest Local Movie / Folder** trên Director Studio (hoặc chạy `hunt-gaps`).",
            threshold
        ),
        String::new(),
        "| Beat | Timecode | Tier | SigLIP | Lời thoại (VO) | Gợi ý nguồn cần bổ sung |".to_string(),
        "| :--- | :--- | :--- | :--- | :--- | :--- |".to_string(),
    ];
    let mut weak_cnt = 0usize;
    for sn in &tl.nodes {
        let n = &sn.node;
        let sig = sn
            .top_candidates
            .first()
            .map(|c| parse_siglip_reason(&c.reason))
            .unwrap_or(-1.0);
        let note = notes.get(&n.id);
        if sn.chosen_atom_id.is_none() || sig < threshold || note.is_some() {
            weak_cnt += 1;
            let suggestion = note
                .cloned()
                .unwrap_or_else(|| n.effective_cue());
            lines.push(format!(
                "| N{:02} | {:.1}s-{:.1}s | {:?} | {:.3} | {} | {} |",
                n.id,
                n.start_ms as f64 / 1000.0,
                n.end_ms as f64 / 1000.0,
                n.tier,
                sig,
                n.narration.replace('|', "/"),
                suggestion.replace('|', "/")
            ));
        }
    }
    if weak_cnt == 0 {
        lines.push(format!("| - | - | - | >= {:.3} | Toàn bộ {} beat đều đạt ngưỡng chất lượng! | Không cần bổ sung thêm |", threshold, tl.nodes.len()));
    }
    (weak_cnt, lines.join("\n"))
}

fn run_proof_renderer(solved: &Path, vault: &Path, out_jpg: &Path) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"));
    let script = r#"
import json, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

solved = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
vault = json.loads(Path(sys.argv[2]).read_text(encoding='utf-8'))
out_jpg = Path(sys.argv[3])
atoms = {a['atom_id']: a for a in vault['atoms']}

nodes = solved['nodes']
tile_w, tile_h = 320, 180
label_w = 560
row_h = tile_h + 16
sheet = Image.new('RGB', (label_w + tile_w + 16, max(1, len(nodes)) * row_h + 44), (20, 22, 26))
draw = ImageDraw.Draw(sheet)
font = ImageFont.load_default()
draw.text((12, 10), f"CineCore v1.0 Proof: {solved['project_name']} | Cartridge: {solved['cartridge_name']} | Nodes: {len(nodes)}", fill=(250, 210, 80), font=font)

for i, sn in enumerate(nodes):
    y = 40 + i * row_h
    n = sn['node']
    aid = sn.get('chosen_atom_id')
    atom = atoms.get(aid, {}) if aid else {}
    reason = sn['top_candidates'][0]['reason'] if sn.get('top_candidates') else ''
    hdr = f"N{n['id']:02d} [{n['tier'].upper()} | {n['media_mode']} | {n['mood']}] {n['start_ms']/1000:.1f}s-{n['end_ms']/1000:.1f}s"
    meta = f"Shot: {atom.get('shot_size','?')} | Motion: {atom.get('motion_energy',0):.3f} | Crop: {atom.get('crop_zoom',1.0):.2f}x | Bug: {atom.get('has_corner_bug',False)}"
    cue = f"Cue: {n.get('visual_cue','')[:78]}"
    nar = f"VO:  {n.get('narration','')[:78]}"
    pick = f"Pick: {aid} ({reason[:62]})"
    draw.text((12, y + 8), f"{hdr}\n{meta}\n{cue}\n{nar}\n{pick}", fill=(235, 238, 242), font=font)

    tp = atom.get('thumb_path', '')
    if tp and Path(tp).is_file():
        with Image.open(tp) as im:
            rgb = im.convert('RGB')
            rgb.thumbnail((tile_w, tile_h), Image.Resampling.LANCZOS)
            can = Image.new('RGB', (tile_w, tile_h), (12, 12, 16))
            can.paste(rgb, ((tile_w - rgb.width) // 2, (tile_h - rgb.height) // 2))
            sheet.paste(can, (label_w, y))

out_jpg.parent.mkdir(parents=True, exist_ok=True)
sheet.save(out_jpg, 'JPEG', quality=90)
print(f"Saved proof sheet -> {out_jpg}")
"#;
    let status = Command::new(py)
        .args(["-c", script])
        .arg(solved)
        .arg(vault)
        .arg(out_jpg)
        .status()?;
    if !status.success() {
        anyhow::bail!("Proof sheet renderer failed");
    }
    Ok(())
}

fn populate_photo_focal_points(vs: &mut VaultStore) -> usize {
    let mut updated = 0usize;
    for atom in &mut vs.atoms {
        if atom.is_photo() && Path::new(&atom.uri).is_file() {
            if let Ok(fp) = detect_image_focal_point(Path::new(&atom.uri)) {
                atom.focal_x = fp.x;
                atom.focal_y = fp.y;
                updated += 1;
            }
        }
    }
    updated
}

fn run_init_verb(
    project_dir: &Path,
    topic: &str,
    title: &str,
    plugin: &str,
    plugins_dir: &Path,
    srt: Option<&Path>,
    voice: &str,
    bgm: &str,
) -> Result<PathBuf> {
    std::fs::create_dir_all(project_dir.join("vault"))?;
    std::fs::create_dir_all(project_dir.join("gfx"))?;
    std::fs::create_dir_all(project_dir.join("audit"))?;
    std::fs::create_dir_all(project_dir.join("export"))?;

    let manifest_path = project_dir.join("sources.json");
    if !manifest_path.is_file() {
        SourceManifest {
            topic: topic.to_string(),
            sources: Vec::new(),
        }
        .save(&manifest_path)?;
    }

    let spec = load_style_plugin(plugins_dir, plugin)
        .map(|(_, c, _)| c)
        .unwrap_or_else(|_| {
            serde_json::from_str(&format!(r#"{{"name":"{plugin}"}}"#))
                .expect("valid default CartridgeSpec")
        });

    let proj_name = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cinecore_proj")
        .to_string();

    let bp = if let Some(s) = srt.filter(|p| p.is_file()) {
        compile_blueprint_from_srt(&proj_name, title, s, voice, bgm, &spec)?
    } else {
        DirectorBlueprint {
            project_name: proj_name,
            video_title: title.to_string(),
            watermark_label: "CINECORE".into(),
            voice_path: voice.to_string(),
            srt_path: String::new(),
            bgm_path: bgm.to_string(),
            bgm_by_mood: HashMap::new(),
            nodes: vec![cinecore_ir::StoryNode {
                id: 1,
                start_ms: 0,
                end_ms: 4000,
                narration: format!("Opening hook about {topic}."),
                visual_cue: topic.to_string(),
                tier: cinecore_ir::BeatTier::Hero,
                media_mode: cinecore_ir::MediaMode::Film,
                mood: cinecore_ir::Mood::Curious,
                is_hook: true,
                is_title_card: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    };

    let bp_path = project_dir.join("blueprint.json");
    bp.save(&bp_path)?;
    Ok(bp_path)
}

fn resolve_audit_font_esc() -> String {
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for c in candidates {
        if Path::new(c).is_file() {
            return c.replace('\\', "/").replace(':', r"\:");
        }
    }
    "arial".to_string()
}

fn render_audit_reel_ffmpeg(
    tl: &SolvedTimeline,
    vs: &VaultStore,
    rep: &TimelineCritiqueReport,
    out_jpg: &Path,
) -> Result<()> {
    if tl.nodes.is_empty() {
        bail!("Cannot render audit reel: SolvedTimeline has 0 beats.");
    }
    if let Some(p) = out_jpg.parent() {
        std::fs::create_dir_all(p)?;
    }

    let atom_map: HashMap<&str, &cinecore_ir::MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let weak_map: HashMap<usize, &cinecore_critic::BeatCritique> =
        rep.weak_beats.iter().map(|w| (w.beat_id, w)).collect();

    let tmp_dir = out_jpg
        .parent()
        .unwrap_or(Path::new("."))
        .join("_audit_tmp");
    std::fs::create_dir_all(&tmp_dir)?;
    let font_esc = resolve_audit_font_esc();

    let tiles = tl.nodes.iter().take(24).collect::<Vec<_>>();
    let cols = 4usize.min(tiles.len()).max(1);
    let rows = (tiles.len() + cols - 1) / cols;
    let tile_w = 360usize;
    let tile_h = 202usize;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);

    let mut filter_parts: Vec<String> = Vec::new();
    let mut layout_coords: Vec<String> = Vec::new();

    for (idx, sn) in tiles.iter().enumerate() {
        let n = &sn.node;
        let atom = sn
            .chosen_atom_id
            .as_deref()
            .and_then(|aid| atom_map.get(aid).copied());

        let img_src = atom
            .and_then(|a| {
                [a.thumb_path.as_str(), a.filmstrip_path.as_str(), a.uri.as_str()]
                    .into_iter()
                    .find(|p| !p.is_empty() && Path::new(p).is_file())
            });

        if let Some(p) = img_src {
            let p_path = Path::new(p);
            let ext = p_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_vid = matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi");
            if is_vid {
                let ss = atom.map(|a| a.start_ms as f64 / 1000.0).unwrap_or(0.0);
                cmd.args(["-ss", &format!("{ss:.2}"), "-i"]).arg(p_path);
            } else {
                cmd.args(["-loop", "1", "-t", "0.2", "-i"]).arg(p_path);
            }
        } else {
            cmd.args(["-f", "lavfi", "-i", "color=c=#141923:s=360x202:d=1"]);
        }

        let shot = atom.map(|a| format!("{:?}", a.shot_size)).unwrap_or_else(|| "NONE".into());
        let bug_flag = if atom.map(|a| a.has_corner_bug).unwrap_or(false) {
            " BUG"
        } else {
            ""
        };
        let weak_flag = if let Some(wb) = weak_map.get(&n.id) {
            format!(" LOW:{:.1}", wb.overall_score)
        } else {
            " OK".into()
        };
        let top_txt = format!(
            "N{:02} {:.1}-{:.1}s [{:?}] {}{}{}",
            n.id,
            n.start_ms as f64 / 1000.0,
            n.end_ms as f64 / 1000.0,
            n.tier,
            shot,
            bug_flag,
            weak_flag
        );
        let cue_short: String = n.effective_cue().chars().take(40).collect();
        let bot_txt = format!("{:?} | {}", n.mood, cue_short.replace('\n', " "));

        let top_f = tmp_dir.join(format!("t_{idx}.txt"));
        let bot_f = tmp_dir.join(format!("b_{idx}.txt"));
        std::fs::write(&top_f, &top_txt)?;
        std::fs::write(&bot_f, &bot_txt)?;

        let top_esc = top_f.to_string_lossy().replace('\\', "/").replace(':', r"\:");
        let bot_esc = bot_f.to_string_lossy().replace('\\', "/").replace(':', r"\:");

        let box_col = if weak_map.contains_key(&n.id) {
            "#7f1d1d@0.85"
        } else {
            "black@0.72"
        };
        let mut chain = format!(
            "[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,scale={tile_w}:{tile_h}:force_original_aspect_ratio=decrease,\
             pad={tile_w}:{tile_h}:(ow-iw)/2:(oh-ih)/2:color=#0b0f17,setsar=1,\
             drawbox=x=0:y=0:w=iw:h=24:color={box_col}:t=fill,\
             drawtext=fontfile='{font_esc}':textfile='{top_esc}':fontcolor=white:fontsize=13:x=6:y=5,\
             drawbox=x=0:y=ih-22:w=iw:h=22:color=black@0.72:t=fill,\
             drawtext=fontfile='{font_esc}':textfile='{bot_esc}':fontcolor=#cbd5e1:fontsize=12:x=6:y=h-17"
        );
        chain.push_str(&format!("[v{idx}]"));
        filter_parts.push(chain);

        let cx = (idx % cols) * tile_w;
        let cy = (idx / cols) * tile_h;
        layout_coords.push(format!("{cx}_{cy}"));
    }

    let grid_w = cols * tile_w;
    let has_voice = !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file();
    if has_voice {
        cmd.arg("-i").arg(&tl.voice_path);
    }

    let grid_lbl = if tiles.len() == 1 {
        "[v0]".to_string()
    } else {
        let inputs: String = (0..tiles.len()).map(|i| format!("[v{i}]")).collect();
        filter_parts.push(format!(
            "{inputs}xstack=inputs={}:layout={}:fill=#0b0f17[grid]",
            tiles.len(),
            layout_coords.join("|")
        ));
        "[grid]".to_string()
    };

    let _ = rows;
    if has_voice {
        let v_idx = tiles.len();
        filter_parts.push(format!(
            "[{v_idx}:a]aformat=channel_layouts=mono,showwavespic=s={grid_w}x84:colors=#38bdf8|#0ea5e9[wave]"
        ));
        filter_parts.push(format!("{grid_lbl}[wave]vstack=inputs=2[final]"));
    } else {
        filter_parts.push(format!("{grid_lbl}copy[final]"));
    }

    let status = cmd
        .args(["-filter_complex", &filter_parts.join(";"), "-map", "[final]", "-frames:v", "1", "-q:v", "2"])
        .arg(out_jpg)
        .status()?;

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !status.success() {
        bail!("FFmpeg audit_reel render failed with exit status {status}");
    }
    Ok(())
}

fn run_audit_verb(
    solved: &Path,
    vault: &Path,
    plugin: &str,
    plugins_dir: &Path,
    out_dir: &Path,
    sound_plan: Option<&Path>,
    gfx_plan: Option<&Path>,
    threshold: f64,
) -> Result<(TimelineCritiqueReport, PathBuf)> {
    std::fs::create_dir_all(out_dir)?;
    let mut tl = SolvedTimeline::load(solved)?;
    let vs = VaultStore::load(vault)?;
    let spec = resolve_cartridge_or_plugin(None, Some(plugin.to_string()), plugins_dir)?;
    let sp = match sound_plan {
        Some(p) if p.is_file() => Some(SoundDesignPlan::load(p)?),
        _ => None,
    };
    let mut gp = match gfx_plan {
        Some(p) if p.is_file() => Some(MotionGfxPlan::load(p)?),
        _ => None,
    };
    let rep = critique_and_refine(
        &mut tl,
        &vs,
        &spec,
        sp.as_ref(),
        gp.as_mut(),
        threshold,
        false,
    );
    rep.save(&out_dir.join("audit_report.json"))?;
    std::fs::write(out_dir.join("audit_report.md"), rep.to_markdown())?;
    let reel_jpg = out_dir.join("audit_reel.jpg");
    render_audit_reel_ffmpeg(&tl, &vs, &rep, &reel_jpg)?;
    Ok((rep, reel_jpg))
}

fn pre_apply_lock_before_solve(
    bp: &mut DirectorBlueprint,
    vs: &mut VaultStore,
    lock_val: &serde_json::Value,
) -> (usize, usize) {
    let mut rejected = 0usize;
    if let Some(rejs) = lock_val.get("reject_atoms").and_then(|v| v.as_array()) {
        let rej_set: std::collections::HashSet<&str> =
            rejs.iter().filter_map(|x| x.as_str()).collect();
        for a in &mut vs.atoms {
            if rej_set.contains(a.atom_id.as_str()) && a.clean {
                a.clean = false;
                rejected += 1;
            }
        }
    }

    let clean_ids: std::collections::HashSet<&str> = vs
        .atoms
        .iter()
        .filter(|a| a.clean)
        .map(|a| a.atom_id.as_str())
        .collect();

    let mut pinned = 0usize;
    if let Some(picks) = lock_val.get("picks").and_then(|v| v.as_object()) {
        for (k, v) in picks {
            if let (Ok(nid), Some(aid)) = (k.parse::<usize>(), v.as_str()) {
                if clean_ids.contains(aid) {
                    if let Some(node) = bp.nodes.iter_mut().find(|n| n.id == nid) {
                        node.pinned_atom_id = Some(aid.to_string());
                        pinned += 1;
                    }
                }
            }
        }
    }
    (pinned, rejected)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct EditPackCandidate {
    slot: String,
    atom_id: String,
    source_id: String,
    source_title: String,
    kind: String,
    start_ms: u64,
    end_ms: u64,
    scene_id: String,
    shot_size: String,
    has_lip_flap: bool,
    siglip: f64,
    recall_source: String,
    prev_srt: String,
    in_srt: String,
    next_srt: String,
    scene_context: String,
    visual_tags: String,
    event_arc_id: String,
    chain_links: String,
    #[serde(default)]
    has_burned_subs: bool,
    #[serde(default)]
    has_streamer_pip: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct EditPackBeat {
    beat_id: usize,
    start_ms: u64,
    end_ms: u64,
    tier: String,
    channel: String,
    mood: String,
    narration: String,
    visual_cue: String,
    status: String, // "REVIEW" | "AUTO_OK" | "GFX"
    current_atom_id: String,
    candidates: Vec<EditPackCandidate>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct EditPackSummary {
    total_beats_in_range: usize,
    review_beats: usize,
    auto_ok_beats: usize,
    gfx_beats: usize,
    token_savings_pct: f64,
    batches: Vec<String>,
}

fn trunc_chars(s: &str, max_chars: usize) -> String {
    let normalized: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        normalized
    } else {
        let head: String = normalized.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn fmt_mmss(ms: u64) -> String {
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

fn should_auto_accept_beat(sn: &SolvedNode, smart: bool, auto_accept_siglip: f64) -> bool {
    if !smart
        || sn.needs_refill
        || sn.node.tier != BeatTier::Broll
        || sn.node.channel.eq_ignore_ascii_case("gfx")
        || sn.node.pinned_atom_id.is_some()
        || sn.chosen_atom_id.is_none()
    {
        return false;
    }

    let chosen_id = sn.chosen_atom_id.as_deref().unwrap_or("");
    let top1_sig = sn
        .top_candidates
        .iter()
        .find(|c| c.atom_id == chosen_id)
        .or_else(|| sn.top_candidates.first())
        .map(|c| parse_siglip_reason(&c.reason))
        .unwrap_or(-1.0);
    if top1_sig < auto_accept_siglip {
        return false;
    }
    let top2_sig = sn
        .top_candidates
        .iter()
        .filter(|c| c.atom_id != chosen_id)
        .map(|c| parse_siglip_reason(&c.reason))
        .fold(f64::NEG_INFINITY, f64::max);
    top2_sig == f64::NEG_INFINITY || (top1_sig - top2_sig >= 0.025) || sn.top_candidates.len() < 2
}

fn build_atom_context_envelope(
    atom: &MediaAtom,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    digests: &HashMap<String, VideoDigest>,
) -> (String, String, String, String) {
    let mut prev_parts: Vec<String> = Vec::new();
    let mut next_parts: Vec<String> = Vec::new();
    if !atom.is_photo() {
        if let Some(siblings) = by_source.get(atom.source_id.as_str()) {
            for sib in siblings {
                if sib.atom_id == atom.atom_id || sib.transcript.trim().is_empty() {
                    continue;
                }
                if sib.end_ms <= atom.start_ms.saturating_add(500)
                    && atom.start_ms.saturating_sub(sib.start_ms) <= 15_000
                {
                    prev_parts.push(sib.transcript.trim().to_string());
                } else if sib.start_ms >= atom.end_ms.saturating_sub(500)
                    && sib.start_ms.saturating_sub(atom.end_ms) <= 15_000
                {
                    next_parts.push(sib.transcript.trim().to_string());
                }
            }
        }
    }

    let prev_srt = trunc_chars(&prev_parts.join(" "), 80);
    let in_srt = trunc_chars(&atom.transcript, 80);
    let next_srt = trunc_chars(&next_parts.join(" "), 80);

    let mut ctx_parts: Vec<String> = Vec::new();
    if !atom.context_text.trim().is_empty() {
        ctx_parts.push(trunc_chars(&atom.context_text, 140));
    }
    if !atom.action_caption.trim().is_empty() {
        let ac = trunc_chars(&atom.action_caption, 90);
        if !ctx_parts.iter().any(|p| p.to_lowercase().contains(&ac.to_lowercase())) {
            ctx_parts.push(ac);
        }
    }
    if prev_srt.is_empty() && in_srt.is_empty() && next_srt.is_empty() {
        if let Some(dg) = digests.get(&atom.source_id) {
            if !dg.summary_transcript.trim().is_empty() {
                let sc_txt = trunc_chars(&dg.summary_transcript, 100);
                if !ctx_parts.iter().any(|p| p.to_lowercase().contains(&sc_txt.to_lowercase())) {
                    ctx_parts.push(format!("SourceCtx: {sc_txt}"));
                }
            } else if !dg.key_topics.is_empty() {
                ctx_parts.push(format!("Topics: {}", dg.key_topics.iter().take(6).cloned().collect::<Vec<_>>().join(", ")));
            }
        }
    }
    let scene_context = trunc_chars(&ctx_parts.join(" | "), 180);
    (prev_srt, in_srt, next_srt, scene_context)
}

fn atom_compatible_for_node(node: &cinecore_ir::StoryNode, atom: &MediaAtom) -> bool {
    if !atom.clean {
        return false;
    }
    match node.media_mode {
        MediaMode::Photo if !atom.is_photo() => return false,
        MediaMode::Film if atom.is_photo() => return false,
        MediaMode::Interview if atom.phase != "interview" => return false,
        _ => {}
    }
    if let Some(req_scope) = &node.required_scope {
        if !atom.tags.iter().any(|t| t == req_scope) {
            return false;
        }
    }
    true
}

fn too_close_in_pool(atom: &MediaAtom, picked: &[&MediaAtom]) -> bool {
    for other in picked {
        if other.atom_id == atom.atom_id {
            return true;
        }
        if !atom.is_photo()
            && !other.is_photo()
            && atom.source_id == other.source_id
            && atom.start_ms.abs_diff(other.start_ms) < 6_000
        {
            return true;
        }
        if !atom.phash.is_empty()
            && !other.phash.is_empty()
            && cinecore_solver::phash_hamming(&atom.phash, &other.phash) <= 4
        {
            return true;
        }
    }
    false
}

fn make_edit_pack_candidate(
    slot_num: usize,
    atom: &MediaAtom,
    siglip: f64,
    recall_source: &str,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    digests: &HashMap<String, VideoDigest>,
) -> EditPackCandidate {
    let (prev_srt, in_srt, next_srt, scene_context) =
        build_atom_context_envelope(atom, by_source, digests);
    let visual_tags = atom
        .scene_card
        .as_ref()
        .map(|sc| {
            let vibe = sc.vibes.first().cloned().unwrap_or_default();
            format!("{}|{}|{}", sc.footage_type, sc.composition, vibe)
        })
        .unwrap_or_default();
    let chain_links = format!(
        "{}->{}->{}",
        atom.prev_atom_id.as_deref().unwrap_or("-"),
        atom.atom_id,
        atom.next_atom_id.as_deref().unwrap_or("-")
    );
    EditPackCandidate {
        slot: format!("C{slot_num}"),
        atom_id: atom.atom_id.clone(),
        source_id: atom.source_id.clone(),
        source_title: trunc_chars(&atom.source_title, 48),
        kind: atom.kind.clone(),
        start_ms: atom.start_ms,
        end_ms: atom.end_ms,
        scene_id: atom.scene_id.clone(),
        shot_size: format!("{:?}", atom.shot_size),
        has_lip_flap: atom.has_lip_flap,
        siglip,
        recall_source: recall_source.to_string(),
        prev_srt,
        in_srt,
        next_srt,
        scene_context,
        visual_tags,
        event_arc_id: atom.event_arc_id.clone(),
        chain_links,
        has_burned_subs: atom.has_burned_subs,
        has_streamer_pip: atom.has_streamer_pip,
    }
}

fn collect_diverse_candidates_for_beat(
    sn: &SolvedNode,
    vs: &VaultStore,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    atom_map: &HashMap<&str, &MediaAtom>,
    top_k: usize,
) -> Vec<EditPackCandidate> {
    let k = top_k.max(1);
    let mut picked_atoms: Vec<&MediaAtom> = Vec::new();
    let mut rows: Vec<(&MediaAtom, f64, &'static str)> = Vec::new();

    // Slot 1: always start with Cosine's chosen atom so LLM sees current pick vs alternatives
    if let Some(cid) = sn.chosen_atom_id.as_deref() {
        if let Some(&atom) = atom_map.get(cid) {
            if atom.clean {
                let sig = sn
                    .top_candidates
                    .iter()
                    .find(|c| c.atom_id == cid)
                    .map(|c| parse_siglip_reason(&c.reason))
                    .unwrap_or(0.0);
                picked_atoms.push(atom);
                rows.push((atom, sig, "cosine"));
            }
        }
    }

    // Reserve at least 1 slot for Context-Recall when k >= 3 so Cosine can't crowd out context hits
    let cosine_cap = if k >= 3 { k - 1 } else { k };
    for cand in &sn.top_candidates {
        if rows.len() >= cosine_cap {
            break;
        }
        let Some(&atom) = atom_map.get(cand.atom_id.as_str()) else {
            continue;
        };
        if !atom.clean || too_close_in_pool(atom, &picked_atoms) {
            continue;
        }
        let sig = parse_siglip_reason(&cand.reason);
        picked_atoms.push(atom);
        rows.push((atom, sig, "cosine"));
    }

    // Stage-1b Context Recall: scan SRT neighbors + VideoDigest + scene captions when cosine misses story context
    if rows.len() < k {
        let q_text = format!(
            "{} {} {}",
            sn.node.effective_cue(),
            sn.node.narration,
            sn.node.required_characters.join(" ")
        );
        let q_terms = cinecore_hunter::firewall::tokenize_terms(&q_text);
        if !q_terms.is_empty() {
            let mut ctx_scored: Vec<(usize, f64, &MediaAtom)> = Vec::new();
            let sig_lookup: HashMap<&str, f64> = sn
                .top_candidates
                .iter()
                .map(|c| (c.atom_id.as_str(), parse_siglip_reason(&c.reason)))
                .collect();

            for atom in &vs.atoms {
                if !atom_compatible_for_node(&sn.node, atom) || too_close_in_pool(atom, &picked_atoms) {
                    continue;
                }
                let (prev_srt, in_srt, next_srt, scene_ctx) =
                    build_atom_context_envelope(atom, by_source, &vs.video_digests);
                let hay = format!(
                    "{} {} {} {} {}",
                    prev_srt, in_srt, next_srt, scene_ctx, atom.source_title
                );
                let h_terms = cinecore_hunter::firewall::tokenize_terms(&hay);
                let overlap = q_terms.intersection(&h_terms).count();
                if overlap >= 2 {
                    let sig = sig_lookup.get(atom.atom_id.as_str()).copied().unwrap_or(0.0);
                    ctx_scored.push((overlap, sig, atom));
                }
            }
            ctx_scored.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            });

            let mut added_ctx = 0usize;
            for (_, sig, atom) in ctx_scored {
                if rows.len() >= k || added_ctx >= 2 {
                    break;
                }
                if too_close_in_pool(atom, &picked_atoms) {
                    continue;
                }
                picked_atoms.push(atom);
                rows.push((atom, sig, "context"));
                added_ctx += 1;
            }
        }
    }

    // Backfill remaining slots up to k from Stage-1 Cosine list if still open
    for cand in &sn.top_candidates {
        if rows.len() >= k {
            break;
        }
        let Some(&atom) = atom_map.get(cand.atom_id.as_str()) else {
            continue;
        };
        if !atom.clean || too_close_in_pool(atom, &picked_atoms) {
            continue;
        }
        let sig = parse_siglip_reason(&cand.reason);
        picked_atoms.push(atom);
        rows.push((atom, sig, "cosine"));
    }

    rows.into_iter()
        .enumerate()
        .map(|(i, (atom, sig, rsrc))| {
            make_edit_pack_candidate(i + 1, atom, sig, rsrc, by_source, &vs.video_digests)
        })
        .collect()
}

fn render_edit_pack_sheet_ffmpeg(
    batch_beats: &[EditPackBeat],
    atom_map: &HashMap<&str, &MediaAtom>,
    top_k: usize,
    out_jpg: &Path,
) -> Result<bool> {
    let review_beats: Vec<&EditPackBeat> = batch_beats
        .iter()
        .filter(|b| b.status == "REVIEW" && !b.candidates.is_empty())
        .collect();
    if review_beats.is_empty() {
        return Ok(false);
    }
    if let Some(p) = out_jpg.parent() {
        std::fs::create_dir_all(p)?;
    }

    let tmp_dir = out_jpg
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!("_ep_tmp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    let font_esc = resolve_audit_font_esc();

    let cols = top_k.max(1);
    let tile_w = 240usize;
    let tile_h = 136usize;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);

    let mut filter_parts: Vec<String> = Vec::new();
    let mut layout_coords: Vec<String> = Vec::new();
    let mut total_inputs = 0usize;

    for (r_idx, beat) in review_beats.iter().enumerate() {
        for c_idx in 0..cols {
            let cy = r_idx * tile_h;
            let cx = c_idx * tile_w;
            layout_coords.push(format!("{cx}_{cy}"));
            let idx = total_inputs;
            total_inputs += 1;

            if let Some(cand) = beat.candidates.get(c_idx) {
                let atom = atom_map.get(cand.atom_id.as_str()).copied();
                let img_src = atom.and_then(|a| {
                    [a.thumb_path.as_str(), a.filmstrip_path.as_str(), a.uri.as_str()]
                        .into_iter()
                        .find(|p| !p.is_empty() && Path::new(p).is_file())
                });
                if let Some(p) = img_src {
                    let p_path = Path::new(p);
                    let ext = p_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi") {
                        let ss = cand.start_ms as f64 / 1000.0;
                        cmd.args(["-ss", &format!("{ss:.2}"), "-i"]).arg(p_path);
                    } else {
                        cmd.args(["-loop", "1", "-t", "0.2", "-i"]).arg(p_path);
                    }
                } else {
                    cmd.args(["-f", "lavfi", "-i", "color=c=#141923:s=240x136:d=1"]);
                }

                let sp_flag = if cand.has_lip_flap { "SP" } else { "OK" };
                let recall_flag = if cand.recall_source == "context" { "CTX" } else { "" };
                let top_txt = format!(
                    "B{:03}-{} {} {} {}",
                    beat.beat_id,
                    cand.slot,
                    fmt_mmss(cand.start_ms),
                    sp_flag,
                    recall_flag
                );
                let src_short = trunc_chars(&cand.source_id, 14);
                let bot_txt = format!("Sig={:.2} | {} | {}", cand.siglip, cand.shot_size, src_short);

                let top_f = tmp_dir.join(format!("t_{idx}.txt"));
                let bot_f = tmp_dir.join(format!("b_{idx}.txt"));
                std::fs::write(&top_f, top_txt.trim())?;
                std::fs::write(&bot_f, &bot_txt)?;
                let top_esc = top_f.to_string_lossy().replace('\\', "/").replace(':', r"\:");
                let bot_esc = bot_f.to_string_lossy().replace('\\', "/").replace(':', r"\:");

                let hdr_col = if c_idx == 0 { "#14532d@0.88" } else { "#0f172a@0.85" };
                filter_parts.push(format!(
                    "[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,setsar=1,\
                     scale={tile_w}:{tile_h}:force_original_aspect_ratio=decrease,\
                     pad={tile_w}:{tile_h}:(ow-iw)/2:(oh-ih)/2:color=#0b0f17,setsar=1,\
                     drawbox=x=0:y=0:w=iw:h=18:color={hdr_col}:t=fill,\
                     drawtext=fontfile='{font_esc}':textfile='{top_esc}':fontcolor=white:fontsize=11:x=4:y=4,\
                     drawbox=x=0:y=ih-16:w=iw:h=16:color=black@0.72:t=fill,\
                     drawtext=fontfile='{font_esc}':textfile='{bot_esc}':fontcolor=#cbd5e1:fontsize=10:x=4:y=h-13[v{idx}]"
                ));
            } else {
                cmd.args(["-f", "lavfi", "-i", "color=c=#0b0f17:s=240x136:d=1"]);
                filter_parts.push(format!("[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,setsar=1[v{idx}]"));
            }
        }
    }

    if total_inputs == 1 {
        filter_parts.push("[v0]copy[final]".to_string());
    } else {
        let inputs: String = (0..total_inputs).map(|i| format!("[v{i}]")).collect();
        filter_parts.push(format!(
            "{inputs}xstack=inputs={total_inputs}:layout={}:fill=#0b0f17[final]",
            layout_coords.join("|")
        ));
    }

    let filter_script = tmp_dir.join("filter.txt");
    std::fs::write(&filter_script, filter_parts.join(";\n"))?;

    let status = cmd
        .arg("-filter_complex_script")
        .arg(&filter_script)
        .args(["-map", "[final]", "-frames:v", "1", "-q:v", "4"])
        .arg(out_jpg)
        .status()?;

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !status.success() {
        bail!("FFmpeg edit-pack sheet render failed with exit status {status}");
    }
    Ok(true)
}

fn build_batch_brief_md(
    batch_num: usize,
    beats: &[EditPackBeat],
    sheet_name: Option<&str>,
    chains: &[ShotChainSuggestion],
) -> String {
    let mut md = format!("# EditPack Batch {batch_num:02} — Contextual Director Review\n\n");
    if let Some(sn) = sheet_name {
        md.push_str(&format!("- **Contact Sheet**: `{sn}` (Rows = `REVIEW` beats, Cols = `C1`..`Ck`; `C1` green = Cosine current pick)\n"));
    }
    md.push_str("- **Output Format**: Pick one `atom_id` per `REVIEW` beat into `lock.json` (`{\"picks\": {\"<beat_id>\": \"<atom_id>\"}, \"reject_atoms\": [...]}`), keeping every chosen `atom_id` unique.\n\n");

    if !chains.is_empty() {
        md.push_str("## Suggested Shot-Chains (Continuous In-Arc Sequences)\n");
        for ch in chains {
            let b_str = ch.beat_ids.iter().map(|b| format!("B{b:03}")).collect::<Vec<_>>().join("->");
            let a_str = ch.atom_ids.join(" -> ");
            md.push_str(&format!(
                "- **{b_str}** (`{}` | `{}`): `{a_str}` — {}\n",
                ch.event_arc_id,
                ch.source_id,
                trunc_chars(&ch.summary, 95)
            ));
        }
        md.push('\n');
    }

    for b in beats {
        let t0 = fmt_mmss(b.start_ms);
        let t1 = fmt_mmss(b.end_ms);
        if b.status == "GFX" {
            md.push_str(&format!("### B{:03} ({t0}-{t1}) [GFX | {}]\n- Narration: \"{}\"\n\n", b.beat_id, b.tier, trunc_chars(&b.narration, 110)));
            continue;
        }
        if b.status == "AUTO_OK" {
            md.push_str(&format!(
                "### B{:03} ({t0}-{t1}) [AUTO_OK | keep `{}`]\n- Narration: \"{}\"\n\n",
                b.beat_id,
                b.current_atom_id,
                trunc_chars(&b.narration, 110)
            ));
            continue;
        }
        md.push_str(&format!(
            "### B{:03} ({t0}-{t1}) [REVIEW | {} | {} | current=`{}`]\n",
            b.beat_id, b.tier, b.mood, b.current_atom_id
        ));
        md.push_str(&format!("- **Voice**: \"{}\"\n", trunc_chars(&b.narration, 140)));
        md.push_str(&format!("- **Visual Cue**: `{}`\n", trunc_chars(&b.visual_cue, 110)));
        for c in &b.candidates {
            let sp = if c.has_lip_flap { "speech" } else { "silent" };
            let mut ctx_line = Vec::new();
            if !c.prev_srt.is_empty() {
                ctx_line.push(format!("prev:\"{}\"", c.prev_srt));
            }
            if !c.in_srt.is_empty() {
                ctx_line.push(format!("in:\"{}\"", c.in_srt));
            }
            if !c.next_srt.is_empty() {
                ctx_line.push(format!("next:\"{}\"", c.next_srt));
            }
            if !c.scene_context.is_empty() {
                ctx_line.push(c.scene_context.clone());
            }
            let ctx_joined = if ctx_line.is_empty() {
                c.source_title.clone()
            } else {
                ctx_line.join(" | ")
            };
            let arc_tag = if c.event_arc_id.is_empty() {
                String::new()
            } else {
                format!(" | arc={}", c.event_arc_id)
            };
            let link_tag = if c.chain_links.is_empty()
                || (c.chain_links.starts_with("-->") && c.chain_links.ends_with("->-"))
            {
                String::new()
            } else {
                format!(" | link={}", c.chain_links)
            };
            let mut flags_tag = String::new();
            if c.has_burned_subs {
                flags_tag.push_str(" | SUB!");
            }
            if c.has_streamer_pip {
                flags_tag.push_str(" | PIP!");
            }
            if b.tier == "hero" {
                flags_tag.push_str(&format!(" | [FACT-CHECK: {}]", c.source_title));
            }
            md.push_str(&format!(
                "  - **{}** `{}` [{} {} {} | Sig={:.3} | {} | {} | {}{arc_tag}{link_tag}{flags_tag}]: {}\n",
                c.slot,
                c.atom_id,
                c.kind,
                c.shot_size,
                sp,
                c.siglip,
                fmt_mmss(c.start_ms),
                c.recall_source,
                c.source_id,
                ctx_joined
            ));
        }
        md.push('\n');
    }
    md
}

fn run_edit_pack_verb(
    solved_path: &Path,
    vault_path: &Path,
    out_dir: &Path,
    batch_size: usize,
    top_k: usize,
    start_beat: Option<usize>,
    end_beat: Option<usize>,
    smart: bool,
    auto_accept_siglip: f64,
) -> Result<EditPackSummary> {
    let solved = SolvedTimeline::load(solved_path)?;
    let vs = VaultStore::load(vault_path)?;
    std::fs::create_dir_all(out_dir)?;

    let atom_map: HashMap<&str, &MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut by_source: HashMap<&str, Vec<&MediaAtom>> = HashMap::new();
    for a in &vs.atoms {
        if a.clean {
            by_source.entry(a.source_id.as_str()).or_default().push(a);
        }
    }
    for list in by_source.values_mut() {
        list.sort_by_key(|a| a.start_ms);
    }

    let kept_solved: Vec<SolvedNode> = solved
        .nodes
        .iter()
        .filter(|sn| {
            start_beat.map(|s| sn.node.id >= s).unwrap_or(true)
                && end_beat.map(|e| sn.node.id <= e).unwrap_or(true)
        })
        .cloned()
        .collect();
    if kept_solved.is_empty() {
        bail!("No beats matched the requested range.");
    }

    let mut review_beats = 0usize;
    let mut auto_ok_beats = 0usize;
    let mut gfx_beats = 0usize;
    let mut packed_beats: Vec<EditPackBeat> = Vec::with_capacity(kept_solved.len());

    for sn in &kept_solved {
        let n = &sn.node;
        let current_atom_id = sn.chosen_atom_id.clone().unwrap_or_default();
        if n.channel.eq_ignore_ascii_case("gfx") {
            gfx_beats += 1;
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "GFX".into(),
                current_atom_id,
                candidates: Vec::new(),
            });
        } else if should_auto_accept_beat(sn, smart, auto_accept_siglip) {
            auto_ok_beats += 1;
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "AUTO_OK".into(),
                current_atom_id,
                candidates: Vec::new(),
            });
        } else {
            review_beats += 1;
            let candidates =
                collect_diverse_candidates_for_beat(sn, &vs, &by_source, &atom_map, top_k);
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "REVIEW".into(),
                current_atom_id,
                candidates,
            });
        }
    }

    let bsize = batch_size.max(1);
    let mut batch_files: Vec<String> = Vec::new();
    for (idx, (chunk, sn_chunk)) in packed_beats
        .chunks(bsize)
        .zip(kept_solved.chunks(bsize))
        .enumerate()
    {
        let bnum = idx + 1;
        let sheet_name = format!("batch_{bnum:02}_sheet.jpg");
        let brief_name = format!("batch_{bnum:02}_brief.md");
        let manifest_name = format!("batch_{bnum:02}_manifest.json");

        let has_sheet = render_edit_pack_sheet_ffmpeg(
            chunk,
            &atom_map,
            top_k,
            &out_dir.join(&sheet_name),
        )?;
        let chains = detect_shot_chains(sn_chunk, &vs, 2);
        let brief_md = build_batch_brief_md(
            bnum,
            chunk,
            if has_sheet { Some(sheet_name.as_str()) } else { None },
            &chains,
        );
        std::fs::write(out_dir.join(&brief_name), brief_md)?;
        std::fs::write(
            out_dir.join(&manifest_name),
            serde_json::to_string_pretty(chunk)?,
        )?;
        batch_files.push(brief_name);
    }

    let total = packed_beats.len();
    let token_savings_pct = if total == 0 {
        0.0
    } else {
        ((auto_ok_beats + gfx_beats) as f64 / total as f64) * 100.0
    };
    let summary = EditPackSummary {
        total_beats_in_range: total,
        review_beats,
        auto_ok_beats,
        gfx_beats,
        token_savings_pct,
        batches: batch_files,
    };
    std::fs::write(
        out_dir.join("edit_pack_summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )?;
    Ok(summary)
}

#[derive(Debug, Clone)]
struct RefillBeatItem {
    beat_id: usize,
    start_ms: u64,
    end_ms: u64,
    siglip: f64,
    reason: String,
    narration: String,
    suggested_gfx: &'static str,
}

fn parse_siglip_value(text: &str) -> Option<f64> {
    let (_, rest) = text.split_once("SigLIP=")?;
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    num.parse::<f64>().ok()
}

fn suggest_fallback_gfx_template(narration: &str, visual_cue: &str) -> &'static str {
    let combined = format!("{narration} {visual_cue}").to_lowercase();
    let has_digit = combined.chars().any(|c| c.is_ascii_digit());
    if [
        "map", "route", "border", "cross-border", "city", "country", "corridor",
        "bản đồ", "tuyến đường", "biên giới", "cửa khẩu", "tỉnh", "địa điểm", "地图", "路線",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        return "map_route";
    }
    if [
        "report", "news", "headline", "court", "study", "document", "police", "investigation",
        "báo cáo", "tin tức", "tòa án", "điều tra", "cáo buộc", "tờ báo", "tài liệu", "报道",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        return "headline_card";
    }
    if has_digit
        && [
            "%", "percent", "million", "billion", "thousand", "triệu", "tỷ", "ngàn", "phần trăm",
            "tăng", "giảm", "usd", "đô la",
        ]
        .iter()
        .any(|kw| combined.contains(kw))
    {
        return "stat_bar";
    }
    "kinetic_metaphor"
}

fn collect_refill_beats(
    solved: &SolvedTimeline,
    bp: &DirectorBlueprint,
    siglip_threshold: f64,
) -> (DirectorBlueprint, Vec<RefillBeatItem>) {
    let mut focused_bp = bp.clone();
    focused_bp.nodes.clear();
    let mut items = Vec::new();

    for sn in &solved.nodes {
        if sn.node.channel.eq_ignore_ascii_case("gfx") {
            continue;
        }
        let siglip_opt = parse_siglip_value(&sn.refill_reason).or_else(|| {
            sn.top_candidates
                .first()
                .and_then(|c| parse_siglip_value(&c.reason))
        });
        let siglip = siglip_opt.unwrap_or(0.0);
        let below_floor = sn.chosen_atom_id.is_none()
            || siglip_opt.map(|s| s < siglip_threshold).unwrap_or(false);
        if !(sn.needs_refill || below_floor) {
            continue;
        }

        let reason = if !sn.refill_reason.trim().is_empty() {
            sn.refill_reason.clone()
        } else if sn.chosen_atom_id.is_none() {
            "no_clean_candidate".to_string()
        } else {
            format!("below_match_floor (SigLIP={siglip:.3} < {siglip_threshold:.3})")
        };

        focused_bp.nodes.push(sn.node.clone());
        items.push(RefillBeatItem {
            beat_id: sn.node.id,
            start_ms: sn.node.start_ms,
            end_ms: sn.node.end_ms,
            siglip,
            reason,
            narration: sn.node.narration.clone(),
            suggested_gfx: suggest_fallback_gfx_template(&sn.node.narration, &sn.node.visual_cue),
        });
    }

    (focused_bp, items)
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct TriedQueriesLog {
    #[serde(default)]
    pass_count: usize,
    #[serde(default)]
    tried_queries: Vec<String>,
    #[serde(default)]
    history: Vec<TriedQueryRecord>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TriedQueryRecord {
    pub pass: usize,
    pub angle: String,
    pub query: String,
    #[serde(default)]
    pub entity_query: String,
    #[serde(default)]
    pub visual_query: String,
    #[serde(default)]
    pub native_query: String,
    #[serde(default)]
    pub beat_ids: Vec<usize>,
}

impl TriedQueriesLog {
    fn load_or_default(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(raw.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    fn tried_set(&self) -> std::collections::HashSet<String> {
        self.tried_queries
            .iter()
            .map(|q| norm_query_key(q))
            .filter(|q| !q.is_empty())
            .collect()
    }
}

fn render_refill_report_md(
    total_beats: usize,
    items: &[RefillBeatItem],
    queries_run: &[String],
    added_clean_atoms: usize,
    promoted_sources: usize,
) -> String {
    let mut md = String::from("# CineCore 5.5 Closed-Loop Auto-Refill Report\n\n");
    md.push_str(&format!("- Total timeline beats: **{total_beats}**\n"));
    md.push_str(&format!("- Weak / missing non-GFX beats targeted: **{}**\n", items.len()));
    md.push_str(&format!("- Hunt queries executed: **{}**\n", queries_run.len()));
    md.push_str(&format!("- Newly ingested clean atoms: **{added_clean_atoms}**\n"));
    md.push_str(&format!("- Filter-1 Internet sources promoted (`scdet`): **{promoted_sources}**\n\n"));

    if !queries_run.is_empty() {
        md.push_str("## Executed Targeted Queries\n");
        for q in queries_run {
            md.push_str(&format!("- `{q}`\n"));
        }
        md.push('\n');
    } else if !items.is_empty() {
        md.push_str("> All automated search angles were exhausted on prior refill passes (`tried_queries.json`). Convert the remaining beats below to the recommended `GFX` template or supply 1 direct URL via `ingest-urls`.\n\n");
    }

    if items.is_empty() {
        md.push_str("All non-GFX beats meet quality thresholds. No refill required.\n");
        return md;
    }

    md.push_str("## Refill Beats & Fallback Guidance\n");
    md.push_str("If a beat remains weak after re-solving with `cut`, switch `channel` to `gfx` using the suggested HTML5/SVG template or drop 1 custom link via `ingest-urls`:\n\n");
    for it in items {
        let short_narr: String = it.narration.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect();
        md.push_str(&format!(
            "- **Beat #{}** ({:.1}s–{:.1}s | SigLIP `{:.3}` | `{}`): \"{}\" → Fallback GFX: `{}`\n",
            it.beat_id,
            it.start_ms as f64 / 1000.0,
            it.end_ms as f64 / 1000.0,
            it.siglip,
            it.reason,
            short_narr,
            it.suggested_gfx
        ));
    }
    md
}

fn apply_cookie_env(cookies: Option<PathBuf>, cookies_browser: Option<String>) {
    if let Some(c) = cookies {
        std::env::set_var("CINECORE_YTDLP_COOKIES", c);
    }
    if let Some(b) = cookies_browser {
        if !b.trim().is_empty() {
            std::env::set_var("CINECORE_YTDLP_COOKIES_BROWSER", b);
        }
    }
}

fn resolve_srt_or_transcribe(srt: Option<&Path>, voice: &str, out_dir: &Path) -> Result<PathBuf> {
    if let Some(s) = srt {
        if s.is_file() {
            return Ok(s.to_path_buf());
        }
    }
    if !voice.is_empty() && Path::new(voice).is_file() {
        let auto_srt = out_dir.join("auto_aligned.srt");
        transcribe_voice_to_srt(Path::new(voice), &auto_srt)?;
        return Ok(auto_srt);
    }
    anyhow::bail!("Provide --srt or a valid --voice audio file so Whisper can align timestamps.");
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Commands::PlanBlueprint { project_name, video_title, srt, voice, bgm, cartridge, out } => {
            let spec = CartridgeSpec::load(&cartridge)?;
            let out_dir = out.parent().unwrap_or(Path::new("."));
            let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, out_dir)?;
            let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
            bp.save(&out)?;
            println!("Compiled DirectorBlueprint ({} nodes) -> {}", bp.nodes.len(), out.display());
        }
        Commands::HuntSources { topic, manifest, media_dir, local_dir, photos, videos, cookies, cookies_browser, no_video } => {
            let mut args = vec![
                "--mode".into(), "hunt-topic".into(),
                "--topic".into(), topic,
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--photos".into(), photos.to_string(),
                "--videos".into(), videos.to_string(),
            ];
            if let Some(ld) = local_dir {
                args.push("--local-dir".into());
                args.push(ld.to_string_lossy().to_string());
            }
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            if no_video {
                args.push("--no-video".into());
            }
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
        }
        Commands::HuntGaps { solved, manifest, vault_dir, blueprint, cartridge, media_dir, siglip_threshold, max_beats, cookies, cookies_browser, no_video } => {
            let mut args = vec![
                "--mode".into(), "hunt-gaps".into(),
                "--solved".into(), solved.to_string_lossy().to_string(),
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--siglip-threshold".into(), format!("{siglip_threshold:.3}"),
                "--max-beats".into(), max_beats.to_string(),
            ];
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            if no_video {
                args.push("--no-video".into());
            }
            let hunt_out = run_source_hunter(&args)?;
            println!("HuntGaps -> {}", hunt_out.trim());

            let mf = SourceManifest::load(&manifest)?;
            let old_vs = VaultStore::load(&vault_dir.join("vault.json"))?;
            let vs = build_deep_vault(&mf, &vault_dir, &old_vs.model_id, 0, false, false)?;
            let bp = DirectorBlueprint::load(&blueprint)?;
            let spec = CartridgeSpec::load(&cartridge)?;
            let work = solved.parent().unwrap_or(Path::new(".")).join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let new_solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
            new_solved.save(&solved)?;
            println!("Re-solved after gap refill [{}]: {} vault atoms -> {}", spec.name, vs.atoms.len(), solved.display());
        }
        Commands::IngestUrls { urls, cue, scope, phase, manifest, vault_dir, media_dir, slice_sec, cookies, cookies_browser } => {
            let mut args = vec![
                "--mode".into(), "ingest-urls".into(),
                "--urls".into(), urls,
                "--cue".into(), cue,
                "--scope".into(), scope,
                "--phase".into(), phase,
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--slice-sec".into(), slice_sec.to_string(),
            ];
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
            if let Some(vd) = vault_dir {
                let mf = SourceManifest::load(&manifest)?;
                let model = if vd.join("vault.json").is_file() {
                    VaultStore::load(&vd.join("vault.json"))?.model_id
                } else {
                    "google/siglip2-so400m-patch14-384".to_string()
                };
                let vs = build_deep_vault(&mf, &vd, &model, 0, false, false)?;
                println!("Incremental Vault updated: {} total atoms -> {}", vs.atoms.len(), vd.join("vault.json").display());
            }
        }
        Commands::HuntBgm { mood, out_dir } => {
            let args = vec![
                "--mode".into(), "hunt-bgm".into(),
                "--mood".into(), mood,
                "--out-dir".into(), out_dir.to_string_lossy().to_string(),
            ];
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
        }
        Commands::VaultIngest { manifest, vault_dir, model, max_shots, no_whisper, force_rebuild } => {
            let mf = SourceManifest::load(&manifest)?;
            let store = build_deep_vault(&mf, &vault_dir, &model, max_shots, no_whisper, force_rebuild)?;
            let clean_cnt = store.atoms.iter().filter(|a| a.clean).count();
            let emb_cnt = store.atoms.iter().filter(|a| !a.embedding.is_empty()).count();
            let speech_cnt = store.atoms.iter().filter(|a| a.has_lip_flap).count();
            let cropped_cnt = store.atoms.iter().filter(|a| a.crop_zoom > 1.01).count();
            println!(
                "Vault Ingest Complete: {} atoms ({} clean, {} SigLIP2-indexed, {} speech, {} auto-crop) -> {}",
                store.atoms.len(), clean_cnt, emb_cnt, speech_cnt, cropped_cnt, vault_dir.join("vault.json").display()
            );
        }
        Commands::Solve { blueprint, vault, cartridge, plugin, plugins_dir, out, beam_width } => {
            let bp = DirectorBlueprint::load(&blueprint)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let work = out.parent().unwrap_or(Path::new(".")).join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let solved = solve_sequence(&bp, &vs, &spec, Some(&embs), beam_width)?;
            solved.save(&out)?;
            let chosen = solved.nodes.iter().filter(|n| n.chosen_atom_id.is_some()).count();
            println!("Solved [{}]: {}/{} nodes matched -> {}", spec.name, chosen, solved.nodes.len(), out.display());
        }
        Commands::Validate { solved, vault, strict } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let rep = validate_solved_timeline(&tl, &vs, strict)?;
            println!(
                "AUDIT PASS: nodes={} | duration={:.2}s | gaps={}ms | dup_atoms={} | hero_mismatches={} | missing={}",
                rep.total_nodes, rep.total_duration_ms as f64 / 1000.0,
                rep.timeline_gaps_ms, rep.repeated_atoms, rep.hero_mismatches, rep.missing_assets
            );
        }
        Commands::ExportCapcut { solved, vault, cartridge, plugin, plugins_dir, draft_name, register_in_capcut, strict, sound_plan, gfx_plan, separate_quote_stems, master_audio, studio_visuals, aspect, theme, pro_overlays, kinetic_captions } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let sp = match sound_plan {
                Some(p) => Some(SoundDesignPlan::load(&p)?),
                None => None,
            };
            let gp = match gfx_plan {
                Some(p) => Some(MotionGfxPlan::load(&p)?),
                None => None,
            };
            let ov_dir = solved.parent().unwrap_or(Path::new(".")).join("overlays");
            let opts = CapCutExportOptions {
                separate_quote_stems,
                master_audio,
                studio_visuals,
                max_studio_renders: 12,
                aspect_ratio: aspect,
                theme,
                pro_overlays,
                kinetic_captions,
            };
            let res = export_capcut_v9_studio(
                &tl,
                &vs,
                &spec,
                &ov_dir,
                None,
                draft_name.as_deref(),
                register_in_capcut,
                strict,
                sp.as_ref(),
                gp.as_ref(),
                &opts,
            )?;
            println!(
                "Exported CapCut [{}]: {}\nTimeline ID: {} | Duration: {:.2}s | V1 segments: {} | Transitions: {} | SfxCues: {} | MusicDrops: {} | GfxOverlays: {} | KineticCallouts: {} | PunchIns: {}",
                spec.name, res.draft_dir.display(), res.timeline_id,
                res.total_duration_ms as f64 / 1000.0, res.v1_segments, res.transitions,
                res.sfx_cues, res.music_drops, res.gfx_overlays, res.kinetic_callouts, res.punch_ins
            );
        }
        Commands::RenderProof { solved, vault, out_jpg } => {
            run_proof_renderer(&solved, &vault, &out_jpg)?;
        }
        Commands::RenderVlmSheets { solved, vault, out_dir, rows_per_sheet, only_priority } => {
            run_vlm_sheet_renderer(&solved, &vault, &out_dir, rows_per_sheet, only_priority)?;
        }
        Commands::ApplyDirectorLock { solved, vault, lock_json, out_checklist } => {
            let mut tl = SolvedTimeline::load(&solved)?;
            let mut vs = VaultStore::load(&vault)?;
            let raw = std::fs::read_to_string(&lock_json)?;
            let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
            let (picked, rejected, notes) = apply_director_lock_impl(&mut tl, &mut vs, &lock_val)?;
            tl.save(&solved)?;
            vs.save(&vault)?;
            let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
            if let Some(p) = out_checklist.parent() {
                if !p.as_os_str().is_empty() {
                    std::fs::create_dir_all(p)?;
                }
            }
            std::fs::write(&out_checklist, &md)?;
            println!(
                "Applied Director Lock: picks={}, rejected_atoms={}, missing_checklist_items={} -> {}",
                picked, rejected, weak_cnt, out_checklist.display()
            );
        }
        Commands::MissingReport { solved, vault: _, siglip_threshold, out_md } => {
            let tl = SolvedTimeline::load(&solved)?;
            let (weak_cnt, md) = build_missing_checklist_md(&tl, siglip_threshold, &HashMap::new());
            if let Some(p) = out_md {
                if let Some(par) = p.parent() {
                    if !par.as_os_str().is_empty() {
                        std::fs::create_dir_all(par)?;
                    }
                }
                std::fs::write(&p, &md)?;
                println!("Missing-Source Report ({} beat(s) < {:.3}) -> {}", weak_cnt, siglip_threshold, p.display());
            } else {
                println!("{md}");
            }
        }
        Commands::ServeUi { solved, vault, blueprint, manifest, cartridge, cartridges_dir, media_dir, addr } => {
            let tl = SolvedTimeline::load(&solved)?;
            let default_cart = cartridge.unwrap_or_else(|| cartridges_dir.join(format!("{}.toml", tl.cartridge_name)));
            serve_director_ui(&StudioConfig {
                solved_path: solved,
                vault_path: vault,
                blueprint_path: blueprint,
                manifest_path: manifest,
                cartridge_path: default_cart,
                cartridges_dir,
                media_dir,
                addr,
            })?;
        }
        Commands::RunProject { project_dir, topic, video_title, srt, voice, bgm, local_dir, cartridge, draft_name, no_video_hunt } => {
            std::fs::create_dir_all(&project_dir)?;
            let spec = CartridgeSpec::load(&cartridge)?;
            let project_name = project_dir.file_name().and_then(|s| s.to_str()).unwrap_or("CineCore_Project").to_string();
            let bp_path = project_dir.join("blueprint.json");
            let mf_path = project_dir.join("sources.json");
            let vault_dir = project_dir.join("vault");
            let media_dir = project_dir.join("hunted_media");
            let solved_path = project_dir.join("solved.json");

            let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, &project_dir)?;
            let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
            bp.save(&bp_path)?;

            if !mf_path.is_file() {
                let mut args = vec![
                    "--mode".into(), "hunt-topic".into(),
                    "--topic".into(), topic,
                    "--manifest".into(), mf_path.to_string_lossy().to_string(),
                    "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                    "--photos".into(), "6".into(),
                    "--videos".into(), "3".into(),
                ];
                if let Some(ld) = local_dir {
                    args.push("--local-dir".into());
                    args.push(ld.to_string_lossy().to_string());
                }
                if no_video_hunt {
                    args.push("--no-video".into());
                }
                let _ = run_source_hunter(&args)?;
            }

            let mf = SourceManifest::load(&mf_path)?;
            let vs = build_deep_vault(&mf, &vault_dir, "google/siglip2-so400m-patch14-384", 0, false, false)?;
            let work = project_dir.join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let mut solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
            solved.save(&solved_path)?;

            // Closed-loop 1-pass gap refill for weak beats
            let mut gap_args = vec![
                "--mode".into(), "hunt-gaps".into(),
                "--solved".into(), solved_path.to_string_lossy().to_string(),
                "--manifest".into(), mf_path.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--siglip-threshold".into(), "0.085".into(),
                "--max-beats".into(), "5".into(),
            ];
            if no_video_hunt {
                gap_args.push("--no-video".into());
            }
            let _ = run_source_hunter(&gap_args);
            let mf2 = SourceManifest::load(&mf_path)?;
            let vs2 = build_deep_vault(&mf2, &vault_dir, &vs.model_id, 0, false, false)?;
            solved = solve_sequence(&bp, &vs2, &spec, Some(&embs), 8)?;
            solved.save(&solved_path)?;

            let exp = export_capcut_v9(&solved, &vs2, &spec, &project_dir.join("overlays"), None, draft_name.as_deref(), true, true)?;
            run_proof_renderer(&solved_path, &vault_dir.join("vault.json"), &project_dir.join("proof.jpg"))?;
            println!("RunProject Complete -> {} (ID: {})", exp.draft_dir.display(), exp.timeline_id);
        }
        Commands::IndexFilm { vault, out_bible, sheets_dir, srt, film_title, whisper_cache_dir, max_scenes } => {
            let bible = index_film_to_story_bible(
                &vault,
                &out_bible,
                &sheets_dir,
                srt.as_deref(),
                &film_title,
                &whisper_cache_dir,
                max_scenes,
            )?;
            println!(
                "Story Bible Indexed [{}]: {} scenes | {} character clusters -> {} (sheets: {})",
                bible.film_title,
                bible.scenes.len(),
                bible.character_map.len(),
                out_bible.display(),
                sheets_dir.display()
            );
        }
        Commands::EnrichBible { bible, vault, enrichment } => {
            let (cu, su) = enrich_story_bible(&bible, &vault, &enrichment)?;
            println!(
                "Enriched Story Bible: {} character name(s), {} scene summary(ies) updated.",
                cu, su
            );
        }
        Commands::DenseSlice { bible, vault, scene_id, cue, max_clips } => {
            let created = dense_slice_scene_2fps(&bible, &vault, &scene_id, &cue, max_clips)?;
            println!(
                "Dense 2fps Action Slice [{}]: created {} peak-action atom(s) -> {}",
                scene_id,
                created.len(),
                vault.display()
            );
        }
        Commands::ListPlugins { plugins_dir } => {
            let plugins = list_style_plugins(&plugins_dir)?;
            println!("Style Plugins ({}):", plugins.len());
            for p in plugins {
                println!(
                    "  - {} ({}) [quote_break={}, story_lock={}] — {}",
                    p.name, p.display_name, p.quote_break_enabled, p.default_story_lock, p.description
                );
            }
        }
        Commands::VirtualSearch { query, out, limit } => {
            let idx = virtual_search(&query, &out, limit)?;
            println!(
                "Virtual Web Index [0 MB media downloaded]: {} item(s) -> {}",
                idx.items.len(),
                out.display()
            );
        }
        Commands::VirtualMaterialize { index, picks, manifest, media_dir } => {
            let added = virtual_materialize(&index, &picks, &manifest, &media_dir)?;
            println!("Virtual Materialize: downloaded/cached {} new slice(s) -> {}", added, manifest.display());
        }
        Commands::HuntV3 {
            query,
            blueprint,
            solved,
            siglip_threshold,
            scope,
            phase,
            max_queries,
            limit,
            out_index,
            materialize,
            manifest,
            media_dir,
            max_photos,
            max_videos,
            min_short_side,
            no_youtube,
            no_sniff,
            no_cluster_beats,
            gap_fill,
            no_cache,
        } => {
            let cfg = HunterConfig {
                limit_per_provider: limit,
                enable_sniff: !no_sniff,
                enable_youtube_meta: !no_youtube,
                cluster_beats: !no_cluster_beats,
                gap_fill_mode: gap_fill,
                use_cache: !no_cache,
            };
            let idx = if let Some(q) = query {
                hunt_universal(&q, &scope, &phase, &cfg)?
            } else if let Some(bp_path) = blueprint {
                let bp = DirectorBlueprint::load(&bp_path)?;
                let st = if let Some(sp) = solved {
                    Some(SolvedTimeline::load(&sp)?)
                } else {
                    None
                };
                hunt_blueprint(&bp, st.as_ref(), siglip_threshold, max_queries, &cfg)?
            } else {
                bail!("Specify either --query <text> or --blueprint <path> for hunt-v3");
            };
            idx.save(&out_index)?;
            println!(
                "Mắt Thần v3 [{}]: {} provider(s), {} query(ies), {} article evidence(s), {} clean candidate(s) -> {}",
                idx.mode,
                idx.active_providers.len(),
                idx.queries.len(),
                idx.evidences.len(),
                idx.candidates.len(),
                out_index.display()
            );
            if materialize {
                let mf_path = manifest.unwrap_or_else(|| media_dir.join("manifest.json"));
                let rep = materialize_index(&idx, &mf_path, &media_dir, max_photos, max_videos, min_short_side)?;
                println!(
                    "Materialize v3: +{} photo(s), +{} video(s) (rejected={}, dups={}) -> {}",
                    rep.added_photos,
                    rep.added_videos,
                    rep.rejected_quality,
                    rep.skipped_duplicates,
                    mf_path.display()
                );
            }
        }
        Commands::SniffUrl {
            url,
            query,
            scope,
            phase,
            out,
            manifest,
            media_dir,
            max_photos,
        } => {
            let (ev, cands) = sniff_webpage(&url, &query, &scope, &phase, 12, max_photos.max(4))?;
            let idx = UniversalHuntIndex {
                mode: "zero_key_sniffer".into(),
                active_providers: vec!["web_sniffer".into()],
                queries: vec![cinecore_hunter::EntityQuery {
                    query: if query.is_empty() { ev.headline.clone() } else { query },
                    scope,
                    phase,
                    desired_kind: "photo".into(),
                    beat_ids: vec![],
                    ..Default::default()
                }],
                evidences: vec![ev.clone()],
                candidates: cands,
            };
            idx.save(&out)?;
            println!(
                "Web Sniffer [{}]: headline=\"{}\" | {} clean image(s), {} video(s) -> {}",
                ev.domain,
                ev.headline,
                idx.candidates.len(),
                ev.video_urls.len(),
                out.display()
            );
            if let Some(mf_path) = manifest {
                let rep = materialize_index(&idx, &mf_path, &media_dir, max_photos, 0, 400)?;
                println!(
                    "Materialize Sniff: +{} photo(s) (rejected={}, dups={}) -> {}",
                    rep.added_photos,
                    rep.rejected_quality,
                    rep.skipped_duplicates,
                    mf_path.display()
                );
            }
        }
        Commands::MaterializeV3 {
            index,
            manifest,
            media_dir,
            max_photos_per_query,
            max_videos_per_query,
            min_short_side,
        } => {
            let idx = UniversalHuntIndex::load(&index)?;
            let rep = materialize_index(
                &idx,
                &manifest,
                &media_dir,
                max_photos_per_query,
                max_videos_per_query,
                min_short_side,
            )?;
            println!(
                "Materialize v3: +{} photo(s), +{} video(s) (rejected={}, dups={}) -> {}",
                rep.added_photos,
                rep.added_videos,
                rep.rejected_quality,
                rep.skipped_duplicates,
                manifest.display()
            );
        }
        Commands::AnalyzeProsody { voice, out, blueprint, out_blueprint, max_snap_ms, min_clip_ms } => {
            let prof = analyze_voice_prosody(&voice)?;
            prof.save(&out)?;
            println!(
                "Voice Prosody [{}]: duration={:.2}s | median_db={:.1}dB | pauses={} | emphasis_peaks={} -> {}",
                voice.display(),
                prof.duration_ms as f64 / 1000.0,
                prof.median_speech_db,
                prof.pauses.len(),
                prof.emphasis_peaks.len(),
                out.display()
            );
            if let Some(bp_path) = blueprint {
                let mut bp = DirectorBlueprint::load(&bp_path)?;
                let snapped = snap_blueprint_to_prosody(&mut bp, &prof, max_snap_ms, min_clip_ms);
                let save_p = out_blueprint.unwrap_or(bp_path);
                bp.save(&save_p)?;
                println!("Prosody Cut Snap: {} cut boundary(ies) snapped -> {}", snapped, save_p.display());
            }
        }
        Commands::BuildSfxPack { out_dir } => {
            let pack = ensure_sfx_pack(&out_dir)?;
            println!("Studio Micro-SFX Pack ({} assets) -> {}", pack.files.len(), out_dir.display());
            for (k, p) in &pack.files {
                let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                println!("  - {:?}: {} ({:.1} KB)", k, p.display(), sz as f64 / 1024.0);
            }
        }
        Commands::DesignAudio { solved, vault, cartridge, plugin, plugins_dir, prosody, sfx_dir, out } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let prof = match prosody {
                Some(p) => Some(VoiceProsodyProfile::load(&p)?),
                None => None,
            };
            if let Some(sd) = sfx_dir {
                let _ = ensure_sfx_pack(&sd)?;
            }
            let plan = build_sound_design_plan(&tl, &vs, &spec, prof.as_ref());
            plan.save(&out)?;
            println!(
                "Sound Design Plan [{}]: duration={:.2}s | bgm_segs={} | music_drops={} | A3_micro_sfx={} | A4_impact_risers={} | sfx_per_min={:.2} | ambience_vol={:.2} -> {}",
                plan.project_name,
                plan.stats.total_duration_ms as f64 / 1000.0,
                plan.stats.bgm_segments,
                plan.stats.music_drops,
                plan.stats.a3_micro_sfx,
                plan.stats.a4_impact_risers,
                plan.stats.sfx_per_minute,
                plan.ambience_volume,
                out.display()
            );
        }
        Commands::DesignGfx {
            solved,
            vault,
            cartridge,
            plugin,
            plugins_dir,
            prosody,
            hunt_index,
            render,
            render_dir,
            max_render,
            out,
        } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let prof = match prosody {
                Some(p) => Some(VoiceProsodyProfile::load(&p)?),
                None => None,
            };
            let hunt = match hunt_index {
                Some(p) => Some(UniversalHuntIndex::load(&p)?),
                None => None,
            };
            let mut plan = build_motion_gfx_plan(&tl, &vs, &spec, prof.as_ref(), hunt.as_ref());
            if render {
                let (rs, rc) = render_gfx_plan_assets(&mut plan, &render_dir, max_render)?;
                println!("Rendered Motion GFX MP4s: {} split-screen(s), {} newspaper card(s) -> {}", rs, rc, render_dir.display());
            }
            plan.save(&out)?;
            println!(
                "Motion GFX Plan [{}]: punch_ins={} | callouts={} | split_screens={} | newspaper_cards={} | interrupts/min={:.2} -> {}",
                plan.project_name,
                plan.stats.total_punch_ins,
                plan.stats.total_kinetic_callouts,
                plan.stats.total_split_screens,
                plan.stats.total_newspaper_cards,
                plan.stats.visual_interrupts_per_min,
                out.display()
            );
        }
        Commands::Critique {
            solved,
            vault,
            cartridge,
            plugin,
            plugins_dir,
            sound_plan,
            gfx_plan,
            threshold,
            auto_refine,
            out_json,
            out_md,
        } => {
            let mut tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let sp = match sound_plan {
                Some(p) => Some(SoundDesignPlan::load(&p)?),
                None => None,
            };
            let mut gp = match gfx_plan.as_ref() {
                Some(p) => Some(MotionGfxPlan::load(p)?),
                None => None,
            };
            let rep: TimelineCritiqueReport = critique_and_refine(
                &mut tl,
                &vs,
                &spec,
                sp.as_ref(),
                gp.as_mut(),
                threshold,
                auto_refine,
            );
            if auto_refine {
                tl.save(&solved)?;
                if let (Some(p), Some(g)) = (gfx_plan.as_ref(), gp.as_ref()) {
                    g.save(p)?;
                }
            }
            rep.save(&out_json)?;
            if let Some(mdp) = out_md {
                if let Some(par) = mdp.parent() {
                    if !par.as_os_str().is_empty() {
                        std::fs::create_dir_all(par)?;
                    }
                }
                std::fs::write(&mdp, rep.to_markdown())?;
            }
            println!(
                "Critique [{}]: Score={:.2}/10 (Grade {}, before={:.2}) | E={:.2} C={:.2} P={:.2} Pol={:.2} | WeakBeats={}/{} | AutoRefined={} -> {}",
                rep.project_name,
                rep.overall_score,
                rep.grade,
                rep.score_before_refine,
                rep.avg_entity_score,
                rep.avg_cleanliness_score,
                rep.avg_pacing_score,
                rep.avg_polish_score,
                rep.beats_below_threshold,
                rep.total_beats,
                rep.auto_refinements_applied,
                out_json.display()
            );
        }
        Commands::PolishV3 {
            solved,
            vault,
            cartridge,
            plugin,
            plugins_dir,
            voice,
            hunt_index,
            out_dir,
            draft_name,
            drafts_root,
            register_in_capcut,
            max_render,
            threshold,
            no_refine,
        } => {
            std::fs::create_dir_all(&out_dir)?;
            let mut tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;

            // 1. Optional Voice Prosody Analysis
            let voice_path = voice
                .filter(|p| p.is_file())
                .or_else(|| {
                    if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
                        Some(PathBuf::from(&tl.voice_path))
                    } else {
                        None
                    }
                });
            let prosody_prof = if let Some(vp) = voice_path.as_ref() {
                let pr = analyze_voice_prosody(vp)?;
                pr.save(&out_dir.join("prosody_profile.json"))?;
                println!(
                    "[1/5 Prosody] pauses={} | emphasis_peaks={} -> {}",
                    pr.pauses.len(),
                    pr.emphasis_peaks.len(),
                    out_dir.join("prosody_profile.json").display()
                );
                Some(pr)
            } else {
                println!("[1/5 Prosody] skipped (no local voice WAV found)");
                None
            };

            // 2. SFX Pack + Sound Design Plan
            let overlays_dir = out_dir.join("overlays");
            let _ = ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;
            let sound_plan = build_sound_design_plan(&tl, &vs, &spec, prosody_prof.as_ref());
            sound_plan.save(&out_dir.join("sound_design_plan.json"))?;
            println!(
                "[2/5 SoundDesign] music_drops={} | A3_sfx={} | A4_impacts={} | sfx/min={:.2}",
                sound_plan.stats.music_drops,
                sound_plan.stats.a3_micro_sfx,
                sound_plan.stats.a4_impact_risers,
                sound_plan.stats.sfx_per_minute
            );

            // 3. Motion Graphics Plan + Render MP4 Assets
            let hunt = match hunt_index {
                Some(p) if p.is_file() => Some(UniversalHuntIndex::load(&p)?),
                _ => None,
            };
            let mut gfx_plan = build_motion_gfx_plan(&tl, &vs, &spec, prosody_prof.as_ref(), hunt.as_ref());
            let (rs, rc) = render_gfx_plan_assets(&mut gfx_plan, &out_dir.join("gfx_assets"), max_render)?;
            gfx_plan.save(&out_dir.join("motion_gfx_plan.json"))?;
            println!(
                "[3/5 MotionGFX] rendered splits={}/{} | rendered news_cards={}/{} | callouts={} | punch_ins={}",
                rs,
                gfx_plan.split_screens.len(),
                rc,
                gfx_plan.newspaper_cards.len(),
                gfx_plan.kinetic_callouts.len(),
                gfx_plan.punch_ins.len()
            );

            // 4. Critic-Refiner Self-Audit Loop
            let auto_refine = !no_refine;
            let rep = critique_and_refine(
                &mut tl,
                &vs,
                &spec,
                Some(&sound_plan),
                Some(&mut gfx_plan),
                threshold,
                auto_refine,
            );
            let refined_solved_path = out_dir.join("solved_polished_v3.json");
            tl.save(&refined_solved_path)?;
            gfx_plan.save(&out_dir.join("motion_gfx_plan.json"))?;
            rep.save(&out_dir.join("critique_report.json"))?;
            std::fs::write(out_dir.join("critique_report.md"), rep.to_markdown())?;
            println!(
                "[4/5 Critic-Refiner] Score={:.2}/10 (Grade {}, before={:.2}) | refined={} | weak_beats={}/{}",
                rep.overall_score,
                rep.grade,
                rep.score_before_refine,
                rep.auto_refinements_applied,
                rep.beats_below_threshold,
                rep.total_beats
            );

            // 5. Full 13-Track CapCut Desktop Export
            let dname = draft_name.or_else(|| Some(format!("{}_v3", tl.project_name)));
            let exp = export_capcut_v9_full(
                &tl,
                &vs,
                &spec,
                &overlays_dir,
                drafts_root.as_deref(),
                dname.as_deref(),
                register_in_capcut,
                true,
                Some(&sound_plan),
                Some(&gfx_plan),
            )?;
            println!(
                "[5/5 CapCut v3 Export] {} | TimelineID={} | Duration={:.2}s | V1={} | SfxCues={} | MusicDrops={} | GfxOverlays={} | KineticCallouts={} | PunchIns={}",
                exp.draft_dir.display(),
                exp.timeline_id,
                exp.total_duration_ms as f64 / 1000.0,
                exp.v1_segments,
                exp.sfx_cues,
                exp.music_drops,
                exp.gfx_overlays,
                exp.kinetic_callouts,
                exp.punch_ins
            );
        }
        Commands::ScoutVideo {
            query,
            top,
            max_sheets,
            out_dir,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let results = scout_youtube_storyboard(&query, top, &out_dir, max_sheets)?;
            println!("CineCore 4.0 Storyboard Scout ({} video(s)):", results.len());
            for (i, r) in results.iter().enumerate() {
                println!(
                    "[{}] {} | {} ({:.0}s) | grid={} ({} frames, ~{:.1}s/cell) | url={}",
                    i + 1,
                    r.video_id,
                    r.title,
                    r.duration_s,
                    r.grid_image_path,
                    r.frame_count,
                    r.frame_interval_s,
                    r.webpage_url
                );
                for tl in r.transcript.iter().take(6) {
                    println!("    [{:.1}s] {}", tl.start_s, tl.text);
                }
            }
        }
        Commands::SniperClip {
            url,
            start,
            end,
            out,
            manifest,
            scope,
            phase,
            title,
            vault,
            literal,
            vibes,
            camera,
            color_mood,
            aesthetic,
            intents,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let mp4 = sniper_download_clip(&url, start, end, &out)?;
            let clip_title = title.unwrap_or_else(|| format!("Sniper clip ({start:.1}s..{end:.1}s)"));
            let sid = stable_id("snp", &format!("{url}#{start:.2}-{end:.2}"));
            let abs_uri = std::fs::canonicalize(&mp4)
                .unwrap_or_else(|_| mp4.clone())
                .to_string_lossy()
                .to_string();

            if let Some(m_path) = manifest {
                let mut mf = if m_path.is_file() {
                    SourceManifest::load(&m_path)?
                } else {
                    SourceManifest {
                        topic: scope.clone(),
                        sources: Vec::new(),
                    }
                };
                if !mf.sources.iter().any(|s| s.id == sid || s.path == abs_uri) {
                    let mut tags = vec!["sniper_clip".to_string()];
                    if !scope.is_empty() {
                        tags.push(scope.clone());
                    }
                    mf.sources.push(SourceEntry {
                        id: sid.clone(),
                        title: clip_title.clone(),
                        path: abs_uri.clone(),
                        phase: phase.clone(),
                        tags,
                        ..Default::default()
                    });
                    mf.save(&m_path)?;
                }
                println!("Registered SourceEntry [{}] -> {}", sid, m_path.display());
            }

            if let Some(v_path) = vault {
                if literal.is_some()
                    || vibes.is_some()
                    || camera.is_some()
                    || color_mood.is_some()
                    || intents.is_some()
                    || aesthetic.is_some()
                {
                    let mut vs = VaultStore::load(&v_path)?;
                    let parsed_intents: Vec<DirectorIntent> = intents
                        .as_deref()
                        .unwrap_or("")
                        .split(',')
                        .filter_map(|s| {
                            let tr = s.trim();
                            if tr.is_empty() {
                                None
                            } else {
                                serde_json::from_str::<DirectorIntent>(&format!("\"{tr}\"")).ok()
                            }
                        })
                        .collect();
                    let card = SceneCard {
                        literal_action: literal.unwrap_or_default(),
                        vibes: vibes
                            .unwrap_or_default()
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect(),
                        camera_movement: camera.unwrap_or_default(),
                        color_mood: color_mood.unwrap_or_default(),
                        aesthetic_score: aesthetic.unwrap_or(8.5),
                        vlm_verified_clean: true,
                        best_for_intents: parsed_intents,
                        ..Default::default()
                    };
                    let mut tagged = 0usize;
                    for a in &mut vs.atoms {
                        if a.source_id == sid || a.uri == abs_uri {
                            a.scene_card = Some(card.clone());
                            a.clean = true;
                            tagged += 1;
                        }
                    }
                    vs.save(&v_path)?;
                    println!("Attached SceneCard to {tagged} atom(s) in {}", v_path.display());
                }
            }
            println!(
                "Sniper Clip Saved -> {} ({:.1}s..{:.1}s, id={})",
                mp4.display(),
                start,
                end,
                sid
            );
        }
        Commands::TagSceneCard { vault, cards_json } => {
            let mut vs = VaultStore::load(&vault)?;
            let raw = std::fs::read_to_string(&cards_json)?;
            let map: HashMap<String, SceneCard> = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
            let mut updated = 0usize;
            for atom in &mut vs.atoms {
                if let Some(card) = map.get(&atom.atom_id).or_else(|| map.get(&atom.source_id)) {
                    atom.clean = card.vlm_verified_clean;
                    atom.scene_card = Some(card.clone());
                    updated += 1;
                }
            }
            vs.save(&vault)?;
            println!(
                "Tagged SceneCard on {updated}/{} atom(s) -> {}",
                vs.atoms.len(),
                vault.display()
            );
        }
        Commands::VirtualIngest {
            query,
            top,
            scope,
            phase,
            vault_dir,
            max_sheets,
            frames_per_atom,
            model,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            std::fs::create_dir_all(&vault_dir)?;
            let sprite_dir = vault_dir.join("virtual_sprites");
            let virtual_atoms = build_virtual_internet_atoms(
                &query,
                top,
                &scope,
                &phase,
                &sprite_dir,
                max_sheets,
                frames_per_atom,
            )?;

            let vault_json = vault_dir.join("vault.json");
            let mut store = if vault_json.is_file() {
                VaultStore::load(&vault_json)?
            } else {
                VaultStore {
                    topic: if scope.is_empty() {
                        query.clone()
                    } else {
                        scope.clone()
                    },
                    model_id: model.clone(),
                    atoms: Vec::new(),
                    ..Default::default()
                }
            };

            let existing_ids: std::collections::HashSet<String> =
                store.atoms.iter().map(|a| a.atom_id.clone()).collect();
            let to_analyze: Vec<cinecore_ir::MediaAtom> = virtual_atoms
                .into_iter()
                .filter(|a| !existing_ids.contains(&a.atom_id))
                .collect();

            let analyzed = if !to_analyze.is_empty() {
                analyze_atoms_gpu(&to_analyze, &vault_dir, &model, true)?
            } else {
                Vec::new()
            };
            if !analyzed.iter().any(|a| a.thumb_path.contains("virtual_sprites")) {
                let _ = std::fs::remove_dir_all(&sprite_dir);
            }

            let added_n = analyzed.len();
            let clean_n = analyzed.iter().filter(|a| a.clean).count();
            let gated_n = added_n.saturating_sub(clean_n);
            store.atoms.extend(analyzed);
            store.save(&vault_json)?;

            println!(
                "Virtual Ingest Complete: +{} virtual atoms ({} clean, {} filtered by Trash Gate) -> {} (total={})",
                added_n,
                clean_n,
                gated_n,
                vault_json.display(),
                store.atoms.len()
            );
        }
        Commands::MaterializeSolved {
            solved,
            vault,
            media_dir,
            pad_sec,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            std::fs::create_dir_all(&media_dir)?;
            let tl = SolvedTimeline::load(&solved)?;
            let mut vs = VaultStore::load(&vault)?;

            let mut target_ids: Vec<(String, u64)> = Vec::new();
            let mut seen_ids = std::collections::HashSet::new();
            for sn in &tl.nodes {
                if let Some(aid) = &sn.chosen_atom_id {
                    if seen_ids.insert(aid.clone()) {
                        target_ids.push((aid.clone(), sn.node.duration_ms()));
                    }
                }
            }

            let mut downloaded = 0usize;
            let mut already_local = 0usize;
            let mut failed = 0usize;

            for (aid, beat_dur_ms) in target_ids {
                let Some(atom) = vs.atoms.iter_mut().find(|a| a.atom_id == aid) else {
                    continue;
                };
                if !atom.uri.is_empty() && Path::new(&atom.uri).is_file() {
                    already_local += 1;
                    continue;
                }
                let Some(url) = atom.virtual_url.clone() else {
                    continue;
                };
                let raw_start_s = atom.start_ms as f64 / 1000.0;
                let min_win_s = (beat_dur_ms as f64 / 1000.0).max(4.5);
                let raw_end_s = (atom.end_ms as f64 / 1000.0).max(raw_start_s + min_win_s);
                let dl_start_s = (raw_start_s - pad_sec.max(0.0)).max(0.0);
                let dl_end_s = raw_end_s + pad_sec.max(0.0);
                let dest_mp4 = media_dir.join(format!("{}.mp4", atom.atom_id));

                match sniper_download_clip(&url, dl_start_s, dl_end_s, &dest_mp4) {
                    Ok(mp4_path) => {
                        let abs_uri = std::fs::canonicalize(&mp4_path)
                            .unwrap_or_else(|_| mp4_path.clone())
                            .to_string_lossy()
                            .replace("\\\\?\\", "");
                        match verify_downloaded_media(&mp4_path, "video", 360) {
                            Ok((w, h, dur_s)) => {
                                let trim_in_ms = ((raw_start_s - dl_start_s).max(0.0) * 1000.0).round() as u64;
                                let actual_end_ms = (dur_s * 1000.0).round() as u64;
                                atom.uri = abs_uri;
                                atom.width = w;
                                atom.height = h;
                                atom.start_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                                atom.end_ms = actual_end_ms.max(atom.start_ms + 1500);
                                downloaded += 1;
                                println!(
                                    "Materialized [{}] -> {} ({}x{}, {:.2}s)",
                                    atom.atom_id,
                                    mp4_path.display(),
                                    w,
                                    h,
                                    dur_s
                                );
                            }
                            Err(e) => {
                                eprintln!("Verify failed for {}: {e}", atom.atom_id);
                                failed += 1;
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Sniper download failed for {} ({url}): {e}", atom.atom_id);
                        failed += 1;
                    }
                }
            }
            vs.save(&vault)?;
            println!(
                "Materialize Solved Complete: downloaded={}, already_local={}, failed={}",
                downloaded, already_local, failed
            );
        }
        Commands::InspectClip {
            input,
            start,
            end,
            fps,
            out,
        } => {
            let rep = inspect_clip_filmstrip(&input, start, end, fps, &out)?;
            println!(
                "Inspect Clip Saved -> {} ({:.2}s..{:.2}s @ {:.1}fps, {} frames, audio_waveform={})",
                rep.out_image, rep.start_s, rep.end_s, rep.fps, rep.frame_count, rep.has_audio
            );
        }
        Commands::Init {
            project_dir,
            topic,
            title,
            plugin,
            plugins_dir,
            srt,
            voice,
            bgm,
        } => {
            let bp_path = run_init_verb(
                &project_dir,
                &topic,
                &title,
                &plugin,
                &plugins_dir,
                srt.as_deref(),
                &voice,
                &bgm,
            )?;
            println!(
                "Initialized CineCore 5.0 project [{}] -> {} (blueprint={})",
                plugin,
                project_dir.display(),
                bp_path.display()
            );
        }
        Commands::Voice {
            voice,
            blueprint,
            out_prosody,
            out_blueprint,
            transcribe_srt,
            words_out,
            max_snap_ms,
            min_clip_ms,
        } => {
            if let Some(srt_out) = transcribe_srt {
                transcribe_voice_to_srt_with_words(&voice, &srt_out, words_out.as_deref())?;
                println!("Transcribed SRT -> {}", srt_out.display());
            }
            let pros = analyze_voice_prosody(&voice)?;
            let pros_out = out_prosody.unwrap_or_else(|| {
                blueprint
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join("prosody_profile.json")
            });
            pros.save(&pros_out)?;
            let mut bp = DirectorBlueprint::load(&blueprint)?;
            let snapped = snap_blueprint_to_prosody(&mut bp, &pros, max_snap_ms, min_clip_ms);
            let bp_out = out_blueprint.unwrap_or_else(|| blueprint.clone());
            bp.save(&bp_out)?;
            println!(
                "Voice Prosody Ready: pauses={} | peaks={} | snapped_cuts={} -> {}",
                pros.pauses.len(),
                pros.emphasis_peaks.len(),
                snapped,
                bp_out.display()
            );
        }
        Commands::Hunt {
            project_dir,
            query,
            blueprint,
            local_dir,
            youtube_top,
            no_whisper,
            cookies,
            cookies_browser,
            promote_top,
            drop_cache,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let bp_for_promote = blueprint
                .as_ref()
                .filter(|p| p.is_file())
                .and_then(|p| DirectorBlueprint::load(p).ok());
            let vault_dir = project_dir.join("vault");
            std::fs::create_dir_all(&vault_dir)?;
            let manifest_path = project_dir.join("sources.json");
            let mut mf = if manifest_path.is_file() {
                SourceManifest::load(&manifest_path)?
            } else {
                SourceManifest {
                    topic: query.clone().unwrap_or_else(|| "cinecore".into()),
                    sources: Vec::new(),
                }
            };

            if let Some(ld) = local_dir {
                if ld.is_dir() {
                    for entry in std::fs::read_dir(&ld)? {
                        let p = entry?.path();
                        if !p.is_file() {
                            continue;
                        }
                        let ext = p
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if matches!(
                            ext.as_str(),
                            "mp4" | "mov" | "mkv" | "webm" | "jpg" | "jpeg" | "png" | "webp"
                        ) {
                            let abs = std::fs::canonicalize(&p)
                                .unwrap_or_else(|_| p.clone())
                                .to_string_lossy()
                                .replace("\\\\?\\", "");
                            if !mf.sources.iter().any(|s| s.path == abs) {
                                let title = p
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("local")
                                    .to_string();
                                mf.sources.push(SourceEntry {
                                    id: stable_id("loc", &abs),
                                    title,
                                    path: abs,
                                    phase: "now".into(),
                                    tags: vec!["local".into()],
                                    ..Default::default()
                                });
                            }
                        }
                    }
                    mf.save(&manifest_path)?;
                }
            }

            if let Some(bp_p) = blueprint.filter(|p| p.is_file()) {
                let bp = DirectorBlueprint::load(&bp_p)?;
                let idx = hunt_blueprint(&bp, None, 0.088, 10, &HunterConfig::default())?;
                idx.save(&project_dir.join("hunt_index.json"))?;
                let _ = materialize_index(
                    &idx,
                    &manifest_path,
                    &project_dir.join("hunted_media"),
                    2,
                    1,
                    500,
                )?;
                mf = SourceManifest::load(&manifest_path)?;
            }

            let mut store = if !mf.sources.is_empty() {
                build_deep_vault(
                    &mf,
                    &vault_dir,
                    "google/siglip2-so400m-patch14-384",
                    0,
                    no_whisper,
                    false,
                )?
            } else {
                VaultStore {
                    topic: mf.topic.clone(),
                    model_id: "google/siglip2-so400m-patch14-384".into(),
                    atoms: Vec::new(),
                    ..Default::default()
                }
            };

            if let Some(q) = query {
                if !q.trim().is_empty() && youtube_top > 0 {
                    let sprite_dir = vault_dir.join("virtual_sprites");
                    let v_atoms = build_virtual_internet_atoms(
                        &q,
                        youtube_top,
                        "",
                        "now",
                        &sprite_dir,
                        4,
                        3,
                    )?;
                    let seen: std::collections::HashSet<String> =
                        store.atoms.iter().map(|a| a.atom_id.clone()).collect();
                    let fresh: Vec<_> = v_atoms
                        .into_iter()
                        .filter(|a| !seen.contains(&a.atom_id))
                        .collect();
                    let mut keep_sprites = false;
                    if !fresh.is_empty() {
                        let analyzed = analyze_atoms_gpu(
                            &fresh,
                            &vault_dir,
                            "google/siglip2-so400m-patch14-384",
                            true,
                        )?;
                        keep_sprites = analyzed.iter().any(|a| a.thumb_path.contains("virtual_sprites"));
                        store.atoms.extend(analyzed);
                    }
                    if !keep_sprites {
                        let _ = std::fs::remove_dir_all(&sprite_dir);
                    }
                }
            }

            let focals = populate_photo_focal_points(&mut store);
            let vault_json_path = vault_dir.join("vault.json");
            store.save(&vault_json_path)?;
            println!(
                "Hunt Complete -> {} (atoms={}, photo_focals={})",
                vault_json_path.display(),
                store.atoms.len(),
                focals
            );

            if promote_top > 0 {
                let picked_ids = select_top_internet_sources_for_promotion(
                    &store,
                    bp_for_promote.as_ref(),
                    promote_top,
                );
                if !picked_ids.is_empty() {
                    println!(
                        "Filter-1 Selected {} Internet Source(s) for First-Class scdet Promotion: {}",
                        picked_ids.len(),
                        picked_ids.join(", ")
                    );
                    let (ps, ca) = promote_internet_sources_to_scdet(
                        &vault_json_path,
                        &vault_dir,
                        &picked_ids,
                        true,
                        drop_cache,
                        0,
                        no_whisper,
                    )?;
                    println!(
                        "Internet Promotion Complete: promoted_sources={ps}, clean_scdet_5frame_atoms={ca}"
                    );
                    store = VaultStore::load(&vault_json_path)?;
                }
            }

            let unindexed_clean = store
                .atoms
                .iter()
                .filter(|a| a.clean && a.scene_id.is_empty())
                .count();
            let has_long_unindexed = unindexed_clean >= 12
                || store
                    .atoms
                    .iter()
                    .any(|a| !a.is_photo() && a.end_ms >= 180_000 && a.scene_id.is_empty());
            if has_long_unindexed {
                let bible_p = project_dir.join("story_bible.json");
                let sheets_p = project_dir.join("scene_sheets");
                let cache_p = project_dir.join("story_cache");
                let bible = index_film_to_story_bible(
                    &vault_json_path,
                    &bible_p,
                    &sheets_p,
                    None,
                    &store.topic,
                    &cache_p,
                    48,
                )?;
                println!(
                    "Universal Story Bible Auto-Indexed (Local + 0-MB Internet + Web Photos): {} scenes | {} subject clusters -> {} + {} (Director: inspect scene_sheets, enrich with 'cinecore understand --enrichment ...', and lock scene/character arcs before 'cut')",
                    bible.scenes.len(),
                    bible.character_map.len(),
                    bible_p.display(),
                    sheets_p.display()
                );
            }
        }
        Commands::Understand {
            vault,
            out_bible,
            sheets_dir,
            srt,
            film_title,
            whisper_cache_dir,
            max_scenes,
            enrichment,
        } => {
            let bible = index_film_to_story_bible(
                &vault,
                &out_bible,
                &sheets_dir,
                srt.as_deref(),
                &film_title,
                &whisper_cache_dir,
                max_scenes,
            )?;
            println!(
                "Story Bible Indexed [{}]: {} scenes | {} character clusters -> {} (sheets: {})",
                bible.film_title,
                bible.scenes.len(),
                bible.character_map.len(),
                out_bible.display(),
                sheets_dir.display()
            );
            if let Some(enr_p) = enrichment.filter(|p| p.is_file()) {
                let (cu, su) = enrich_story_bible(&out_bible, &vault, &enr_p)?;
                println!(
                    "Story Bible Enriched: {} character name(s), {} scene summary(ies) stamped onto Vault atoms.",
                    cu, su
                );
            }
            if let Ok(vs_inv) = VaultStore::load(&vault) {
                let inv_path = vault.parent().unwrap_or(Path::new(".")).join("vault_inventory.md");
                if let Ok(inv_stats) = generate_vault_inventory_md(&vs_inv, Some(&bible), &inv_path) {
                    println!(
                        "Vault Inventory Updated -> {} ({} clean atoms, {} EventArcs)",
                        inv_path.display(),
                        inv_stats.total_clean,
                        inv_stats.event_arcs
                    );
                }
            }
        }
        Commands::PromoteInternet {
            vault,
            blueprint,
            source_ids,
            top,
            in_ram,
            no_ram,
            drop_cache,
            max_shots,
            no_whisper,
            out_bible,
            sheets_dir,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let vs = VaultStore::load(&vault)?;
            let bp_opt = blueprint
                .as_ref()
                .filter(|p| p.is_file())
                .and_then(|p| DirectorBlueprint::load(p).ok());
            let target_ids: Vec<String> = if let Some(sids) = source_ids {
                sids.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            } else {
                select_top_internet_sources_for_promotion(&vs, bp_opt.as_ref(), top)
            };
            if target_ids.is_empty() {
                println!("Filter-1 PromoteInternet: 0 eligible unpromoted Internet sources found.");
            } else {
                let vault_dir = vault.parent().unwrap_or(Path::new(".")).to_path_buf();
                let in_ram_preferred = in_ram || !no_ram;
                println!(
                    "Promoting {} Internet Source(s) via scdet + 5-frame 1.0fps Salience (in_ram={}): {}",
                    target_ids.len(),
                    in_ram_preferred,
                    target_ids.join(", ")
                );
                let (ps, ca) = promote_internet_sources_to_scdet(
                    &vault,
                    &vault_dir,
                    &target_ids,
                    in_ram_preferred,
                    drop_cache,
                    max_shots,
                    no_whisper,
                )?;
                println!(
                    "PromoteInternet Complete: promoted_sources={ps}, clean_scdet_atoms={ca} -> {}",
                    vault.display()
                );

                let project_root = vault_dir.parent().unwrap_or(&vault_dir);
                let default_bible = project_root.join("story_bible.json");
                let bible_target = out_bible.or_else(|| {
                    if default_bible.is_file() {
                        Some(default_bible)
                    } else {
                        None
                    }
                });
                if let Some(bp_out) = bible_target {
                    let sdir = sheets_dir.unwrap_or_else(|| project_root.join("scene_sheets"));
                    let cache_d = project_root.join("story_cache");
                    let bible = index_film_to_story_bible(
                        &vault,
                        &bp_out,
                        &sdir,
                        None,
                        &vs.topic,
                        &cache_d,
                        48,
                    )?;
                    println!(
                        "Universal Story Bible Refreshed: {} scenes | {} subject clusters -> {} + {}",
                        bible.scenes.len(),
                        bible.character_map.len(),
                        bp_out.display(),
                        sdir.display()
                    );
                }
            }
        }
        Commands::See {
            mode,
            solved,
            vault,
            out,
            rows_per_sheet,
            only_priority,
            input,
            start,
            end,
            fps,
        } => match mode.trim().to_ascii_lowercase().as_str() {
            "sheets" | "sheet" => {
                let s = solved.ok_or_else(|| anyhow::anyhow!("--solved required for --mode sheets"))?;
                let v = vault.ok_or_else(|| anyhow::anyhow!("--vault required for --mode sheets"))?;
                run_vlm_sheet_renderer(&s, &v, &out, rows_per_sheet, only_priority)?;
            }
            "clip" | "fps" => {
                let inp = input.ok_or_else(|| anyhow::anyhow!("--input required for --mode clip"))?;
                let rep = inspect_clip_filmstrip(&inp, start, end, fps, &out)?;
                println!(
                    "See Clip -> {} ({:.2}s..{:.2}s @ {:.1}fps, {} frames, audio_waveform={})",
                    rep.out_image, rep.start_s, rep.end_s, rep.fps, rep.frame_count, rep.has_audio
                );
            }
            other => bail!("Unknown --mode '{other}'. Expected 'sheets' or 'clip'."),
        },
        Commands::Gfx {
            html,
            template,
            data,
            out,
            width,
            height,
            duration,
            fps,
            transparent,
            aspect,
            theme,
            preview_strip,
            preview_only,
            gfx_plan,
            beat_id,
            start_ms,
            word_events,
        } => {
            if !preview_only && out.is_none() {
                bail!("Provide --out <path> (or pass --preview-only --preview-strip <png>)");
            }
            let aspect_norm = aspect.trim().to_ascii_lowercase();
            let (eff_w, eff_h) = if (aspect_norm == "9:16" || aspect_norm == "vertical" || aspect_norm == "shorts")
                && width == 1920
                && height == 1080
            {
                (1080u32, 1920u32)
            } else {
                (width, height)
            };
            let parsed_word_events: Vec<WordEvent> = if let Some(we_raw) = word_events {
                let wt = we_raw.trim();
                if Path::new(wt).is_file() {
                    let raw = std::fs::read_to_string(wt)?;
                    serde_json::from_str(raw.trim_start_matches('\u{feff}'))?
                } else {
                    serde_json::from_str(wt)?
                }
            } else {
                Vec::new()
            };
            let html_base_path = out
                .as_ref()
                .or(preview_strip.as_ref())
                .cloned()
                .unwrap_or_else(|| std::env::temp_dir().join("cinecore_gfx_preview.html"));
            let html_path = if let Some(h) = html {
                h
            } else if let Some(tpl) = template {
                let trimmed = data.trim();
                let mut data_val: serde_json::Value = if Path::new(trimmed).is_file() {
                    let raw = std::fs::read_to_string(trimmed)?;
                    serde_json::from_str(raw.trim_start_matches('\u{feff}'))?
                } else {
                    serde_json::from_str(trimmed)?
                };
                if let Some(obj) = data_val.as_object_mut() {
                    if !obj.contains_key("aspect") && !aspect.trim().is_empty() {
                        obj.insert("aspect".into(), serde_json::json!(aspect));
                    }
                    if !obj.contains_key("theme") && !theme.trim().is_empty() && theme != "auto" {
                        obj.insert("theme".into(), serde_json::json!(theme));
                    }
                }
                let html_str = render_template_html(&tpl, &data_val, transparent)?;
                let gen_html = html_base_path.with_extension("html");
                if let Some(p) = gen_html.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&gen_html, html_str)?;
                gen_html
            } else {
                bail!("Provide either --html <path> or --template <name>");
            };

            let render_opts = HtmlRenderOptions {
                width: eff_w,
                height: eff_h,
                fps,
                duration_s: duration,
                transparent,
                word_events: parsed_word_events,
            };

            if let Some(strip_path) = preview_strip {
                let srep = render_html_preview_strip(&html_path, &strip_path, &render_opts)?;
                println!(
                    "HTML5/SVG GFX Preview Strip -> {} ({}x{}, alpha={})",
                    srep.out_path, srep.width, srep.height, srep.transparent
                );
            }

            if !preview_only {
                let out_path = out.expect("checked above");
                let rep = render_html_to_video(&html_path, &out_path, &render_opts)?;
                println!(
                    "HTML5/SVG GFX Rendered -> {} ({}x{} @ {}fps, {} frames, alpha={})",
                    rep.out_path, rep.width, rep.height, rep.fps, rep.frames, rep.transparent
                );

                if let Some(gp_path) = gfx_plan {
                    let mut gp = if gp_path.is_file() {
                        MotionGfxPlan::load(&gp_path)?
                    } else {
                        MotionGfxPlan {
                            project_name: "CineCore9".into(),
                            punch_ins: Vec::new(),
                            kinetic_callouts: Vec::new(),
                            split_screens: Vec::new(),
                            newspaper_cards: Vec::new(),
                            html_overlays: Vec::new(),
                            stats: GfxStats {
                                total_punch_ins: 0,
                                total_kinetic_callouts: 0,
                                total_split_screens: 0,
                                total_newspaper_cards: 0,
                                visual_interrupts_per_min: 0.0,
                            },
                        }
                    };
                    gp.html_overlays.push(HtmlGfxCue {
                        beat_id: beat_id.unwrap_or(1),
                        start_ms,
                        duration_ms: (duration * 1000.0).round() as u64,
                        html_path: html_path.to_string_lossy().to_string(),
                        transparent,
                        rendered_path: out_path.to_string_lossy().to_string(),
                    });
                    gp.save(&gp_path)?;
                    println!("Registered HtmlGfxCue -> {}", gp_path.display());
                }
            }
        }
        Commands::Cut {
            blueprint,
            vault,
            plugin,
            plugins_dir,
            out,
            lock,
            materialize_dir,
            beam_width,
            pad_sec,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let mut bp = DirectorBlueprint::load(&blueprint)?;
            let mut vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(None, Some(plugin), &plugins_dir)?;
            let work = out.parent().unwrap_or(Path::new(".")).join("solver_tmp");
            if let Some(lock_path) = lock.filter(|p| p.is_file()) {
                let raw = std::fs::read_to_string(&lock_path)?;
                let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
                let (pinned, rejected) = pre_apply_lock_before_solve(&mut bp, &mut vs, &lock_val);
                println!("Cut Lock Pre-Applied: pinned={pinned}, rejected_atoms={rejected}");
            }
            let has_embs = bp.nodes.len() > 0 && vs.atoms.iter().any(|a| !a.embedding.is_empty());
            let embs_opt = if has_embs {
                encode_blueprint_cues(&bp, &work, &vs.model_id).ok()
            } else {
                None
            };
            let solved = solve_sequence(&bp, &vs, &spec, embs_opt.as_deref(), beam_width)?;

            if let Some(mdir) = materialize_dir {
                std::fs::create_dir_all(&mdir)?;
                let mut seen_aids = std::collections::HashSet::new();
                struct MatJob {
                    aid: String,
                    url: String,
                    raw_start_s: f64,
                    s_s: f64,
                    e_s: f64,
                    dest: PathBuf,
                }
                let mut jobs: Vec<MatJob> = Vec::new();
                let mut already_local = 0usize;

                for sn in &solved.nodes {
                    let Some(aid) = &sn.chosen_atom_id else { continue };
                    if !seen_aids.insert(aid.clone()) {
                        continue;
                    }
                    let Some(atom) = vs.atoms.iter_mut().find(|a| &a.atom_id == aid) else { continue };
                    if !atom.uri.is_empty() && Path::new(&atom.uri).is_file() {
                        already_local += 1;
                        continue;
                    }
                    let Some(url) = atom.virtual_url.clone() else { continue };
                    let raw_start_s = atom.start_ms as f64 / 1000.0;
                    let min_win_s = (sn.node.duration_ms() as f64 / 1000.0).max(4.5);
                    let raw_end_s = (atom.end_ms as f64 / 1000.0).max(raw_start_s + min_win_s);
                    let s_s = (raw_start_s - pad_sec.max(0.0)).max(0.0);
                    let e_s = raw_end_s + pad_sec.max(0.0);
                    let dest = mdir.join(format!("{}.mp4", atom.atom_id));

                    // Reuse already downloaded valid HD clip on disk if present
                    if dest.is_file() && std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) > 20_000 {
                        if let Ok((w, h, d)) = verify_downloaded_media(&dest, "video", 360) {
                            if w >= 720 {
                                let trim_in_ms = ((raw_start_s - s_s).max(0.0) * 1000.0).round() as u64;
                                let actual_end_ms = (d * 1000.0).round() as u64;
                                atom.uri = std::fs::canonicalize(&dest)
                                    .unwrap_or_else(|_| dest.clone())
                                    .to_string_lossy()
                                    .replace("\\\\?\\", "");
                                atom.width = w;
                                atom.height = h;
                                atom.start_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                                atom.end_ms = actual_end_ms.max(atom.start_ms + 1500);
                                already_local += 1;
                                continue;
                            }
                        }
                    }

                    jobs.push(MatJob {
                        aid: aid.clone(),
                        url,
                        raw_start_s,
                        s_s,
                        e_s,
                        dest,
                    });
                }

                if !jobs.is_empty() {
                    let sources_dir = mdir.join("_sources");
                    std::fs::create_dir_all(&sources_dir)?;
                    let mut url_map: HashMap<String, PathBuf> = HashMap::new();
                    let mut unique_sources: Vec<(String, PathBuf)> = Vec::new();
                    for job in &jobs {
                        if !url_map.contains_key(&job.url) {
                            let src_p = sources_dir.join(format!("{}.mp4", stable_id("yt", &job.url)));
                            url_map.insert(job.url.clone(), src_p.clone());
                            unique_sources.push((job.url.clone(), src_p));
                        }
                    }

                    println!(
                        "Materializing {} virtual clip(s) from {} unique YouTube source(s) (already_local={})...",
                        jobs.len(),
                        unique_sources.len(),
                        already_local
                    );

                    // Phase A: Download each unique YouTube video ONCE natively (--js-runtimes node -N 4)
                    let src_idx = std::sync::atomic::AtomicUsize::new(0);
                    let src_ok = std::sync::atomic::AtomicUsize::new(0);
                    let dl_workers = 4usize.min(unique_sources.len().max(1));
                    std::thread::scope(|s| {
                        for _ in 0..dl_workers {
                            s.spawn(|| loop {
                                let i = src_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some((url, out_p)) = unique_sources.get(i) else { break };
                                if download_youtube_source_native(url, out_p, 150).is_ok() {
                                    let done_n = src_ok.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                    println!("  -> source ready {done_n}/{}: {}", unique_sources.len(), out_p.file_name().unwrap_or_default().to_string_lossy());
                                } else {
                                    eprintln!("  -> source download failed: {url}");
                                }
                            });
                        }
                    });

                    // Phase B: Fast local FFmpeg slice for every winning beat across 6 workers
                    struct MatRes {
                        aid: String,
                        uri: String,
                        w: u32,
                        h: u32,
                        start_ms: u64,
                        end_ms: u64,
                    }
                    let next_idx = std::sync::atomic::AtomicUsize::new(0);
                    let ok_cnt = std::sync::atomic::AtomicUsize::new(0);
                    let fail_cnt = std::sync::atomic::AtomicUsize::new(0);
                    let results_mtx = std::sync::Mutex::new(Vec::<MatRes>::new());

                    let workers = 6usize.min(jobs.len().max(1));
                    std::thread::scope(|s| {
                        for _ in 0..workers {
                            s.spawn(|| loop {
                                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some(job) = jobs.get(idx) else { break };
                                let Some(src_mp4) = url_map.get(&job.url) else {
                                    fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    continue;
                                };
                                match trim_local_clip_fast(src_mp4, job.s_s, job.e_s, &job.dest) {
                                    Ok(mp4) => match verify_downloaded_media(&mp4, "video", 240) {
                                        Ok((w, h, d)) => {
                                            let trim_in_ms = ((job.raw_start_s - job.s_s).max(0.0) * 1000.0).round() as u64;
                                            let actual_end_ms = (d * 1000.0).round() as u64;
                                            let uri = std::fs::canonicalize(&mp4)
                                                .unwrap_or(mp4)
                                                .to_string_lossy()
                                                .replace("\\\\?\\", "");
                                            let st_ms = trim_in_ms.min(actual_end_ms.saturating_sub(1500));
                                            let en_ms = actual_end_ms.max(st_ms + 1500);
                                            if let Ok(mut g) = results_mtx.lock() {
                                                g.push(MatRes {
                                                    aid: job.aid.clone(),
                                                    uri,
                                                    w,
                                                    h,
                                                    start_ms: st_ms,
                                                    end_ms: en_ms,
                                                });
                                            }
                                            let n = ok_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                            if n % 20 == 0 {
                                                println!("  -> trimmed {n}/{}", jobs.len());
                                            }
                                        }
                                        Err(_) => {
                                            fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                        }
                                    },
                                    Err(_) => {
                                        fail_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    }
                                }
                            });
                        }
                    });

                    let finished = results_mtx.into_inner().unwrap_or_default();
                    let dl_ok = finished.len();
                    let dl_fail = fail_cnt.load(std::sync::atomic::Ordering::Relaxed);
                    for res in finished {
                        if let Some(atom) = vs.atoms.iter_mut().find(|a| a.atom_id == res.aid) {
                            atom.uri = res.uri;
                            atom.width = res.w;
                            atom.height = res.h;
                            atom.start_ms = res.start_ms;
                            atom.end_ms = res.end_ms;
                        }
                    }
                    if dl_fail == 0 {
                        let _ = std::fs::remove_dir_all(&sources_dir);
                    }
                    vs.save(&vault)?;
                    println!(
                        "Materialized ok={dl_ok}, failed={dl_fail}, already_local={already_local} -> {}",
                        mdir.display()
                    );
                } else {
                    vs.save(&vault)?;
                    println!("Materialized ok=0, failed=0, already_local={already_local} -> {}", mdir.display());
                }
            } else {
                vs.save(&vault)?;
            }

            solved.save(&out)?;
            let matched = solved.nodes.iter().filter(|n| n.chosen_atom_id.is_some()).count();
            println!("Cut Complete: {matched}/{} beats -> {}", solved.nodes.len(), out.display());
        }
        Commands::EditPack {
            solved,
            vault,
            out_dir,
            batch_size,
            top_k,
            start_beat,
            end_beat,
            smart,
            auto_accept_siglip,
        } => {
            let summary = run_edit_pack_verb(
                &solved,
                &vault,
                &out_dir,
                batch_size,
                top_k,
                start_beat,
                end_beat,
                smart,
                auto_accept_siglip,
            )?;
            println!(
                "EditPack Complete: range_beats={} | review={} | auto_ok={} | gfx={} | token_savings={:.1}% | batches={} -> {}",
                summary.total_beats_in_range,
                summary.review_beats,
                summary.auto_ok_beats,
                summary.gfx_beats,
                summary.token_savings_pct,
                summary.batches.len(),
                out_dir.display()
            );
        }
        Commands::GraphIndex { vault, skip_story_gpu } => {
            let t0 = std::time::Instant::now();
            let mut vs = VaultStore::load(&vault)?;
            let gstats = build_temporal_context_graph(&mut vs);
            let graph_ms = t0.elapsed().as_millis();
            let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
            let story_vecs = if skip_story_gpu {
                0
            } else {
                populate_story_embeddings(&mut vs, &work_dir)?
            };
            vs.save(&vault)?;
            let inv_path = vault.parent().unwrap_or(Path::new(".")).join("vault_inventory.md");
            let _ = generate_vault_inventory_md(&vs, None, &inv_path);
            let total_ms = t0.elapsed().as_millis();
            println!(
                "GraphIndex Complete ({total_ms}ms total, pure_rust_graph={graph_ms}ms): clean={} | event_arcs={} | linked_edges={} | temporal_vecs={} | context_texts={} | story_vecs_added={} -> {} (inventory={})",
                gstats.total_clean,
                gstats.event_arcs,
                gstats.linked_edges,
                gstats.temporal_vecs_built,
                gstats.context_texts_built,
                story_vecs,
                vault.display(),
                inv_path.display()
            );
        }
        Commands::Refill {
            solved,
            blueprint,
            vault,
            project_dir,
            siglip_threshold,
            max_queries,
            promote_top,
            no_whisper,
            out_report,
            cookies,
            cookies_browser,
        } => {
            apply_cookie_env(cookies, cookies_browser);
            let solved_tl = SolvedTimeline::load(&solved)?;
            let bp = DirectorBlueprint::load(&blueprint)?;
            let before_store = VaultStore::load(&vault)?;
            let before_clean = before_store.atoms.iter().filter(|a| a.clean).count();

            let (refill_bp, items) = collect_refill_beats(&solved_tl, &bp, siglip_threshold);
            let report_path = out_report.unwrap_or_else(|| project_dir.join("refill_report.md"));

            if items.is_empty() {
                let md = render_refill_report_md(solved_tl.nodes.len(), &items, &[], 0, 0);
                if let Some(p) = report_path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&report_path, md)?;
                println!(
                    "Refill Complete: 0 weak non-GFX beats found -> {}",
                    report_path.display()
                );
            } else {
                let manifest_path = project_dir.join("sources.json");
                let vault_dir = vault.parent().unwrap_or(Path::new(".")).to_path_buf();
                std::fs::create_dir_all(&vault_dir)?;

                if !manifest_path.is_file() {
                    let fallback_topic = if !before_store.topic.trim().is_empty() {
                        before_store.topic.clone()
                    } else if !bp.video_title.trim().is_empty() {
                        bp.video_title.clone()
                    } else {
                        bp.project_name.clone()
                    };
                    let m = SourceManifest {
                        topic: fallback_topic,
                        sources: Vec::new(),
                    };
                    m.save(&manifest_path)?;
                }

                let tried_log_path = project_dir.join("tried_queries.json");
                let mut tried_log = TriedQueriesLog::load_or_default(&tried_log_path);
                let mut tried_set = tried_log.tried_set();

                let refill_cfg = HunterConfig {
                    gap_fill_mode: true,
                    cluster_beats: false,
                    ..HunterConfig::default()
                };
                let idx = hunt_blueprint_with_history(
                    &refill_bp,
                    Some(&solved_tl),
                    siglip_threshold,
                    max_queries,
                    &refill_cfg,
                    Some(&tried_set),
                )?;
                idx.save(&project_dir.join("refill_hunt_index.json"))?;

                tried_log.pass_count += 1;
                let current_pass = tried_log.pass_count;
                let mut queries_run: Vec<String> = Vec::with_capacity(idx.queries.len());
                for q in &idx.queries {
                    let norm = norm_query_key(&q.query);
                    if !norm.is_empty() && tried_set.insert(norm.clone()) {
                        tried_log.tried_queries.push(norm);
                    }
                    tried_log.history.push(TriedQueryRecord {
                        pass: current_pass,
                        angle: q.angle.clone(),
                        query: q.query.clone(),
                        entity_query: q.entity_query.clone(),
                        visual_query: q.visual_query.clone(),
                        native_query: q.native_query.clone(),
                        beat_ids: q.beat_ids.clone(),
                    });
                    queries_run.push(format!(
                        "[{}] {} (entity={} | visual={} | native={})",
                        q.angle, q.query, q.entity_query, q.visual_query, q.native_query
                    ));
                }
                tried_log.save(&tried_log_path)?;

                let _ = materialize_index(
                    &idx,
                    &manifest_path,
                    &project_dir.join("hunted_media"),
                    2,
                    1,
                    500,
                )?;
                let mf = SourceManifest::load(&manifest_path)?;

                let model_id = if before_store.model_id.trim().is_empty() {
                    "google/siglip2-so400m-patch14-384"
                } else {
                    before_store.model_id.as_str()
                };
                let mut updated_store = if !mf.sources.is_empty() {
                    build_deep_vault(&mf, &vault_dir, model_id, 0, no_whisper, false)?
                } else {
                    before_store.clone()
                };
                // Preserve prior virtual/internet atoms & video_digests outside sources.json
                let mut seen_aids: std::collections::HashSet<String> = updated_store
                    .atoms
                    .iter()
                    .map(|a| a.atom_id.clone())
                    .collect();
                for old_a in &before_store.atoms {
                    if (old_a.virtual_url.is_some() || old_a.source_id.starts_with("vyt_"))
                        && seen_aids.insert(old_a.atom_id.clone())
                    {
                        updated_store.atoms.push(old_a.clone());
                    }
                }
                if updated_store.video_digests.is_empty() && !before_store.video_digests.is_empty() {
                    updated_store.video_digests = before_store.video_digests.clone();
                }
                let _ = populate_photo_focal_points(&mut updated_store);
                updated_store.save(&vault)?;

                let mut promoted_sources = 0usize;
                if promote_top > 0 {
                    let picked = select_top_internet_sources_for_promotion(
                        &updated_store,
                        Some(&refill_bp),
                        promote_top,
                    );
                    if !picked.is_empty() {
                        let (ps, _) = promote_internet_sources_to_scdet(
                            &vault,
                            &vault_dir,
                            &picked,
                            true,
                            false,
                            0,
                            no_whisper,
                        )?;
                        promoted_sources = ps;
                        updated_store = VaultStore::load(&vault)?;
                    }
                }

                let after_clean = updated_store.atoms.iter().filter(|a| a.clean).count();
                let added_clean_atoms = after_clean.saturating_sub(before_clean);
                let md = render_refill_report_md(
                    solved_tl.nodes.len(),
                    &items,
                    &queries_run,
                    added_clean_atoms,
                    promoted_sources,
                );
                if let Some(p) = report_path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&report_path, md)?;
                println!(
                    "Refill Complete: targeted_beats={} | queries={} | added_clean_atoms={} | promoted={} -> {}",
                    items.len(),
                    queries_run.len(),
                    added_clean_atoms,
                    promoted_sources,
                    report_path.display()
                );
            }
        }
        Commands::Audit {
            solved,
            vault,
            plugin,
            plugins_dir,
            out_dir,
            sound_plan,
            gfx_plan,
            threshold,
        } => {
            let (rep, reel_jpg) = run_audit_verb(
                &solved,
                &vault,
                &plugin,
                &plugins_dir,
                &out_dir,
                sound_plan.as_deref(),
                gfx_plan.as_deref(),
                threshold,
            )?;
            println!(
                "Audit Complete: Score={:.2}/10 (Grade {}) | weak_beats={}/{} | reel={}",
                rep.overall_score,
                rep.grade,
                rep.beats_below_threshold,
                rep.total_beats,
                reel_jpg.display()
            );
        }
        Commands::Export {
            solved,
            vault,
            plugin,
            plugins_dir,
            out_dir,
            voice,
            gfx_plan,
            draft_name,
            drafts_root,
            register_in_capcut,
            max_render,
            separate_quote_stems,
            master_audio,
            studio_visuals,
            aspect,
            theme,
            pro_overlays,
            kinetic_captions,
        } => {
            std::fs::create_dir_all(&out_dir)?;
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(None, Some(plugin), &plugins_dir)?;
            let vpath = voice.filter(|p| p.is_file()).or_else(|| {
                if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
                    Some(PathBuf::from(&tl.voice_path))
                } else {
                    None
                }
            });
            let pros = vpath.as_ref().and_then(|vp| analyze_voice_prosody(vp).ok());
            let bgm_grid = if !tl.bgm_path.is_empty() && Path::new(&tl.bgm_path).is_file() {
                detect_bgm_downbeats(Path::new(&tl.bgm_path)).ok()
            } else {
                None
            };
            let overlays_dir = out_dir.join("overlays");
            let _ = ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;
            let sp = build_sound_design_plan_with_grid(
                &tl,
                &vs,
                &spec,
                pros.as_ref(),
                bgm_grid.as_ref(),
            );
            let mut gp = build_motion_gfx_plan(&tl, &vs, &spec, pros.as_ref(), None);
            if let Some(gp_in) = gfx_plan.filter(|p| p.is_file()) {
                if let Ok(custom_gp) = MotionGfxPlan::load(&gp_in) {
                    gp.html_overlays.extend(custom_gp.html_overlays);
                    gp.recompute_stats(tl.nodes.last().map(|n| n.node.end_ms).unwrap_or(1000));
                }
            }
            let _ = render_gfx_plan_assets(&mut gp, &out_dir.join("gfx_assets"), max_render)?;
            let dname = draft_name.or_else(|| Some(format!("{}_v5", tl.project_name)));
            let exp_opts = CapCutExportOptions {
                separate_quote_stems,
                master_audio,
                studio_visuals,
                max_studio_renders: if max_render == 0 { 12 } else { max_render },
                aspect_ratio: aspect,
                theme,
                pro_overlays,
                kinetic_captions,
            };
            let exp = export_capcut_v9_studio(
                &tl,
                &vs,
                &spec,
                &overlays_dir,
                drafts_root.as_deref(),
                dname.as_deref(),
                register_in_capcut,
                true,
                Some(&sp),
                Some(&gp),
                &exp_opts,
            )?;
            println!(
                "Export Complete -> {} | Duration={:.2}s | V1={} | GFX={} | SfxCues={} | FoleyCues={}",
                exp.draft_dir.display(),
                exp.total_duration_ms as f64 / 1000.0,
                exp.v1_segments,
                exp.gfx_overlays,
                exp.sfx_cues,
                sp.foley_cues.len(),
            );
        }
        Commands::WatchCritic {
            solved,
            vault,
            blueprint,
            gfx_plan,
            plugin,
            plugins_dir,
            out_dir,
            backend,
            max_seconds,
            apply,
        } => {
            std::fs::create_dir_all(&out_dir)?;
            let preview_mp4 = out_dir.join("preview_480p.mp4");
            let audit_before_dir = out_dir.join("audit_before");
            let patches_json = out_dir.join("critic_patches.json");

            run_preview_render(
                &solved,
                &vault,
                &preview_mp4,
                gfx_plan.as_deref(),
                15,
                480,
                false,
                max_seconds,
            )?;
            let (rep_before, _) = run_audit_verb(
                &solved,
                &vault,
                &plugin,
                &plugins_dir,
                &audit_before_dir,
                None,
                gfx_plan.as_deref(),
                8.5,
            )?;
            let audit_json = audit_before_dir.join("audit_report.json");

            let py = python_gpu_exe();
            let wc_script = worker_script_path()
                .parent()
                .map(|d| d.join("watch_critic.py"))
                .unwrap_or_else(|| PathBuf::from("workers/watch_critic.py"));
            let wc_out = Command::new(&py)
                .arg(&wc_script)
                .arg("--video")
                .arg(&preview_mp4)
                .arg("--solved")
                .arg(&solved)
                .arg("--audit")
                .arg(&audit_json)
                .arg("--out-patches")
                .arg(&patches_json)
                .args(["--backend", &backend])
                .output()?;
            if !wc_out.status.success() {
                bail!(
                    "watch_critic.py failed: {}",
                    String::from_utf8_lossy(&wc_out.stderr).trim()
                );
            }
            print!("{}", String::from_utf8_lossy(&wc_out.stdout));

            let raw_p = std::fs::read_to_string(&patches_json)?;
            let ops = parse_critic_patches(&raw_p)?;
            if apply && !ops.is_empty() {
                let mut bp_opt = blueprint
                    .as_ref()
                    .filter(|p| p.is_file())
                    .map(|p| DirectorBlueprint::load(p))
                    .transpose()?;
                let mut tl = SolvedTimeline::load(&solved)?;
                let mut gp_opt = gfx_plan
                    .as_ref()
                    .filter(|p| p.is_file())
                    .map(|p| MotionGfxPlan::load(p))
                    .transpose()?;
                let vs = VaultStore::load(&vault)?;
                let pat_rep = apply_critic_patches(
                    &ops,
                    bp_opt.as_mut(),
                    Some(&mut tl),
                    gp_opt.as_mut(),
                    Some(&vs),
                );
                if let (Some(bp), Some(bp_path)) = (bp_opt.as_ref(), blueprint.as_ref()) {
                    bp.save(bp_path)?;
                }
                tl.save(&solved)?;
                if let (Some(gp), Some(gp_path)) = (gp_opt.as_ref(), gfx_plan.as_ref()) {
                    gp.save(gp_path)?;
                }
                let audit_after_dir = out_dir.join("audit_after");
                let (rep_after, _) = run_audit_verb(
                    &solved,
                    &vault,
                    &plugin,
                    &plugins_dir,
                    &audit_after_dir,
                    None,
                    gfx_plan.as_deref(),
                    8.5,
                )?;
                println!(
                    "WatchCritic Applied {}/{} patches | Score Before={:.2} (Grade {}) -> After={:.2} (Grade {})",
                    pat_rep.applied,
                    pat_rep.total_ops,
                    rep_before.overall_score,
                    rep_before.grade,
                    rep_after.overall_score,
                    rep_after.grade,
                );
            } else {
                println!(
                    "WatchCritic Dry-Run | Score={:.2} (Grade {}) | ProposedPatches={}",
                    rep_before.overall_score,
                    rep_before.grade,
                    ops.len(),
                );
            }
        }
        Commands::PreviewRender {
            solved,
            vault,
            out,
            gfx_plan,
            fps,
            height,
            no_hud,
            max_seconds,
        } => {
            run_preview_render(
                &solved,
                &vault,
                &out,
                gfx_plan.as_deref(),
                fps,
                height,
                no_hud,
                max_seconds,
            )?;
        }
        Commands::ApplyPatches {
            patches,
            blueprint,
            solved,
            gfx_plan,
            vault,
            out_blueprint,
            out_solved,
            out_gfx_plan,
        } => {
            let raw = std::fs::read_to_string(&patches)?;
            let ops: Vec<CriticPatchOp> = parse_critic_patches(&raw)?;
            let mut bp_opt = blueprint
                .as_ref()
                .map(|p| DirectorBlueprint::load(p))
                .transpose()?;
            let mut tl_opt = solved
                .as_ref()
                .map(|p| SolvedTimeline::load(p))
                .transpose()?;
            let mut gp_opt = gfx_plan
                .as_ref()
                .map(|p| MotionGfxPlan::load(p))
                .transpose()?;
            let vs_opt = vault
                .as_ref()
                .map(|p| VaultStore::load(p))
                .transpose()?;

            let report = apply_critic_patches(
                &ops,
                bp_opt.as_mut(),
                tl_opt.as_mut(),
                gp_opt.as_mut(),
                vs_opt.as_ref(),
            );

            if let (Some(bp), Some(src_p)) = (bp_opt.as_ref(), blueprint.as_ref()) {
                let dst = out_blueprint.as_ref().unwrap_or(src_p);
                bp.save(dst)?;
            }
            if let (Some(tl), Some(src_p)) = (tl_opt.as_ref(), solved.as_ref()) {
                let dst = out_solved.as_ref().unwrap_or(src_p);
                tl.save(dst)?;
            }
            if let (Some(gp), Some(src_p)) = (gp_opt.as_ref(), gfx_plan.as_ref()) {
                let dst = out_gfx_plan.as_ref().unwrap_or(src_p);
                gp.save(dst)?;
            }
            println!(
                "ApplyPatches Complete | total={} applied={} skipped={}",
                report.total_ops, report.applied, report.skipped
            );
            for note in &report.notes {
                println!("  - {note}");
            }
        }
        Commands::Inventory { vault, bible, out } => {
            let vs = VaultStore::load(&vault)?;
            let bible_opt = bible
                .as_ref()
                .filter(|p| p.is_file())
                .and_then(|p| FilmStoryBible::load(p).ok());
            let out_path = out.unwrap_or_else(|| {
                vault.parent().unwrap_or(Path::new(".")).join("vault_inventory.md")
            });
            let stats = generate_vault_inventory_md(&vs, bible_opt.as_ref(), &out_path)?;
            println!(
                "Vault Inventory Ready -> {} | clean={} (video={}, photo={}) | arcs={} | 1080p={} 720p={} 480p={}",
                out_path.display(),
                stats.total_clean,
                stats.video_atoms,
                stats.photo_atoms,
                stats.event_arcs,
                stats.res_1080p,
                stats.res_720p,
                stats.res_480p
            );
        }
        Commands::ProbeRam {
            urls,
            topic,
            cue,
            min_short_side,
        } => {
            let cfg = RamProbeConfig {
                min_short_side,
                ..RamProbeConfig::default()
            };
            let url_list: Vec<String> = urls
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let mut probed = Vec::with_capacity(url_list.len());
            for u in &url_list {
                match probe_url_in_ram(u, &cfg) {
                    Ok(r) => probed.push(r),
                    Err(e) => println!("FAIL probe {u}: {e}"),
                }
            }
            let py = python_gpu_exe();
            let script = worker_script_path();
            let verdicts = filter_ram_frames_with_gpu(&probed, &topic, &cue, &py, &script)?;
            for (pr, v) in probed.iter().zip(verdicts.iter()) {
                println!(
                    "[{}] {}x{} ({:.1}s) | topic={:.3} cue={:.3} pen={:.2} score={:.2} | {} -> {}",
                    if v.pass { "PASS" } else { "DROP" },
                    pr.width,
                    pr.height,
                    pr.duration_s,
                    v.topic_sim,
                    v.cue_sim,
                    v.resolution_penalty,
                    v.combined_score,
                    if v.reject_reason.is_empty() { "ok" } else { v.reject_reason.as_str() },
                    v.url
                );
            }
        }
        Commands::EnrichVault {
            vault,
            vlm_backend,
            vlm_model,
            max_atoms,
        } => {
            enrich_vault_deep(&vault, &vlm_backend, vlm_model.as_deref(), max_atoms)?;
            let mut vs = VaultStore::load(&vault)?;
            let gstats = build_temporal_context_graph(&mut vs);
            let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
            let story_vecs = populate_story_embeddings(&mut vs, &work_dir).unwrap_or(0);
            vs.save(&vault)?;
            let inv_path = vault.parent().unwrap_or(Path::new(".")).join("vault_inventory.md");
            let inv_stats = generate_vault_inventory_md(&vs, None, &inv_path)?;
            println!(
                "EnrichVault Complete -> {} | arcs={} | story_vecs={} | inventory={} ({} clean atoms)",
                vault.display(),
                gstats.event_arcs,
                story_vecs,
                inv_path.display(),
                inv_stats.total_clean
            );
        }
        Commands::DetectObjects {
            vault,
            labels,
            max_atoms,
        } => {
            let py = python_gpu_exe();
            let worker = worker_script_path()
                .parent()
                .map(|p| p.join("sam2_track.py"))
                .unwrap_or_else(|| PathBuf::from("workers/sam2_track.py"));
            let mut cmd = Command::new(&py);
            cmd.arg(&worker)
                .arg("--mode")
                .arg("detect-vault")
                .arg("--vault")
                .arg(&vault)
                .arg("--labels")
                .arg(&labels)
                .arg("--max-atoms")
                .arg(max_atoms.to_string());
            if std::env::var("HF_HOME").is_err() && Path::new(r"F:\AME_models\hf").exists() {
                cmd.env("HF_HOME", r"F:\AME_models\hf");
            }
            let st = cmd.status()?;
            if !st.success() {
                bail!("sam2_track.py --mode detect-vault failed with status {st}");
            }
            let mut vs = VaultStore::load(&vault)?;
            let gstats = build_temporal_context_graph(&mut vs);
            let work_dir = vault.parent().unwrap_or(Path::new(".")).join("graph_tmp");
            let story_vecs = populate_story_embeddings(&mut vs, &work_dir).unwrap_or(0);
            vs.save(&vault)?;
            let inv_path = vault.parent().unwrap_or(Path::new(".")).join("vault_inventory.md");
            let inv_stats = generate_vault_inventory_md(&vs, None, &inv_path)?;
            println!(
                "DetectObjects Complete -> {} | arcs={} | story_vecs={} | inventory={} ({} clean atoms)",
                vault.display(),
                gstats.event_arcs,
                story_vecs,
                inv_path.display(),
                inv_stats.total_clean
            );
        }
        Commands::TrackObject {
            video,
            start_ms,
            duration_ms,
            target,
            mode,
            label,
            text_behind,
            out_json,
            out_video,
            fps,
        } => {
            let py = python_gpu_exe();
            let worker = worker_script_path()
                .parent()
                .map(|p| p.join("sam2_track.py"))
                .unwrap_or_else(|| PathBuf::from("workers/sam2_track.py"));
            let mut cmd = Command::new(&py);
            cmd.arg(&worker)
                .arg("--mode")
                .arg("track")
                .arg("--video")
                .arg(&video)
                .arg("--start-ms")
                .arg(start_ms.to_string())
                .arg("--duration-ms")
                .arg(duration_ms.to_string())
                .arg("--target")
                .arg(&target)
                .arg("--mode-fx")
                .arg(&mode)
                .arg("--label")
                .arg(&label)
                .arg("--text-behind")
                .arg(&text_behind)
                .arg("--out-json")
                .arg(&out_json)
                .arg("--fps")
                .arg(fps.to_string());
            if let Some(ov) = &out_video {
                cmd.arg("--out-video").arg(ov);
            }
            if std::env::var("HF_HOME").is_err() && Path::new(r"F:\AME_models\hf").exists() {
                cmd.env("HF_HOME", r"F:\AME_models\hf");
            }
            let st = cmd.status()?;
            if !st.success() {
                bail!("sam2_track.py --mode track failed with status {st}");
            }
            println!("TrackObject Complete -> {}", out_json.display());
        }
        Commands::CdpSniff { url, timeout, out } => {
            let hits = cdp_sniff_page_media(&url, timeout)?;
            println!("CdpSniff captured {} clean media hits from {}", hits.len(), url);
            for (i, h) in hits.iter().take(20).enumerate() {
                println!(
                    "  [{}] ({}) len={} ephem={} | {}",
                    i + 1,
                    h.kind,
                    h.content_length,
                    h.ephemeral,
                    h.media_url
                );
            }
            if let Some(out_path) = out {
                if let Some(p) = out_path.parent() {
                    if !p.as_os_str().is_empty() {
                        std::fs::create_dir_all(p)?;
                    }
                }
                std::fs::write(&out_path, serde_json::to_string_pretty(&hits)?)?;
                println!("Saved CDP hits -> {}", out_path.display());
            }
        }
        Commands::GlobalSync { vault, global_dir } => {
            let vs = VaultStore::load(&vault)?;
            let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
            let stats = sync_project_to_global_vault(&vs, &gdir)?;
            println!(
                "GlobalSync Complete -> {} | added={} updated={} total_global_atoms={}",
                gdir.display(),
                stats.added,
                stats.updated,
                stats.total_global_atoms
            );
        }
        Commands::GlobalSearch {
            query,
            global_dir,
            max_results,
            include_catalog,
        } => {
            let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
            let atoms = query_global_vault(&gdir, &query, max_results)?;
            println!("GlobalVault matches ({}) for '{}':", atoms.len(), query);
            for (i, a) in atoms.iter().enumerate() {
                let objs: Vec<String> = a
                    .detected_objects
                    .iter()
                    .take(4)
                    .map(|o| format!("{}({:.2})", o.label, o.score))
                    .collect();
                println!(
                    "  [{}] {} | {}..{}ms | {} | objs=[{}]",
                    i + 1,
                    a.atom_id,
                    a.start_ms,
                    a.end_ms,
                    a.source_id,
                    objs.join(", ")
                );
            }
            if include_catalog {
                let cat = query_offline_catalog(&gdir, &query, max_results)?;
                println!("OfflineCatalog matches ({}) for '{}':", cat.len(), query);
                for (i, c) in cat.iter().enumerate() {
                    println!(
                        "  [{}] [{}] {} | {}s..{}s | {}",
                        i + 1,
                        c.source_kind,
                        c.title,
                        c.start_s,
                        c.end_s,
                        c.media_url
                    );
                }
            }
        }
        Commands::CatalogImport {
            input,
            kind,
            global_dir,
        } => {
            let gdir = global_dir.unwrap_or_else(default_global_vault_dir);
            let n = import_offline_catalog(&input, &kind, &gdir)?;
            println!(
                "CatalogImport Complete -> imported {} entries ({}) from {} into {}",
                n,
                kind,
                input.display(),
                gdir.display()
            );
        }
    }
    Ok(())
}

fn escape_ffmpeg_drawtext(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '%' => out.push_str("\\%"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn resolve_existing_file(raw: &str, base_dirs: &[&Path]) -> Option<PathBuf> {
    if raw.trim().is_empty() {
        return None;
    }
    let p = Path::new(raw);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    for dir in base_dirs {
        let candidate = dir.join(raw);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_preview_render(
    solved_path: &Path,
    vault_path: &Path,
    out_path: &Path,
    gfx_plan_path: Option<&Path>,
    fps: u32,
    height: u32,
    no_hud: bool,
    max_seconds: Option<f64>,
) -> Result<()> {
    let tl = SolvedTimeline::load(solved_path)?;
    let vs = VaultStore::load(vault_path)?;
    let gp_opt = gfx_plan_path
        .map(|p| MotionGfxPlan::load(p))
        .transpose()?;

    let solved_dir = solved_path.parent().unwrap_or(Path::new("."));
    let vault_dir = vault_path.parent().unwrap_or(Path::new("."));
    let gfx_dir = gfx_plan_path.and_then(|p| p.parent()).unwrap_or(solved_dir);
    let base_dirs = [solved_dir, vault_dir, gfx_dir, Path::new(".")];

    let h = height.max(240).next_multiple_of(2);
    let w = ((h * 16) / 9).next_multiple_of(2);
    let use_fps = fps.clamp(6, 60);

    let atom_map: HashMap<&str, &MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut gfx_by_beat: HashMap<usize, PathBuf> = HashMap::new();
    if let Some(gp) = gp_opt.as_ref() {
        for sp in &gp.split_screens {
            if let Some(p) = resolve_existing_file(&sp.rendered_path, &base_dirs) {
                gfx_by_beat.entry(sp.beat_id).or_insert(p);
            }
        }
        for nc in &gp.newspaper_cards {
            if let Some(p) = resolve_existing_file(&nc.rendered_path, &base_dirs) {
                gfx_by_beat.entry(nc.beat_id).or_insert(p);
            }
        }
        for ho in &gp.html_overlays {
            if !ho.transparent {
                if let Some(p) = resolve_existing_file(&ho.rendered_path, &base_dirs) {
                    gfx_by_beat.insert(ho.beat_id, p);
                }
            }
        }
    }

    let font_arg = if Path::new("C:/Windows/Fonts/consola.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/consola.ttf':"
    } else if Path::new("C:/Windows/Fonts/arial.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/arial.ttf':"
    } else {
        ""
    };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seg_dir = std::env::temp_dir().join(format!(
        "cinecore_preview_segs_{}_{}",
        std::process::id(),
        stamp
    ));
    std::fs::create_dir_all(&seg_dir)?;

    let max_ms_limit = max_seconds.map(|s| (s.max(0.5) * 1000.0).round() as u64);
    let mut seg_paths: Vec<PathBuf> = Vec::new();
    let mut used_nvenc = true;
    let mut rendered_beats = 0usize;

    for (idx, sn) in tl.nodes.iter().enumerate() {
        let n = &sn.node;
        if let Some(limit) = max_ms_limit {
            if n.start_ms >= limit {
                break;
            }
        }
        let mut dur_ms = n.duration_ms().max(300);
        if let Some(limit) = max_ms_limit {
            dur_ms = dur_ms.min(limit.saturating_sub(n.start_ms)).max(250);
        }
        let dur_s = dur_ms as f64 / 1000.0;

        let chosen_atom = sn
            .chosen_atom_id
            .as_deref()
            .and_then(|aid| atom_map.get(aid).copied());
        let gfx_override = gfx_by_beat.get(&n.id).cloned();

        let (src_path_opt, is_photo, src_start_ms) = if let Some(gp) = gfx_override {
            let ext = gp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let photo_ext = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp");
            (Some(gp), photo_ext, 0u64)
        } else if let Some(atom) = chosen_atom {
            let resolved = resolve_existing_file(&atom.uri, &base_dirs);
            let photo = atom.is_photo()
                || resolved
                    .as_ref()
                    .and_then(|p| p.extension())
                    .and_then(|e| e.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp"))
                    .unwrap_or(false);
            (resolved, photo, atom.start_ms)
        } else {
            (None, false, 0u64)
        };

        let mut vf = format!(
            "scale=w={w}:h={h}:force_original_aspect_ratio=decrease,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,fps={use_fps},format=yuv420p"
        );
        if !no_hud {
            let aid_short = sn.chosen_atom_id.as_deref().unwrap_or("none");
            let aid_trim: String = aid_short.chars().take(28).collect();
            let hud_label = escape_ffmpeg_drawtext(&format!(
                "B{:03} | {:?} | {} | {:.1}s",
                n.id, n.tier, aid_trim, dur_s
            ));
            vf.push_str(&format!(
                ",drawtext={font_arg}text='{hud_label}':x=14:y=14:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.68:boxborderw=5"
            ));
        }

        let seg_out = seg_dir.join(format!("seg_{idx:04}.mp4"));
        let encode_seg = |codec: &str| -> Result<()> {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
            match &src_path_opt {
                Some(p) if is_photo => {
                    cmd.args(["-loop", "1", "-t"])
                        .arg(format!("{dur_s:.3}"))
                        .arg("-i")
                        .arg(p);
                }
                Some(p) => {
                    let ss_s = src_start_ms as f64 / 1000.0;
                    cmd.args(["-ss"])
                        .arg(format!("{ss_s:.3}"))
                        .args(["-t"])
                        .arg(format!("{dur_s:.3}"))
                        .arg("-i")
                        .arg(p);
                }
                None => {
                    cmd.args(["-f", "lavfi", "-i"])
                        .arg(format!("color=c=0x10141c:s={w}x{h}:r={use_fps}:d={dur_s:.3}"));
                }
            }
            cmd.args(["-t"])
                .arg(format!("{dur_s:.3}"))
                .args(["-vf", &vf, "-an", "-c:v", codec]);
            if codec == "h264_nvenc" {
                cmd.args(["-preset", "p4", "-cq", "28"]);
            } else {
                cmd.args(["-preset", "veryfast", "-crf", "26"]);
            }
            cmd.arg(&seg_out);
            let st = cmd.output()?;
            if !st.status.success() {
                bail!(
                    "{codec} failed for beat {}: {}",
                    n.id,
                    String::from_utf8_lossy(&st.stderr).trim()
                );
            }
            Ok(())
        };

        if used_nvenc {
            if encode_seg("h264_nvenc").is_err() {
                used_nvenc = false;
                encode_seg("libx264")?;
            }
        } else {
            encode_seg("libx264")?;
        }
        seg_paths.push(seg_out);
        rendered_beats += 1;
    }

    if seg_paths.is_empty() {
        let _ = std::fs::remove_dir_all(&seg_dir);
        bail!("PreviewRender found 0 segments to render");
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let concat_list = seg_dir.join("concat.txt");
    let mut concat_body = String::new();
    for p in &seg_paths {
        let norm = p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
        concat_body.push_str(&format!("file '{norm}'\n"));
    }
    std::fs::write(&concat_list, concat_body)?;

    let voice_opt = resolve_existing_file(&tl.voice_path, &base_dirs);
    let bgm_opt = resolve_existing_file(&tl.bgm_path, &base_dirs);

    let mut mux = Command::new("ffmpeg");
    mux.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i"])
        .arg(&concat_list);
    match (voice_opt.as_ref(), bgm_opt.as_ref()) {
        (Some(vp), Some(bp)) => {
            mux.arg("-i")
                .arg(vp)
                .arg("-i")
                .arg(bp)
                .args([
                    "-filter_complex",
                    "[1:a]aformat=sample_rates=48000:channel_layouts=stereo[v];\
                     [2:a]aformat=sample_rates=48000:channel_layouts=stereo,volume=0.16[b];\
                     [v][b]amix=inputs=2:duration=first:dropout_transition=2[aout]",
                    "-map",
                    "0:v",
                    "-map",
                    "[aout]",
                    "-c:v",
                    "copy",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "128k",
                    "-shortest",
                ]);
        }
        (Some(vp), None) => {
            mux.arg("-i").arg(vp).args([
                "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "128k",
                "-shortest",
            ]);
        }
        (None, Some(bp)) => {
            mux.arg("-i").arg(bp).args([
                "-filter_complex",
                "[1:a]volume=0.25[aout]",
                "-map",
                "0:v",
                "-map",
                "[aout]",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
            ]);
        }
        (None, None) => {
            mux.args(["-map", "0:v", "-c:v", "copy"]);
        }
    }
    mux.arg(out_path);
    let mux_out = mux.output()?;
    let _ = std::fs::remove_dir_all(&seg_dir);
    if !mux_out.status.success() {
        bail!(
            "PreviewRender final mux failed: {}",
            String::from_utf8_lossy(&mux_out.stderr).trim()
        );
    }

    let bytes = std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "PreviewRender Complete -> {} | beats={} | {}x{}@{}fps | encoder={} | size={:.2} MB | voice={} | bgm={}",
        out_path.display(),
        rendered_beats,
        w,
        h,
        use_fps,
        if used_nvenc { "h264_nvenc" } else { "libx264" },
        bytes as f64 / (1024.0 * 1024.0),
        voice_opt.is_some(),
        bgm_opt.is_some(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{BeatTier, MediaAtom, MediaMode, Mood, ShotSize, StoryNode};

    fn dummy_atom(id: &str, size: ShotSize, lip_flap: bool, sim_vec: Vec<f32>, motion: f32) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(), source_id: format!("src_{id}"), source_title: id.into(),
            uri: "dummy.mp4".into(), kind: "video".into(), phase: "then".into(),
            start_ms: 0, end_ms: 4000, width: 1920, height: 1080, luma: 0.45,
            motion_energy: motion, shot_size: size, has_lip_flap: lip_flap,
            transcript: "".into(), action_caption: "".into(), phash: format!("{:016x}", id.len() as u64 + 100),
            clean: true, tags: vec![], embedding: sim_vec, thumb_path: "".into(),
            crop_zoom: 1.0, has_corner_bug: false, letterbox_ratio: 0.0,
            scene_id: "".into(), characters: vec![], dense_labels: vec![], virtual_url: None, scene_card: None,
            ..Default::default()
        }
    }

    fn mk_story_node(
        id: usize, start_ms: u64, end_ms: u64, narration: &str, visual_cue: &str,
        tier: BeatTier, media_mode: MediaMode, mood: Mood,
    ) -> StoryNode {
        StoryNode {
            id, start_ms, end_ms, narration: narration.into(), visual_cue: visual_cue.into(),
            tier, media_mode, mood, section_number: None, section_title: "".into(),
            is_hook: false, is_title_card: false, is_section_start: false,
            lower_third_label: "".into(), required_source_id: None,
            required_scope: None, required_phase: None, quote_keywords: vec![],
            required_scene_id: None, preferred_scene_ids: vec![],
            required_characters: vec![], dense_2fps_action: false, narrative_arc: None, ..Default::default()
        }
    }

    #[test]
    fn test_beam_avoids_lip_flap_on_broll_and_picks_speech_on_quote() {
        let mut a1 = dummy_atom("talker", ShotSize::CU, true, vec![1.0, 0.0], 0.05);
        a1.phash = "0000000000000001".into();
        let mut a2 = dummy_atom("silent_broll", ShotSize::MS, false, vec![0.95, 0.1], 0.05);
        a2.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "test".into(), model_id: "test".into(), atoms: vec![a1, a2], ..Default::default() };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                mk_story_node(1, 0, 3000, "Narrator line", "quiet room", BeatTier::Broll, MediaMode::Film, Mood::Reflective),
                mk_story_node(2, 3000, 6000, "Movie quote", "actor talking", BeatTier::Quote, MediaMode::Film, Mood::Neutral),
            ],
            ..Default::default()
        };
        let spec = CartridgeSpec {
            name: "docu".into(), description: "".into(), min_width: 640, min_clip_ms: 1800,
            max_clip_ms: 4500, hero_max_clip_ms: 6000, forbid_lip_flap_on_broll: true,
            chronological_weight: 0.0, semantic_weight: 20.0, transcript_weight: 1.0,
            motion_match_weight: 3.0, shot_variety_penalty: 2.5, luma_jump_penalty: 2.0,
            same_source_penalty: 2.0, dissolve_on_section: true, dissolve_on_photo_shift: true,
            dissolve_all: false, dissolve_ms: 400, show_section_titles: true,
            show_lower_thirds: true, grain_opacity: 0.2, vignette_opacity: 0.8,
            bgm_volume: 0.14, quote_volume: 0.9, watermark_opacity: 0.35,
            max_continuous_source_ms: 0, max_original_audio_ms: 0, enable_macro_pacing: false,
        };
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("silent_broll"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("talker"));
    }

    #[test]
    fn test_hero_strict_source_and_zero_repeat() {
        let mut a1 = dummy_atom("a1", ShotSize::WS, false, vec![1.0, 0.0], 0.05);
        a1.source_id = "exact_hero_src".into();
        a1.phash = "0000000000000000".into();
        let mut a2 = dummy_atom("a2", ShotSize::MS, false, vec![1.0, 0.0], 0.05);
        a2.source_id = "other_src".into();
        a2.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "test".into(), model_id: "test".into(), atoms: vec![a1, a2], ..Default::default() };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    required_source_id: Some("exact_hero_src".into()),
                    ..mk_story_node(1, 0, 3500, "Hero", "hero", BeatTier::Hero, MediaMode::Film, Mood::Nostalgic)
                },
                mk_story_node(2, 3500, 7000, "Broll", "broll", BeatTier::Broll, MediaMode::Film, Mood::Neutral),
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let solved = solve_sequence(&bp, &vault, &spec, None, 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("a1"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("a2"));
    }

    #[test]
    fn test_srt_blueprint_compiler_sections_now_quotes_and_zero_gaps() {
        let tmp = std::env::temp_dir().join("cinecore_test_srt_1.srt");
        std::fs::write(&tmp, "\
1
00:00:00,200 --> 00:00:03,000
In 1990 this classic holiday film surprised everyone.

2
00:00:03,400 --> 00:00:07,000
Number 1. The Battle Plan was improvised quickly.

3
00:00:07,500 --> 00:00:11,000
He screamed in shock after slapping on aftershave.

4
00:00:11,500 --> 00:00:15,500
Today in 2026 Macaulay Culkin still celebrates at his reunion.
").unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"top15_docu\"\n").unwrap();
        let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(bp.nodes.len(), 4);
        assert_eq!(bp.nodes[0].start_ms, 0);
        for w in bp.nodes.windows(2) {
            assert_eq!(w[0].end_ms, w[1].start_ms, "0ms gap invariant violated");
        }
        assert!(bp.nodes[1].is_section_start);
        assert_eq!(bp.nodes[1].section_number, Some(1));
        assert_eq!(bp.nodes[2].tier, BeatTier::Quote);
        assert_eq!(bp.nodes[3].media_mode, MediaMode::Photo);
        assert_eq!(bp.nodes[3].tier, BeatTier::Hero);
    }

    #[test]
    fn test_blueprint_inline_visual_tag_parsing() {
        let tmp = std::env::temp_dir().join("cinecore_test_srt_2.srt");
        std::fs::write(&tmp, "\
1
00:00:00,000 --> 00:00:04,000
Behind every hit stands grit. [VISUAL: Snowy brick house glowing at night] [HERO: src_house]
").unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"tstudio\"\n").unwrap();
        let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(bp.nodes[0].narration, "Behind every hit stands grit.");
        assert_eq!(bp.nodes[0].visual_cue, "Snowy brick house glowing at night");
        assert_eq!(bp.nodes[0].required_source_id.as_deref(), Some("src_house"));
        assert_eq!(bp.nodes[0].tier, BeatTier::Hero);
    }

    #[test]
    fn test_solver_penalizes_corner_bug_tiebreaker() {
        let mut dirty = dummy_atom("dirty_logo", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        dirty.has_corner_bug = true;
        dirty.crop_zoom = 1.12;
        dirty.phash = "0000000000000001".into();

        let mut clean = dummy_atom("clean_frame", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        clean.has_corner_bug = false;
        clean.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![dirty, clean], ..Default::default() };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![mk_story_node(1, 0, 3000, "Scene", "Scene", BeatTier::Broll, MediaMode::Film, Mood::Neutral)],
            ..Default::default()
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let embs = vec![vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("clean_frame"));
    }

    #[test]
    fn test_export_applies_ken_burns_crop_zoom_and_quote_bgm_ducking() {
        let base = std::env::temp_dir().join("cinecore_export_test_unit");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let dummy_img = base.join("pic.jpg");
        let dummy_bgm = base.join("bgm.wav");
        // Write 1x1 JPEG-like header & simple WAV via existing test files isn't even needed if probe falls back,
        // wait validate_solved_timeline checks is_file(), so let's generate real tiny image & wav via ffmpeg
        let st1 = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=320x180:d=1", "-frames:v", "1"])
            .arg(&dummy_img).status().unwrap();
        assert!(st1.success());
        let st2 = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=44100:cl=mono:d=6", "-c:a", "pcm_s16le"])
            .arg(&dummy_bgm).status().unwrap();
        assert!(st2.success());

        let mut a_vid = dummy_atom("vid_bug", ShotSize::WS, true, vec![1.0, 0.0], 0.02);
        a_vid.uri = dummy_img.to_string_lossy().to_string(); // valid file on disk for probe
        a_vid.kind = "video".into();
        a_vid.crop_zoom = 1.18;

        let mut a_pho = dummy_atom("pho_now", ShotSize::CU, false, vec![1.0, 0.0], 0.0);
        a_pho.uri = dummy_img.to_string_lossy().to_string();
        a_pho.kind = "photo".into();
        a_pho.phase = "now".into();
        a_pho.phash = "1234567890abcdef".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![a_vid, a_pho], ..Default::default() };
        let tl = SolvedTimeline {
            project_name: "TestProj".into(),
            video_title: "Test".into(),
            cartridge_name: "tstudio_tribute".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: dummy_bgm.to_string_lossy().to_string(),
            watermark_label: "CC".into(),
            nodes: vec![
                cinecore_ir::SolvedNode {
                    node: mk_story_node(1, 0, 2500, "Quote!", "", BeatTier::Quote, MediaMode::Film, Mood::Neutral),
                    chosen_atom_id: Some("vid_bug".into()),
                    top_candidates: vec![],
                    ..Default::default()
                },
                cinecore_ir::SolvedNode {
                    node: mk_story_node(2, 2500, 5000, "Today look.", "", BeatTier::Hero, MediaMode::Photo, Mood::Reflective),
                    chosen_atom_id: Some("pho_now".into()),
                    top_candidates: vec![],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = toml::from_str("name = \"tstudio_tribute\"\nbgm_volume = 0.20\n").unwrap();
        let drafts_root = base.join("drafts");
        let ov_dir = base.join("overlays");
        let res = export_capcut_v9(&tl, &vault, &spec, &ov_dir, Some(&drafts_root), Some("UnitDraft"), false, true).unwrap();

        let dc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        let v1_segs = tracks[0]["segments"].as_array().unwrap();
        assert!((v1_segs[0]["clip"]["scale"]["x"].as_f64().unwrap() - 1.18).abs() < 0.01);
        assert_eq!(v1_segs[1]["common_keyframes"].as_array().unwrap().len(), 4);

        let a2_segs = tracks[7]["segments"].as_array().unwrap();
        assert_eq!(a2_segs.len(), 2);
        assert!(a2_segs[0]["volume"].as_f64().unwrap() < a2_segs[1]["volume"].as_f64().unwrap());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_adaptive_max_shots_for_full_movie_vs_short_clip() {
        use cinecore_vault::adaptive_max_shots;
        assert_eq!(adaptive_max_shots(120_000, 0), 48);
        assert_eq!(adaptive_max_shots(900_000, 0), 320);
        assert_eq!(adaptive_max_shots(5_400_000, 0), 1500);
        assert_eq!(adaptive_max_shots(5_400_000, 50), 50);
    }

    #[test]
    fn test_apply_director_lock_marks_rejected_unclean_and_updates_pick() {
        let mut a1 = dummy_atom("old_bad", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        a1.clean = true;
        let a2 = dummy_atom("good_pick", ShotSize::MS, false, vec![1.0, 0.0], 0.02);
        let mut vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![a1, a2], ..Default::default() };
        let mut tl = SolvedTimeline {
            project_name: "LockTest".into(),
            video_title: "LockTest".into(),
            cartridge_name: "top15_docu".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: "".into(),
            watermark_label: "CC".into(),
            nodes: vec![cinecore_ir::SolvedNode {
                node: mk_story_node(8, 0, 3000, "Kevin eats ice cream", "Boy eating big ice cream", BeatTier::Broll, MediaMode::Film, Mood::Nostalgic),
                chosen_atom_id: Some("old_bad".into()),
                top_candidates: vec![],
                ..Default::default()
            }],
            ..Default::default()
        };
        let lock_json = serde_json::json!({
            "picks": { "8": "good_pick" },
            "reject_atoms": ["old_bad"],
            "missing_notes": { "8": "Need 1990 ice cream scene" }
        });
        let (picked, rejected, notes) = apply_director_lock_impl(&mut tl, &mut vault, &lock_json).unwrap();
        assert_eq!(picked, 1);
        assert_eq!(rejected, 1);
        assert!(!vault.atoms[0].clean);
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("good_pick"));
        let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
        assert_eq!(weak_cnt, 1);
        assert!(md.contains("Need 1990 ice cream scene"));
    }

    #[test]
    fn test_scope_isolation_prevents_cross_actor_leak() {
        let mut wrong_star = dummy_atom("culkin_high_sim", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        wrong_star.tags = vec!["char_35".into()];
        wrong_star.phash = "0000000000000001".into();

        let mut right_star = dummy_atom("mara_then_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
        right_star.tags = vec!["char_34".into()];
        right_star.phase = "then".into();
        right_star.phash = "1111111111111111".into();

        let mut right_now = dummy_atom("mara_now_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
        right_now.tags = vec!["char_34".into()];
        right_now.phase = "now".into();
        right_now.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![wrong_star, right_star, right_now], ..Default::default() };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    section_number: Some(34), section_title: "Mara Wilson".into(), is_section_start: true,
                    required_scope: Some("char_34".into()), required_phase: Some("then".into()),
                    ..mk_story_node(1, 0, 3000, "Mara in Matilda 1996", "Matilda", BeatTier::Broll, MediaMode::Film, Mood::Nostalgic)
                },
                StoryNode {
                    section_number: Some(34), section_title: "Mara Wilson".into(),
                    required_scope: Some("char_34".into()), required_phase: Some("now".into()),
                    ..mk_story_node(2, 3000, 6000, "In 2026 Mara narrates books", "Mara 2026", BeatTier::Broll, MediaMode::Film, Mood::Reflective)
                },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("mara_then_clip"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("mara_now_clip"));
    }

    #[test]
    fn test_init_and_audit_verbs_produce_blueprint_and_rough_cut_reel() {
        let base = std::env::temp_dir().join("cinecore_5_verbs_unit");
        let _ = std::fs::remove_dir_all(&base);
        let proj = base.join("demo_proj");
        let pdir = if Path::new("plugins").is_dir() {
            Path::new("plugins")
        } else {
            Path::new("../../plugins")
        };
        let bp_path = run_init_verb(
            &proj,
            "Flying Cow",
            "Why Did This Cow Fly?",
            "top15_docu",
            pdir,
            None,
            "",
            "",
        )
        .unwrap();
        assert!(bp_path.is_file());
        assert!(proj.join("sources.json").is_file());
        assert!(proj.join("gfx").is_dir());

        let img = base.join("frame.jpg");
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:d=1", "-frames:v", "1"])
            .arg(&img)
            .status()
            .unwrap()
            .success());

        let mut a1 = dummy_atom("a_hero", ShotSize::WS, false, vec![1.0, 0.0], 0.04);
        a1.uri = img.to_string_lossy().to_string();
        a1.thumb_path = img.to_string_lossy().to_string();
        let vs = VaultStore {
            topic: "t".into(),
            model_id: "t".into(),
            atoms: vec![a1],
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "Demo5".into(),
            video_title: "Demo5".into(),
            cartridge_name: "top15_docu".into(),
            nodes: vec![cinecore_ir::SolvedNode {
                node: mk_story_node(1, 0, 3500, "Look at this.", "Cow flying", BeatTier::Hero, MediaMode::Film, Mood::Curious),
                chosen_atom_id: Some("a_hero".into()),
                top_candidates: vec![],
                ..Default::default()
            }],
            ..Default::default()
        };
        let solved_p = proj.join("solved.json");
        let vault_p = proj.join("vault").join("vault.json");
        tl.save(&solved_p).unwrap();
        vs.save(&vault_p).unwrap();

        let (rep, reel) = run_audit_verb(
            &solved_p,
            &vault_p,
            "top15_docu",
            pdir,
            &proj.join("audit"),
            None,
            None,
            8.5,
        )
        .unwrap();
        assert_eq!(rep.total_beats, 1);
        assert!(reel.is_file());
        assert!(std::fs::metadata(&reel).unwrap().len() > 2_000);
        assert!(proj.join("audit").join("audit_report.json").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_refill_collects_flagged_non_gfx_beats_and_renders_report() {
        let mut weak_route = mk_story_node(
            1,
            0,
            3000,
            "Từ Hà Nội vượt biên giới qua cửa khẩu Bavet",
            "Border crossing map",
            BeatTier::Broll,
            MediaMode::Film,
            Mood::Tense,
        );
        weak_route.channel = "footage".into();

        let mut gfx_beat = mk_story_node(
            2,
            3000,
            6000,
            "Số liệu 95% nạn nhân mất tích",
            "Stat bar graphic",
            BeatTier::Hero,
            MediaMode::Photo,
            Mood::Neutral,
        );
        gfx_beat.channel = "gfx".into();

        let mut strong_beat = mk_story_node(
            3,
            6000,
            9000,
            "Cuộc điều tra của cảnh sát công bố báo cáo mới",
            "Police press briefing",
            BeatTier::Broll,
            MediaMode::Film,
            Mood::Neutral,
        );
        strong_beat.channel = "footage".into();

        let mut missing_news = mk_story_node(
            4,
            9000,
            12000,
            "Tờ báo điều tra công bố cáo buộc tại tòa án",
            "Investigative report evidence",
            BeatTier::Hero,
            MediaMode::Photo,
            Mood::Tense,
        );
        missing_news.channel = "photo".into();

        let bp = DirectorBlueprint {
            project_name: "RefillTest".into(),
            video_title: "RefillTest".into(),
            nodes: vec![
                weak_route.clone(),
                gfx_beat.clone(),
                strong_beat.clone(),
                missing_news.clone(),
            ],
            ..Default::default()
        };

        let solved = SolvedTimeline {
            project_name: "RefillTest".into(),
            video_title: "RefillTest".into(),
            cartridge_name: "top15_docu".into(),
            nodes: vec![
                cinecore_ir::SolvedNode {
                    node: weak_route,
                    chosen_atom_id: Some("a1".into()),
                    top_candidates: vec![],
                    needs_refill: true,
                    refill_reason: "below_match_floor (SigLIP=0.052 < 0.085)".into(),
                    ..Default::default()
                },
                cinecore_ir::SolvedNode {
                    node: gfx_beat,
                    chosen_atom_id: None,
                    top_candidates: vec![],
                    needs_refill: true, // even if mistakenly set, channel=gfx must be skipped
                    refill_reason: "".into(),
                    ..Default::default()
                },
                cinecore_ir::SolvedNode {
                    node: strong_beat,
                    chosen_atom_id: Some("a3".into()),
                    top_candidates: vec![cinecore_ir::CandidatePick {
                        atom_id: "a3".into(),
                        score: 9.2,
                        reason: "SigLIP=0.210 | clean".into(),
                    }],
                    needs_refill: false,
                    refill_reason: "".into(),
                    ..Default::default()
                },
                cinecore_ir::SolvedNode {
                    node: missing_news,
                    chosen_atom_id: None,
                    top_candidates: vec![],
                    needs_refill: false, // chosen_atom_id=None still triggers refill
                    refill_reason: "".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let (focused_bp, items) = collect_refill_beats(&solved, &bp, 0.085);
        assert_eq!(focused_bp.nodes.len(), 2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].beat_id, 1);
        assert_eq!(items[0].suggested_gfx, "map_route");
        assert!((items[0].siglip - 0.052).abs() < 1e-4);
        assert_eq!(items[1].beat_id, 4);
        assert_eq!(items[1].suggested_gfx, "headline_card");

        let md = render_refill_report_md(
            solved.nodes.len(),
            &items,
            &["Bavet border crossing".into()],
            4,
            1,
        );
        assert!(md.contains("Total timeline beats: **4**"));
        assert!(md.contains("Newly ingested clean atoms: **4**"));
        assert!(md.contains("Fallback GFX: `map_route`"));
        assert!(md.contains("Fallback GFX: `headline_card`"));
    }

    #[test]
    fn test_tried_queries_log_escalates_refill_passes() {
        let mut node = mk_story_node(
            1,
            0,
            4000,
            "Sihanoukville compound",
            "Wide shot compound",
            BeatTier::Broll,
            MediaMode::Film,
            Mood::Tense,
        );
        node.search_queries = vec![
            "Sihanoukville cyber scam compound raid".into(),
            "dark barbed wire fence security camera".into(),
        ];
        let bp = DirectorBlueprint {
            project_name: "EscTest".into(),
            video_title: "EscTest".into(),
            nodes: vec![node],
            ..Default::default()
        };

        let tmp = std::env::temp_dir().join("cinecore_tried_queries_test.json");
        let _ = std::fs::remove_file(&tmp);

        let mut log = TriedQueriesLog::default();
        let pass1 = cinecore_hunter::plan_queries_from_blueprint_with_history(
            &bp,
            None,
            0.088,
            5,
            &log.tried_set(),
        );
        assert_eq!(pass1.len(), 1);
        assert_eq!(pass1[0].query, "Sihanoukville cyber scam compound raid");

        log.pass_count += 1;
        log.tried_queries.push(norm_query_key(&pass1[0].query));
        log.save(&tmp).unwrap();

        let reloaded = TriedQueriesLog::load_or_default(&tmp);
        assert_eq!(reloaded.pass_count, 1);
        let pass2 = cinecore_hunter::plan_queries_from_blueprint_with_history(
            &bp,
            None,
            0.088,
            5,
            &reloaded.tried_set(),
        );
        assert_eq!(pass2.len(), 1);
        assert_eq!(pass2[0].query, "dark barbed wire fence security camera");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_edit_pack_context_envelope_diversity_and_smart_skip() {
        let mut a_prev = dummy_atom("a_prev", ShotSize::WS, false, vec![0.1, 0.9], 0.05);
        a_prev.source_id = "film_nmb".into();
        a_prev.start_ms = 5_000;
        a_prev.end_ms = 9_000;
        a_prev.phash = "1111111111111111".into();
        a_prev.transcript = "Khách bước lên máy bay tại sân bay quốc tế".into();

        let mut a_cur = dummy_atom("a_cur", ShotSize::MS, false, vec![0.95, 0.05], 0.08);
        a_cur.source_id = "film_nmb".into();
        a_cur.start_ms = 10_000;
        a_cur.end_ms = 14_000;
        a_cur.phash = "2222222222222222".into();
        a_cur.transcript = "Tiếp viên phát thẻ nhập cảnh".into();

        let mut a_too_close = dummy_atom("a_close", ShotSize::CU, false, vec![0.94, 0.06], 0.07);
        a_too_close.source_id = "film_nmb".into();
        a_too_close.start_ms = 12_000; // within 6s of a_cur -> must be deduped!
        a_too_close.end_ms = 15_000;
        a_too_close.phash = "4444444444444444".into();

        let mut a_ctx = dummy_atom("a_ctx", ShotSize::WS, false, vec![0.0, 1.0], 0.04);
        a_ctx.source_id = "web_doc".into();
        a_ctx.phash = "ffffffffffffffff".into();
        a_ctx.source_title = "Cambodia Sihanoukville compound crackdown".into();
        a_ctx.action_caption = "police raid barbed wire compound border".into();

        let mut vs = VaultStore {
            topic: "scam".into(),
            model_id: "m".into(),
            atoms: vec![a_prev, a_cur, a_too_close, a_ctx],
            ..Default::default()
        };
        vs.video_digests.insert(
            "web_doc".into(),
            VideoDigest {
                source_id: "web_doc".into(),
                summary_transcript: "Cambodian police raided Sihanoukville scam compound.".into(),
                ..Default::default()
            },
        );

        let atom_map: HashMap<&str, &MediaAtom> =
            vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
        let mut by_source: HashMap<&str, Vec<&MediaAtom>> = HashMap::new();
        for a in &vs.atoms {
            by_source.entry(a.source_id.as_str()).or_default().push(a);
        }
        for l in by_source.values_mut() {
            l.sort_by_key(|a| a.start_ms);
        }

        // Check 3-layer SRT context envelope
        let (prev_srt, in_srt, _, _) =
            build_atom_context_envelope(atom_map["a_cur"], &by_source, &vs.video_digests);
        assert!(prev_srt.contains("sân bay quốc tế"));
        assert!(in_srt.contains("nhập cảnh"));

        // Check diversity dedup + context recall
        let mut node = mk_story_node(
            1,
            0,
            4000,
            "Cảnh sát Campuchia đột kích trại lừa đảo Sihanoukville",
            "Cambodian police raid Sihanoukville compound",
            BeatTier::Broll,
            MediaMode::Film,
            Mood::Tense,
        );
        let sn = SolvedNode {
            node: node.clone(),
            chosen_atom_id: Some("a_cur".into()),
            top_candidates: vec![
                cinecore_ir::CandidatePick {
                    atom_id: "a_cur".into(),
                    score: 30.0,
                    reason: "SigLIP=0.200 | MS".into(),
                },
                cinecore_ir::CandidatePick {
                    atom_id: "a_close".into(),
                    score: 29.0,
                    reason: "SigLIP=0.195 | CU".into(),
                },
            ],
            ..Default::default()
        };
        let cands = collect_diverse_candidates_for_beat(&sn, &vs, &by_source, &atom_map, 3);
        assert!(cands.iter().any(|c| c.atom_id == "a_cur"));
        assert!(!cands.iter().any(|c| c.atom_id == "a_close"));
        assert!(cands.iter().any(|c| c.atom_id == "a_ctx" && c.recall_source == "context"));

        // Check Smart Skip rules
        let mut sn_strong_broll = sn.clone();
        sn_strong_broll.top_candidates[1].reason = "SigLIP=0.140 | CU".into();
        assert!(should_auto_accept_beat(&sn_strong_broll, true, 0.175));
        assert!(!should_auto_accept_beat(&sn_strong_broll, false, 0.175));

        node.tier = BeatTier::Hero;
        let sn_hero = SolvedNode {
            node,
            ..sn_strong_broll.clone()
        };
        assert!(!should_auto_accept_beat(&sn_hero, true, 0.175));
    }
}

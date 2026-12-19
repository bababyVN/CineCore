#![recursion_limit = "256"]

use anyhow::{bail, Result};
use cinecore_audio::{
    arrange_four_stem_bgm, build_sound_design_plan, carve_bgm_dynamic_eq,
    VoicePlan, ensure_foley_pack, ensure_sfx_pack, extract_room_tone_wav,
    separate_quote_vocal_stem, SfxKind, SoundDesignPlan,
};
use cinecore_gfx::{
    detect_image_focal_point, make_punch_in_keyframes, make_smart_ken_burns_keyframes,
    render_html_to_video, render_template_html, resolve_theme_name, HtmlRenderOptions,
    MotionGfxPlan, PunchInCue,
};
use cinecore_ir::{BeatTier, CartridgeSpec, MediaAtom, SolvedTimeline, SpeedProfile, VaultStore};
use cinecore_vault::{probe_media, python_gpu_exe, worker_script_path};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

mod tracks_video;
use tracks_video::*;
mod tracks_audio;
use tracks_audio::*;
mod tracks_text;
use tracks_text::*;
mod speed_ramps;
use speed_ramps::*;
mod capcut_meta;
use capcut_meta::*;
mod sam2_compositor;
use sam2_compositor::*;
mod tracks_pro_overlays;
use tracks_pro_overlays::{build_v6_caption_segments, render_node_pro_overlays, resolve_canvas_aspect};
pub mod xml_export;
pub use xml_export::{export_fcp7_xml, export_otio_json};

const MS_TO_US: u64 = 1000;

fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn new_uuid_upper() -> String {
    Uuid::new_v4().to_string().to_uppercase()
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

pub fn default_capcut_drafts_dir() -> PathBuf {
    let local = env::var("LOCALAPPDATA").unwrap_or_else(|_| {
        format!(
            "{}\\AppData\\Local",
            env::var("USERPROFILE").unwrap_or_default()
        )
    });
    PathBuf::from(local)
        .join("CapCut")
        .join("User Data")
        .join("Projects")
        .join("com.lveditor.draft")
}

#[derive(Debug, Clone)]
pub struct AuditReport {
    pub total_nodes: usize,
    pub total_duration_ms: u64,
    pub missing_assets: usize,
    pub repeated_atoms: usize,
    pub timeline_gaps_ms: u64,
    pub hero_mismatches: usize,
}

pub fn validate_solved_timeline(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    strict: bool,
) -> Result<AuditReport> {
    if tl.nodes.is_empty() {
        bail!("Validation failed: SolvedTimeline has 0 nodes.");
    }
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();

    let mut seen_atoms: HashSet<String> = HashSet::new();
    let mut repeated_atoms = 0usize;
    let mut missing_assets = 0usize;
    let mut missing_files = Vec::new();
    let mut hero_mismatches = 0usize;
    let mut timeline_gaps_ms = 0u64;
    let mut prev_end = 0u64;

    for sn in &tl.nodes {
        let n = &sn.node;
        if n.end_ms <= n.start_ms {
            bail!(
                "Validation failed: Node {} has invalid timerange {}..{}",
                n.id,
                n.start_ms,
                n.end_ms
            );
        }
        if n.start_ms != prev_end {
            timeline_gaps_ms += n.start_ms.abs_diff(prev_end);
        }
        prev_end = n.end_ms;

        match &sn.chosen_atom_id {
            None => missing_assets += 1,
            Some(aid) => {
                if !seen_atoms.insert(aid.clone()) {
                    repeated_atoms += 1;
                }
                let Some(atom) = atom_map.get(aid.as_str()) else {
                    bail!(
                        "Validation failed: Node {} references unknown atom_id '{}'",
                        n.id,
                        aid
                    );
                };
                n.validate_direction()?;
                if n.pinned_atom_id.as_ref().is_some_and(|pin|pin!=aid) {
                    bail!("Validation failed: beat {} no longer matches its lock",n.id);
                }
                if !n.cast_matches(atom) || (!n.direction.is_empty() && !n.accepts_take(atom)) {
                    bail!("Validation failed: {} does not satisfy the direction for beat {}",aid,n.id);
                }
                if !n.direction.is_empty(){sn.playback(atom,None)?;}
                if !Path::new(&atom.uri).is_file() {
                    missing_files.push(format!("Node {}: {}", n.id, atom.uri));
                }
                if strict && n.tier == BeatTier::Quote {
                    let info = probe_media(Path::new(&atom.uri))?;
                    if !info.has_audio {
                        bail!("Quote beat {} has no audio stream in {}", n.id, atom.atom_id);
                    }
                    sn.playback(atom, Some(info.duration_ms * MS_TO_US))?;
                }
                if n.tier == BeatTier::Hero {
                    if let Some(req) = &n.required_source_id {
                        if &atom.source_id != req {
                            hero_mismatches += 1;
                        }
                    }
                }
            }
        }
    }

    if !missing_files.is_empty() {
        bail!(
            "Validation failed: {} missing asset file(s), first: {}",
            missing_files.len(),
            missing_files[0]
        );
    }
    if strict && missing_assets > 0 {
        bail!(
            "Validation failed: {} beat(s) have no chosen_atom_id (placeholders forbidden).",
            missing_assets
        );
    }
    if timeline_gaps_ms > 0 {
        bail!(
            "Validation failed: Timeline has {}ms gaps/overlaps between beats.",
            timeline_gaps_ms
        );
    }
    if repeated_atoms > 0 {
        bail!(
            "Validation failed: {} repeated atom(s) detected (zero-repeat invariant violated).",
            repeated_atoms
        );
    }
    if hero_mismatches > 0 {
        bail!(
            "Validation failed: {} HERO beat(s) violated required_source_id constraint.",
            hero_mismatches
        );
    }

    if strict && !tl.voice_path.trim().is_empty() {
        recording_plan(tl)?;
    }
    Ok(AuditReport {
        total_nodes: tl.nodes.len(),
        total_duration_ms: prev_end,
        missing_assets,
        repeated_atoms,
        timeline_gaps_ms,
        hero_mismatches,
    })
}

/// Probe the actual stream before creating any draft or accepting a review.
pub fn recording_plan(tl: &SolvedTimeline) -> Result<VoicePlan> {
    let vp = Path::new(&tl.voice_path);
    if !vp.is_file() {
        bail!("Missing narration file: {}", vp.display());
    }
    let p = probe_media(vp)?;
    if !p.has_audio {
        bail!("No narration audio stream in {}", vp.display());
    }
    VoicePlan::resolve(tl, p.duration_ms)
}

pub fn ensure_default_overlays(
    pack_dir: &Path,
    watermark_label: &str,
) -> Result<HashMap<&'static str, PathBuf>> {
    fs::create_dir_all(pack_dir)?;

    let vignette = pack_dir.join("vignette_1080p.png");
    if !vignette.is_file() {
        let status = Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=black:s=480x270:d=1",
                "-vf", "format=rgba,geq=r=0:g=0:b=0:a='min(200,190*pow(max(0,(hypot((X-W/2)/(W/2),(Y-H/2)/(H/2))/1.414-0.42)/0.58),2.0))',scale=1920:1080:flags=bicubic",
                "-frames:v", "1",
            ])
            .arg(&vignette)
            .status()?;
        if !status.success() {
            bail!("ffmpeg failed generating vignette PNG");
        }
    }

    let grain = pack_dir.join("film_scratch_1080p.mp4");
    if !grain.is_file() {
        let status = Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=black:s=640x360:d=10:r=24",
                "-vf", "noise=alls=14:allf=t+u,eq=contrast=1.6:brightness=-0.06,scale=1920:1080:flags=bilinear,format=yuv420p",
                "-c:v", "libx264", "-preset", "ultrafast", "-crf", "26",
            ])
            .arg(&grain)
            .status()?;
        if !status.success() {
            bail!("ffmpeg failed generating film grain MP4");
        }
    }

    let watermark = pack_dir.join("watermark.png");
    if !watermark.is_file() {
        let safe_label = watermark_label.replace('\'', "").replace(':', " ");
        let draw = format!("format=rgba,drawtext=text='{safe_label}':fontcolor=white@0.28:fontsize=28:x=W-tw-36:y=32");
        let status = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black@0.0:s=1920x1080:d=1,format=rgba",
                "-vf",
                &draw,
                "-frames:v",
                "1",
            ])
            .arg(&watermark)
            .status()?;
        if !status.success() {
            Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black@0.0:s=1920x1080:d=1,format=rgba",
                    "-frames:v",
                    "1",
                ])
                .arg(&watermark)
                .status()?;
        }
    }

    let mut map = HashMap::new();
    map.insert("vignette", vignette);
    map.insert("grain", grain);
    map.insert("watermark", watermark);
    Ok(map)
}

#[derive(Debug, Clone)]
pub struct CapCutExportResult {
    pub draft_dir: PathBuf,
    pub timeline_id: String,
    pub total_duration_ms: u64,
    pub v1_segments: usize,
    pub transitions: usize,
    pub sfx_cues: usize,
    pub music_drops: usize,
    pub gfx_overlays: usize,
    pub kinetic_callouts: usize,
    pub punch_ins: usize,
}

fn stable_hash_str(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn compute_v1_segment_volume(tier: BeatTier, is_photo: bool, cartridge: &CartridgeSpec) -> f64 {
    if tier == BeatTier::Quote && !is_photo {
        cartridge.quote_volume
    } else {
        0.0
    }
}

pub fn export_capcut_v9(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
) -> Result<CapCutExportResult> {
    export_capcut_v9_with_audio(
        tl,
        vault,
        cartridge,
        overlays_dir,
        drafts_root,
        draft_name,
        register_in_root,
        strict,
        None,
    )
}

pub fn export_capcut_v9_with_audio(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
) -> Result<CapCutExportResult> {
    export_capcut_v9_full(
        tl,
        vault,
        cartridge,
        overlays_dir,
        drafts_root,
        draft_name,
        register_in_root,
        strict,
        sound_plan,
        None,
    )
}

pub fn export_capcut_v9_full(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
) -> Result<CapCutExportResult> {
    let env_stems = env::var("CINECORE_QUOTE_STEMS")
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    export_capcut_v9_full_opts(
        tl,
        vault,
        cartridge,
        overlays_dir,
        drafts_root,
        draft_name,
        register_in_root,
        strict,
        sound_plan,
        gfx_plan,
        env_stems,
    )
}

pub fn export_capcut_v9_full_opts(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
    separate_quote_stems: bool,
) -> Result<CapCutExportResult> {
    let env_master = env::var("CINECORE_MASTER_AUDIO")
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    export_capcut_v9_full_with_master(
        tl,
        vault,
        cartridge,
        overlays_dir,
        drafts_root,
        draft_name,
        register_in_root,
        strict,
        sound_plan,
        gfx_plan,
        separate_quote_stems,
        env_master,
    )
}

#[derive(Debug, Clone, Default)]
pub struct CapCutExportOptions {
    pub separate_quote_stems: bool,
    pub master_audio: bool,
    pub studio_visuals: bool,
    pub max_studio_renders: usize,
    pub aspect_ratio: String,
    pub theme: String,
    pub pro_overlays: bool,
    pub kinetic_captions: bool,
    pub master_look: String,
    pub arrange_bgm_stems: bool,
}

pub fn export_capcut_v9_full_with_master(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
    separate_quote_stems: bool,
    master_audio: bool,
) -> Result<CapCutExportResult> {
    let env_studio = env::var("CINECORE_STUDIO_VISUALS")
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let opts = CapCutExportOptions {
        separate_quote_stems,
        master_audio,
        studio_visuals: env_studio,
        max_studio_renders: 12,
        ..Default::default()
    };
    export_capcut_v9_studio(
        tl,
        vault,
        cartridge,
        overlays_dir,
        drafts_root,
        draft_name,
        register_in_root,
        strict,
        sound_plan,
        gfx_plan,
        &opts,
    )
}

pub fn export_capcut_v9_studio(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
    opts: &CapCutExportOptions,
) -> Result<CapCutExportResult> {
    anyhow::ensure!(tl.studio.is_none(), "Studio timelines require studio-export with the current project");
    assemble(tl,vault,cartridge,overlays_dir,drafts_root,draft_name,register_in_root,strict,sound_plan,gfx_plan,opts,None)
}

pub mod studio;

fn assemble(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    overlays_dir: &Path,
    drafts_root: Option<&Path>,
    draft_name: Option<&str>,
    register_in_root: bool,
    strict: bool,
    sound_plan: Option<&SoundDesignPlan>,
    gfx_plan: Option<&MotionGfxPlan>,
    opts: &CapCutExportOptions,
    release: Option<&cinecore_studio::Release>,
) -> Result<CapCutExportResult> {
    let montage = tl.timeline_mode == cinecore_ir::TimelineMode::DialogueMontage;
    let separate_quote_stems = opts.separate_quote_stems || montage;
    let master_audio = opts.master_audio;
    let has_master_look = !opts.master_look.trim().is_empty() && !opts.master_look.eq_ignore_ascii_case("none");
    let studio_visuals = opts.studio_visuals || has_master_look;
    let canvas = resolve_canvas_aspect(&opts.aspect_ratio, &tl.aspect_ratio);
    let eff_theme = resolve_theme_name(&json!({ "theme": opts.theme }), Some(&cartridge.name));
    let look_profile = if has_master_look {
        opts.master_look.trim()
    } else {
        cartridge.name.as_str()
    };
    let max_studio_renders = opts.max_studio_renders;
    // Keep the editor timeline at 30 fps. For an explicit fast preview, sample
    // the motion of archival stills at 12 fps, independently of video sources.
    let studio_fps = if env::var("CINECORE_FAST_GFX").as_deref() == Ok("1") { 12 } else { 30 };
    let _audit = validate_solved_timeline(tl, vault, strict)?;
    if tl.premixed && (tl.voice_path.trim().is_empty() || tl.nodes.iter().any(|sn| sn.node.tier == BeatTier::Quote)) {
        anyhow::bail!("A premixed edit needs a full-length program recording without separate dialogue beats");
    }
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();
    let overlays = ensure_default_overlays(overlays_dir, &tl.watermark_label)?;
    let sfx_pack = if release.is_some() || tl.premixed {
        cinecore_audio::SfxPack { files: HashMap::new(), gains: HashMap::new() }
    } else { ensure_sfx_pack(&overlays_dir.join("sfx_pack"))? };
    let auto_plan;
    let empty_plan = SoundDesignPlan::default();
    let active_plan: &SoundDesignPlan = if release.is_some() || tl.premixed {
        &empty_plan
    } else { match sound_plan {
        Some(p) => p,
        None => {
            auto_plan = build_sound_design_plan(tl, vault, cartridge, None);
            &auto_plan
        }
    }};

    let root = drafts_root
        .map(PathBuf::from)
        .unwrap_or_else(default_capcut_drafts_dir);
    fs::create_dir_all(&root)?;
    let root = if root.is_absolute() { root } else { env::current_dir()?.join(root) };

    let (final_name, draft_dir) = reserve_draft(&root, draft_name.unwrap_or(&tl.project_name))?;

    let mut video_mats: Vec<Value> = Vec::new();
    let mut audio_mats: Vec<Value> = Vec::new();
    let mut text_mats: Vec<Value> = Vec::new();
    let mut transition_mats: Vec<Value> = Vec::new();
    let mut canvas_mats: Vec<Value> = Vec::new();
    let mut speed_mats: Vec<Value> = Vec::new();
    let mut scm_mats: Vec<Value> = Vec::new();
    let mut vocal_mats: Vec<Value> = Vec::new();
    let mut color_mats: Vec<Value> = Vec::new();
    let mut mat_cache: HashMap<String, (String, u64, u32, u32, bool)> = HashMap::new();

    let mut get_or_add_visual = |p: &Path,
                                 is_photo: bool|
     -> Result<(String, u64, u32, u32, bool)> {
        let key = p.to_string_lossy().to_string();
        if let Some(cached) = mat_cache.get(&key) {
            return Ok(cached.clone());
        }
        let info = probe_media(p).unwrap_or(cinecore_vault::MediaProbe {
            width: 1920,
            height: 1080,
            duration_ms: if is_photo { 10_800_000 } else { 5_000 },
            has_audio: false,
        });
        let dur_us = if is_photo {
            10_800_000_000
        } else {
            if info.duration_ms > 0 { info.duration_ms * MS_TO_US } else { 5_000_000 }
        };
        let mat = make_video_material(p, info.width, info.height, dur_us, is_photo, info.has_audio);
        let id = mat["id"].as_str().unwrap().to_string();
        video_mats.push(mat);
        let rec = (id, dur_us, info.width, info.height, is_photo);
        mat_cache.insert(key, rec.clone());
        Ok(rec)
    };

    let mut attach_visual_refs_profile = |blur: Option<f64>,
                                          profile: SpeedProfile,
                                          speed_override: Option<f64>|
     -> (Vec<String>, f64) {
        let (sp, eff_spd) = make_speed_with_profile(profile, speed_override);
        let cm = make_canvas(blur);
        let sc = make_scm();
        let mc = make_color();
        let vs = make_vocal();
        let refs = vec![
            sp["id"].as_str().unwrap().to_string(),
            cm["id"].as_str().unwrap().to_string(),
            sc["id"].as_str().unwrap().to_string(),
            mc["id"].as_str().unwrap().to_string(),
            vs["id"].as_str().unwrap().to_string(),
        ];
        speed_mats.push(sp);
        canvas_mats.push(cm);
        scm_mats.push(sc);
        color_mats.push(mc);
        vocal_mats.push(vs);
        (refs, eff_spd)
    };

    let workers_dir = worker_script_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(cinecore_ir::workers_dir);
    let py_exe = python_gpu_exe();
    let cm_script = workers_dir.join("color_match.py");
    let dp_script = workers_dir.join("depth_parallax.py");
    let sam2_script = workers_dir.join("sam2_track.py");
    let studio_dir = overlays_dir.join("studio_visuals");
    let sam2_dir = overlays_dir.join("sam2_tracks");
    let mut color_cache: HashMap<String, String> = HashMap::new();
    let mut studio_renders_used = 0usize;
    let mut pending_sam2_overlays: Vec<(u64, u64, String)> = Vec::new();
    let pro_overlays_dir = overlays_dir.join("pro_overlays");
    let mut pending_kinetic_captions: Vec<(u64, u64, String)> = Vec::new();
    let mut upgraded_l3_beats: HashSet<usize> = HashSet::new();

    let mut v1_segs: Vec<Value> = Vec::new();
    let mut v2_grain_segs: Vec<Value> = Vec::new();
    let mut v3_vig_segs: Vec<Value> = Vec::new();
    let mut v4_wm_segs: Vec<Value> = Vec::new();
    let mut v5_gfx_segs: Vec<Value> = Vec::new();
    let mut t1_segs: Vec<Value> = Vec::new();
    let mut t2_segs: Vec<Value> = Vec::new();
    let mut t3_kinetic_segs: Vec<Value> = Vec::new();
    let mut a1_segs: Vec<Value> = Vec::new();
    let mut a2_segs: Vec<Value> = Vec::new();
    let mut a3_segs: Vec<Value> = Vec::new();
    let mut a4_segs: Vec<Value> = Vec::new();
    let mut a5_segs: Vec<Value> = Vec::new();
    let mut pending_quote_stems: Vec<(u64, u64, PathBuf, f64)> = Vec::new();
    let quote_stems_dir = overlays_dir.join("quote_stems");

    let punch_by_beat: HashMap<usize, &PunchInCue> = gfx_plan
        .map(|gp| gp.punch_ins.iter().map(|p| (p.beat_id, p)).collect())
        .unwrap_or_default();

    let mut total_end_us = 0u64;
    let ordinary;
    let edits=if let Some(r)=release{&r.report().edits}
        else{ordinary=cinecore_ir::edit_decisions(tl,vault,cartridge);&ordinary};
    let mut photo_idx = 0usize;
    let mut applied_punch_ins = 0usize;
    let mut fitted_beats = Vec::new();

    for (sn,edit) in tl.nodes.iter().zip(edits) {
        let n = &sn.node;
        let start_us = n.start_ms * MS_TO_US;
        let dur_us = n.duration_ms() * MS_TO_US;
        total_end_us = total_end_us.max(start_us + dur_us);

        let Some(aid) = &sn.chosen_atom_id else {
            bail!("Node {} has no chosen_atom_id", n.id);
        };
        let atom = atom_map[aid.as_str()];
        let mut effective_uri = atom.uri.clone();
        let mut effective_is_photo = atom.is_photo();


        if studio_visuals
            && !n.channel.eq_ignore_ascii_case("gfx")
            && Path::new(&effective_uri).is_file()
        {
            let _ = fs::create_dir_all(&studio_dir);
            let meta = fs::metadata(&effective_uri)?;
            let h_key = stable_hash_str(&format!("v9:{}:{}:{:?}",effective_uri,meta.len(),meta.modified().ok()));
            if let Some(cm_cached) = color_cache.get(&effective_uri) {
                effective_uri = cm_cached.clone();
            } else if cm_script.is_file()
                && (effective_is_photo || probe_media(Path::new(&effective_uri)).is_ok_and(|m| (1..=60_000).contains(&m.duration_ms)))
            {
                let ext = if effective_is_photo { "png" } else { "mp4" };
                let cm_out = studio_dir.join(format!("cm_{}_{:016x}.{ext}", cartridge.name, h_key));
                if !cm_out.is_file() {
                    let mut cmd = Command::new(&py_exe);
                    if let Ok(hf) = env::var("HF_HOME") {
                        cmd.env("HF_HOME", hf);
                    } else {
                        cmd.env("HF_HOME", cinecore_ir::cache_root().join("hf"));
                    }
                    let _ = cmd
                        .arg(&cm_script)
                        .arg("--input")
                        .arg(&effective_uri)
                        .arg("--output")
                        .arg(&cm_out)
                        .args(["--look", look_profile])
                        .status();
                }
                if cm_out.is_file() {
                    let cm_s = cm_out.to_string_lossy().to_string();
                    color_cache.insert(effective_uri.clone(), cm_s.clone());
                    effective_uri = cm_s;
                }
            }

            if effective_is_photo && dur_us <= 30_000_000 && studio_renders_used < max_studio_renders {
                let probe_dim = probe_media(Path::new(&effective_uri)).ok();
                let aw = probe_dim.as_ref().map(|p| p.width).unwrap_or(atom.width);
                let ah = probe_dim.as_ref().map(|p| p.height).unwrap_or(atom.height);
                let p_aspect = if ah > 0 { aw as f64 / ah as f64 } else { 1.77 };
                let render_dur_s = (dur_us as f64 / 1_000_000.0).max(1.0);
                let h_render = stable_hash_str(&format!(
                    "v2:{h_key}:{effective_uri}:{}:{dur_us}:{studio_fps}:{}:{}:{}",
                    n.id, atom.source_title, atom.phase, cartridge.name
                ));
                if aw > 0 && ah > 0 && p_aspect < 1.45 {
                    let mp4_out =
                        studio_dir.join(format!("archival_b{:03}_{:016x}.mp4", n.id, h_render));
                    if !cinecore_gfx::complete_video(&mp4_out, render_dur_s, studio_fps) {
                        let style = if atom.phase == "then" {
                            "archival_crt"
                        } else {
                            "glass_pillarbox"
                        };
                        let data = json!({
                            "photo_path": effective_uri,
                            "title": atom.source_title,
                            "date": if atom.phase == "then" { "ARCHIVAL RECORD" } else { "EVIDENCE FILE" },
                            "source": cartridge.name,
                            "style": style,
                        });
                        if let Ok(html) = render_template_html("archival_frame", &data, false) {
                            let html_p = studio_dir
                                .join(format!("archival_b{:03}_{:016x}.html", n.id, h_render));
                            if fs::write(&html_p, html).is_ok() {
                                let _ = render_html_to_video(
                                    &html_p,
                                    &mp4_out,
                                    &HtmlRenderOptions {
                                        width: 1920,
                                        height: 1080,
                                        fps: studio_fps,
                                        duration_s: render_dur_s,
                                        transparent: false,
                                        word_events: Vec::new(),
                                    },
                                );
                            }
                        }
                    }
                    if cinecore_gfx::complete_video(&mp4_out, render_dur_s, studio_fps) {
                        effective_uri = mp4_out.to_string_lossy().to_string();
                        effective_is_photo = false;
                        studio_renders_used += 1;
                    }
                } else if dp_script.is_file() {
                    let depth_png = studio_dir.join(format!("depth_{:016x}.png", h_key));
                    if !depth_png.is_file() {
                        let mut cmd = Command::new(&py_exe);
                        if let Ok(hf) = env::var("HF_HOME") {
                            cmd.env("HF_HOME", hf);
                        } else {
                            cmd.env("HF_HOME", cinecore_ir::cache_root().join("hf"));
                        }
                        let _ = cmd
                            .arg(&dp_script)
                            .arg("--input")
                            .arg(&effective_uri)
                            .arg("--out-depth")
                            .arg(&depth_png)
                            .status();
                    }
                    if depth_png.is_file() {
                        let mp4_out =
                            studio_dir.join(format!("parallax_b{:03}_{:016x}.mp4", n.id, h_render));
                        if !cinecore_gfx::complete_video(&mp4_out, render_dur_s, studio_fps) {
                            let data = json!({
                                "photo_path": effective_uri,
                                "depth_path": depth_png.to_string_lossy().to_string(),
                            });
                            if let Ok(html) = render_template_html("parallax_25d", &data, false) {
                                let html_p = studio_dir
                                    .join(format!("parallax_b{:03}_{:016x}.html", n.id, h_render));
                                if fs::write(&html_p, html).is_ok() {
                                    let _ = render_html_to_video(
                                        &html_p,
                                        &mp4_out,
                                        &HtmlRenderOptions {
                                            width: 1920,
                                            height: 1080,
                                            fps: studio_fps,
                                            duration_s: render_dur_s,
                                            transparent: false,
                                            word_events: Vec::new(),
                                        },
                                    );
                                }
                            }
                        }
                        if cinecore_gfx::complete_video(&mp4_out, render_dur_s, studio_fps) {
                            effective_uri = mp4_out.to_string_lossy().to_string();
                            effective_is_photo = false;
                            studio_renders_used += 1;
                        }
                    }
                }
            }
        }

        let (effective_uri, sam2_video_replaced) = composite_subject(
            sn,
            atom,
            effective_uri,
            effective_is_photo,
            &sam2_script,
            &sam2_dir,
            &py_exe,
            &mut pending_sam2_overlays,
        );
        let is_photo = effective_is_photo;
        let studio_video_replaced = sam2_video_replaced || (!is_photo && atom.is_photo());
        let (mat_id, mat_dur_us, w, h, _) = get_or_add_visual(Path::new(&effective_uri), is_photo)?;

        let aspect = if h > 0 { w as f64 / h as f64 } else { 1.77 };
        // Pre-rendered photos/SAM clips are already local to the beat.
        let (src_start, src_dur, eff_profile, explicit_spd) = if is_photo || studio_video_replaced {
            let len = dur_us.min(mat_dur_us);
            (0, len, SpeedProfile::Normal, Some(len as f64 / dur_us as f64))
        } else {
            let play = sn.playback(atom, Some(mat_dur_us))?;
            if release.is_some() {
                let reviewed = sn.playback(atom, None)?;
                anyhow::ensure!(play.start_us==reviewed.start_us && play.duration_us==reviewed.duration_us,
                    "Actual file would change reviewed trim at beat {}", n.id);
            }
            if play.fitted {
                fitted_beats.push(n.id);
            }
            let rate = (play.profile == SpeedProfile::Normal).then_some(play.speed);
            (play.start_us, play.duration_us, play.profile, rate)
        };
        let (refs, clip_speed) = attach_visual_refs_profile(
            if aspect < 1.65 { Some(0.62) } else { None },
            eff_profile,
            explicit_spd,
        );

        if let Some(prev) = v1_segs.last_mut() {
            if edit.dissolve_ms>0 {
                let tmat=make_dissolve_transition(edit.dissolve_ms * MS_TO_US);
                let tid = tmat["id"].as_str().unwrap().to_string();
                transition_mats.push(tmat);
                if let Some(arr) = prev["extra_material_refs"].as_array_mut() {
                    arr.push(Value::String(tid));
                }
            }
        }

        let mut vol = compute_v1_segment_volume(n.tier, is_photo, cartridge);
        if separate_quote_stems
            && n.tier == BeatTier::Quote
            && !is_photo
            && !atom.uri.is_empty()
            && Path::new(&atom.uri).is_file()
        {
            let stem_wav = quote_stems_dir.join(format!("quote_beat_{}.wav", n.id));
            let audio_start = n.quote_source_ms.unwrap_or(src_start / MS_TO_US);
            let audio_len = n.quote_duration_ms.unwrap_or((src_dur / MS_TO_US).max(500));
            let placement = if montage {
                start_us.saturating_sub(n.j_cut_ms * MS_TO_US)
            } else {
                start_us
            };
            match separate_quote_vocal_stem(Path::new(&atom.uri), audio_start, audio_len, &stem_wav)
            {
                Ok(mut wav) => {
                    let mut duration = audio_len;
                    if tl
                        .music_structure
                        .as_ref()
                        .is_some_and(|map| map.tail_after(n.end_ms))
                    {
                        let wet = stem_wav.with_extension("tail.wav");
                        cinecore_audio::stem::reverb_tail(&wav, &wet)?;
                        wav = wet;
                        duration += 1200;
                    }
                    pending_quote_stems.push((
                        placement,
                        duration * MS_TO_US,
                        wav,
                        if montage { 1.0 } else { vol },
                    ));
                    vol = 0.0;
                }
                Err(e) if montage || release.is_some() => {
                    return Err(e.context(format!("Missing dialogue stem for beat {}", n.id)))
                }
                Err(e) => eprintln!("Keeping original dialogue for beat {}: {e}", n.id),
            }
        }
        let base_scale = (atom.crop_zoom as f64).clamp(1.0, 1.85);
        let max_pan = (base_scale - 1.0).max(0.0);
        let static_tx = if atom.crop_offset_x.is_finite() {
            (atom.crop_offset_x as f64).clamp(-max_pan, max_pan)
        } else {
            0.0
        };
        let static_ty = if atom.crop_offset_y.is_finite() {
            (atom.crop_offset_y as f64).clamp(-max_pan, max_pan)
        } else {
            0.0
        };
        let keyframes = if edit.protect_picture {
            Vec::new()
        } else if is_photo {
            let (fx, fy) = if let Some([cx, cy]) = n.camera_focus {
                (cx as f64, cy as f64)
            } else if (atom.focal_x == 0.0 && atom.focal_y == 0.0) || !atom.focal_x.is_finite() || !atom.focal_y.is_finite() {
                // Legacy vaults serialize an absent focal point as (0, 0).
                (0.5, 0.5)
            } else if (atom.focal_x - 0.5).abs() > 0.02 || (atom.focal_y - 0.5).abs() > 0.02 {
                (atom.focal_x as f64, atom.focal_y as f64)
            } else {
                let fp = detect_image_focal_point(Path::new(&atom.uri)).unwrap_or_default();
                (fp.x as f64, fp.y as f64)
            };
            let kf = make_smart_ken_burns_keyframes(dur_us, photo_idx % 2 == 0, base_scale, fx, fy);
            photo_idx += 1;
            kf
        } else if let Some(pc) = punch_by_beat.get(&n.id).filter(|_|edit.dissolve_ms==0 && atom.motion_energy<0.18) {
            applied_punch_ins += 1;
            make_punch_in_keyframes(dur_us, base_scale, pc.peak_scale, pc.hold_ms * MS_TO_US)
        } else {
            Vec::new()
        };

        let (seg_tx, seg_ty) = if is_photo && !keyframes.is_empty() { (0.0, 0.0) } else { (static_tx, static_ty) };
        let mut seg = make_video_segment_with_offset(
            &mat_id, start_us, dur_us, src_start, src_dur, vol, 1.0, base_scale, seg_tx, seg_ty, keyframes, refs,
        );
        if (clip_speed - 1.0).abs() > 1e-7 {
            seg["speed"] = json!(clip_speed);
        }
        v1_segs.push(seg);


        let caption_supplied=gfx_plan.is_some_and(|gp|gp.kinetic_callouts.iter()
            .any(|c|c.beat_id==n.id && c.style=="caption"));
        let want_caption=opts.kinetic_captions && !caption_supplied && !n.is_breather
            && !n.channel.eq_ignore_ascii_case("gfx") && !n.narration.trim().is_empty();
        let animate_caption=want_caption && !montage && n.tier!=BeatTier::Quote &&
            (n.word_clock_current() || (tl.voice_path.trim().is_empty() && n.words.is_empty()));
        let animated=release.is_none() && render_node_pro_overlays(
            n,cartridge,opts,&canvas,eff_theme,&pro_overlays_dir,
            &mut pending_sam2_overlays,&mut pending_kinetic_captions,&mut upgraded_l3_beats,animate_caption,
        );
        if want_caption && !animated {
            // No synthetic word-by-word animation for a recording without word times.
            for (start,end,text) in cinecore_gfx::batch::caption_lines(n,montage){
                if end<=start {continue;}
                let mat=make_text_material(&text,6.4,[1.,1.,1.],true,1);
                let id=mat["id"].as_str().unwrap().to_string();
                text_mats.push(mat);
                t3_kinetic_segs.push(make_text_segment(&id,start*MS_TO_US,(end-start)*MS_TO_US,0.,-0.79));
            }
        }

        let already_titled = gfx_plan.is_some_and(|g| g.html_overlays.iter()
            .any(|h| h.beat_id == n.id && !h.transparent && !h.rendered_path.is_empty()));
        if cartridge.show_section_titles && !already_titled && !n.reserves_picture() {
            if n.is_title_card && !n.is_section_start && !tl.video_title.is_empty() {
                let tmat = make_text_material(&tl.video_title, 13.5, [0.98, 0.82, 0.16], true, 1);
                let tid = tmat["id"].as_str().unwrap().to_string();
                text_mats.push(tmat);
                t1_segs.push(make_text_segment(
                    &tid,
                    start_us,
                    dur_us.min(2_800_000),
                    0.0,
                    0.0,
                ));
            }
            if n.is_section_start {
                if let Some(sec_n) = n.section_number {
                    let hdr = if n.section_title.is_empty() {
                        format!("Number {sec_n}")
                    } else {
                        format!("Number {sec_n}\n{}", n.section_title)
                    };
                    let tmat = make_text_material(&hdr, 9.5, [1.0, 1.0, 1.0], true, 0);
                    let tid = tmat["id"].as_str().unwrap().to_string();
                    text_mats.push(tmat);
                    t1_segs.push(make_text_segment(
                        &tid,
                        start_us,
                        dur_us.min(3_600_000),
                        -0.35,
                        0.55,
                    ));
                }
            }
        }

        if cartridge.show_lower_thirds
            && !n.lower_third_label.is_empty()
            && !n.is_section_start
            && !upgraded_l3_beats.contains(&n.id)
            && !n.reserves_picture() && !already_titled && !caption_supplied && !want_caption
        {
            let tmat = make_text_material(&n.lower_third_label, 6.2, [0.06, 0.06, 0.08], true, 0);
            let tid = tmat["id"].as_str().unwrap().to_string();
            text_mats.push(tmat);
            t2_segs.push(make_text_segment(
                &tid,
                start_us,
                dur_us.min(3_200_000),
                -0.45,
                -0.72,
            ));
        }

    }

    if total_end_us > 0 && cartridge.grain_opacity > 0.01 {
        let (gid, gdur, _, _, _) = get_or_add_visual(&overlays["grain"], false)?;
        let mut cursor = 0u64;
        while cursor < total_end_us {
            let chunk = gdur.min(total_end_us - cursor).max(1);
            let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
            v2_grain_segs.push(make_video_segment(
                &gid,
                cursor,
                chunk,
                0,
                chunk,
                0.0,
                cartridge.grain_opacity,
                1.0,
                Vec::new(),
                refs,
            ));
            cursor += chunk;
        }
    }
    if total_end_us > 0 && cartridge.vignette_opacity > 0.01 {
        let (vid, _, _, _, _) = get_or_add_visual(&overlays["vignette"], true)?;
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v3_vig_segs.push(make_video_segment(
            &vid,
            0,
            total_end_us,
            0,
            total_end_us,
            0.0,
            cartridge.vignette_opacity,
            1.0,
            Vec::new(),
            refs,
        ));
    }
    if total_end_us > 0 && !tl.watermark_label.trim().is_empty() && cartridge.watermark_opacity > 0.01 {
        let (wid, _, _, _, _) = get_or_add_visual(&overlays["watermark"], true)?;
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v4_wm_segs.push(make_video_segment(
            &wid,
            0,
            total_end_us,
            0,
            total_end_us,
            0.0,
            cartridge.watermark_opacity,
            1.0,
            Vec::new(),
            refs,
        ));
    }

    let mut gfx_overlay_items: Vec<(u64, u64, &str)> = Vec::new();
    for (st_ms, du_ms, path_str) in &pending_sam2_overlays {
        if !path_str.is_empty() && Path::new(path_str).is_file() {
            gfx_overlay_items.push((*st_ms, *du_ms, path_str.as_str()));
        }
    }

    if let Some(gp) = gfx_plan {
        let html_beats: HashSet<usize> = gp.html_overlays.iter().map(|ho| ho.beat_id).collect();
        let html_ranges: Vec<(u64, u64)> = gp
            .html_overlays
            .iter()
            .filter(|ho| !ho.rendered_path.is_empty() && Path::new(&ho.rendered_path).is_file())
            .map(|ho| (ho.start_ms, ho.start_ms.saturating_add(ho.duration_ms)))
            .collect();
        let overlaps_html = |beat_id: usize, st: u64, du: u64| -> bool {
            if html_beats.contains(&beat_id) {
                return true;
            }
            let en = st.saturating_add(du);
            html_ranges.iter().any(|(hs, he)| st < *he && *hs < en)
        };

        for sp in &gp.split_screens {
            if !sp.rendered_path.is_empty()
                && Path::new(&sp.rendered_path).is_file()
                && !overlaps_html(sp.beat_id, sp.start_ms, sp.duration_ms)
            {
                gfx_overlay_items.push((sp.start_ms, sp.duration_ms, &sp.rendered_path));
            }
        }
        for nc in &gp.newspaper_cards {
            if !nc.rendered_path.is_empty()
                && Path::new(&nc.rendered_path).is_file()
                && !overlaps_html(nc.beat_id, nc.start_ms, nc.duration_ms)
            {
                gfx_overlay_items.push((nc.start_ms, nc.duration_ms, &nc.rendered_path));
            }
        }
        for ho in &gp.html_overlays {
            if !ho.rendered_path.is_empty() && Path::new(&ho.rendered_path).is_file() {
                gfx_overlay_items.push((ho.start_ms, ho.duration_ms, &ho.rendered_path));
            }
        }

        for kc in &gp.kinetic_callouts {
            if opts.kinetic_captions && kc.style!="caption" && tl.nodes.iter().any(|sn|sn.node.id==kc.beat_id && !sn.node.narration.trim().is_empty()){continue;}
            let st_us = kc.start_ms * MS_TO_US;
            if st_us >= total_end_us {
                continue;
            }
            let td = (kc.duration_ms * MS_TO_US).min(total_end_us - st_us);
            if td == 0 { continue; }
            let tmat = make_text_material(&kc.text, kc.font_size, kc.color_rgb, true, 1);
            let tid = tmat["id"].as_str().unwrap().to_string();
            text_mats.push(tmat);
            t3_kinetic_segs.push(make_text_segment(&tid, st_us, td, kc.pos_x, kc.pos_y));
        }
    }

    gfx_overlay_items.sort_by_key(|x| x.0);
    let mut prev_v5_end_us = 0u64;
    for (st_ms, du_ms, path_str) in gfx_overlay_items {
        let st_us = st_ms * MS_TO_US;
        if st_us >= total_end_us || st_us < prev_v5_end_us {
            continue;
        }
        let (gid, gdur_us, _, _, _) = get_or_add_visual(Path::new(path_str), false)?;
        let td = (du_ms * MS_TO_US).min(gdur_us).min(total_end_us - st_us);
        if td==0 {continue;}
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v5_gfx_segs.push(make_video_segment(
            &gid,
            st_us,
            td,
            0,
            td,
            0.0,
            1.0,
            1.0,
            Vec::new(),
            refs,
        ));
        prev_v5_end_us = st_us + td;
    }

    let v6_caption_segs = build_v6_caption_segments(
        pending_kinetic_captions,
        total_end_us,
        &mut get_or_add_visual,
        || attach_visual_refs_profile(None, SpeedProfile::Normal, None).0,
    )?;

    let mut attach_audio_refs = || -> Vec<String> {
        let sp = make_speed();
        let sc = make_scm();
        let vs = make_vocal();
        let refs = vec![
            sp["id"].as_str().unwrap().to_string(),
            sc["id"].as_str().unwrap().to_string(),
            vs["id"].as_str().unwrap().to_string(),
        ];
        speed_mats.push(sp);
        scm_mats.push(sc);
        vocal_mats.push(vs);
        refs
    };

    let mut room_tone_path: Option<PathBuf> = None;
    if !tl.voice_path.trim().is_empty() {
        let vp = Path::new(&tl.voice_path);
        let plan = recording_plan(tl)?;
        if !plan.inserted_gaps && plan.speech_budget_ms < plan.timeline_ms {
            eprintln!("VO: full-length recording. Preserving original time across pause markers.");
        }
        if plan.source_ms + 50 < plan.speech_budget_ms {
            eprintln!("VO: {}ms of picture after the recording ends.", plan.speech_budget_ms - plan.source_ms);
        }
        let amat = make_audio_material(vp, plan.source_ms * MS_TO_US);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        for sl in &plan.slices {
            a1_segs.push(make_audio_segment(
                &aid,
                sl.timeline_start_ms * MS_TO_US,
                sl.duration_ms * MS_TO_US,
                sl.source_start_ms * MS_TO_US,
                1.0,
                attach_audio_refs(),
            ));
        }
        if tl.premixed && plan.inserted_gaps {
            anyhow::bail!("A premixed recording must span the complete timeline");
        }
        if plan.inserted_gaps && release.is_none() {
            let rt_wav = overlays_dir.join("mastered_audio").join("room_tone.wav");
            match extract_room_tone_wav(vp, None, &rt_wav) {
                Ok(true) => room_tone_path = Some(rt_wav),
                Ok(false) => {}
                Err(e) => eprintln!("⚠️ Room-tone extraction skipped: {e}"),
            }
        }
    }
    for (st_us, d_us, stem_wav, q_vol) in pending_quote_stems {
        let d_us = d_us.min(total_end_us.saturating_sub(st_us));
        if d_us == 0 {
            continue;
        }
        let stem_dur_us = probe_media(&stem_wav)
            .map(|m| (m.duration_ms * MS_TO_US).min(d_us))
            .unwrap_or(d_us)
            .max(200_000);
        let amat = make_audio_material(&stem_wav, stem_dur_us);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        let refs = attach_audio_refs();
        let target = if montage { &mut a1_segs } else { &mut a3_segs };
        target.push(make_audio_segment(&aid, st_us, stem_dur_us, 0, q_vol, refs));
    }
    if let Some(r)=release {
        // Exact licensed media only. Never loop over a silent region, fill a gap,
        // substitute a synthetic sound, or quantize an onset a second time.
        let mut files: HashMap<&str, (String, u64)> = HashMap::new();
        for cue in &r.report().score.cues {
            let (aid, duration) = if let Some(stored)=files.get(cue.path.as_str()){
                stored.clone()
            }else{
                let path=r.resolve(&cue.path)?;
                let info=probe_media(Path::new(&path))?;
                anyhow::ensure!(info.has_audio,"Missing audio stream in {}", cue.path);
                let mat=make_audio_material(Path::new(&path),info.duration_ms*MS_TO_US);
                let pair=(mat["id"].as_str().unwrap().to_owned(),info.duration_ms);
                audio_mats.push(mat);
                files.insert(&cue.path,pair.clone()); pair
            };
            anyhow::ensure!(cue.source_ms+cue.duration_ms<=duration, "Short approved cue at beat {}",cue.beat);
            let seg=make_audio_segment(&aid,cue.start_ms*MS_TO_US,cue.duration_ms*MS_TO_US,
                cue.source_ms*MS_TO_US,cue.gain,attach_audio_refs());
            match cue.track.as_str() {
                "A2"=>a2_segs.push(seg),
                "A4"=>a4_segs.push(seg),
                _=>bail!("Unknown Studio sound track")
            }
        }
    } else if !tl.premixed && total_end_us > 0 {
        let mut mastered_bgm_paths: HashMap<String, String> = HashMap::new();
        let mut bgm_mat_cache: HashMap<String, (String, u64)> = HashMap::new();
        let voice_ok = !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file();
        let bgm_stems_script = workers_dir.join("music_stems.py");
        let bgm_stems_cache = overlays_dir.join("bgm_stems");
        let mut get_or_add_bgm = |path_str: &str| -> Option<(String, u64)> {
            if path_str.is_empty() || !Path::new(path_str).is_file() {
                return None;
            }
            let effective_path = if opts.arrange_bgm_stems || (master_audio && voice_ok) {
                if let Some(m) = mastered_bgm_paths.get(path_str) {
                    m.clone()
                } else {
                    let stem_name = Path::new(path_str)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("bgm");
                    let mut source_for_eq = path_str.to_string();
                    if opts.arrange_bgm_stems && bgm_stems_script.is_file() {
                        let arranged_wav = overlays_dir
                            .join("mastered_audio")
                            .join(format!("{stem_name}_arranged_{:02}.wav", mastered_bgm_paths.len()));
                        let tl_nodes: Vec<cinecore_ir::StoryNode> =
                            tl.nodes.iter().map(|sn| sn.node.clone()).collect();
                        match arrange_four_stem_bgm(
                            Path::new(path_str),
                            &tl_nodes,
                            tl.music_structure.as_ref(),
                            &arranged_wav,
                            &py_exe,
                            &bgm_stems_script,
                            &bgm_stems_cache,
                        ) {
                            Ok(p) if p.is_file() => source_for_eq = p.to_string_lossy().to_string(),
                            Ok(_) => {}
                            Err(e) => eprintln!("⚠️ 4-stem BGM arrange skipped for {path_str}: {e}"),
                        }
                    }
                    let chosen = if master_audio && voice_ok {
                        let carved = overlays_dir
                            .join("mastered_audio")
                            .join(format!("{stem_name}_{:02}.wav", mastered_bgm_paths.len()));
                        match carve_bgm_dynamic_eq(
                            Path::new(&source_for_eq),
                            Path::new(&tl.voice_path),
                            &carved,
                            -18.0,
                        ) {
                            Ok(()) if carved.is_file() => carved.to_string_lossy().to_string(),
                            Ok(()) => source_for_eq,
                            Err(e) => {
                                eprintln!("⚠️ Dynamic EQ BGM mastering skipped for {path_str}: {e}");
                                source_for_eq
                            }
                        }
                    } else {
                        source_for_eq
                    };
                    mastered_bgm_paths.insert(path_str.to_string(), chosen.clone());
                    chosen
                }
            } else {
                path_str.to_string()
            };
            if let Some(c) = bgm_mat_cache.get(&effective_path) {
                return Some(c.clone());
            }
            let bp = Path::new(&effective_path);
            let bdur = probe_media(bp).ok()?.duration_ms.max(1000) * MS_TO_US;
            let amat = make_audio_material(bp, bdur);
            let aid = amat["id"].as_str().unwrap().to_string();
            audio_mats.push(amat);
            let rec = (aid, bdur);
            bgm_mat_cache.insert(effective_path, rec.clone());
            Some(rec)
        };

        let mut cursor = 0u64;
        let mut current_song = String::new();
        let mut song_origin = 0;
        for bc in &active_plan.bgm_segments {
            let bs = bc.start_ms * MS_TO_US;
            let be = (bc.end_ms * MS_TO_US).min(total_end_us);
            if be <= bs {
                continue;
            }
            let resolved_bgm_path = tl
                .bgm_by_mood
                .get(&bc.mood_key)
                .filter(|p| !p.is_empty() && Path::new(p.as_str()).is_file())
                .map(String::as_str)
                .unwrap_or(tl.bgm_path.as_str());

            let Some((aid, bdur)) = get_or_add_bgm(resolved_bgm_path) else {
                cursor = cursor.max(be);
                continue;
            };
            // An incoming track starts at its own head. Gain changes on the
            // same track must continue the phrase. Explicit maps use the
            // existing project clock for their drops and hard stops.
            if current_song != aid {
                current_song.clone_from(&aid);
                song_origin = if tl.music_structure.as_ref().is_some_and(|m|
                    m.path.is_empty() || m.path == resolved_bgm_path) { 0 } else { cursor.min(bs) };
            }

            if bs > cursor {
                let mut g = cursor;
                while g < bs {
                    let src_s = (g - song_origin) % bdur;
                    let chunk = (bs - g).min(bdur - src_s);
                    let refs = attach_audio_refs();
                    a2_segs.push(make_audio_segment(
                        &aid,
                        g,
                        chunk,
                        src_s,
                        (cartridge.bgm_volume * 1.35).min(0.32),
                        refs,
                    ));
                    g += chunk;
                }
            }
            let mut cur = bs;
            while cur < be {
                let src_s = (cur - song_origin) % bdur;
                let chunk = (be - cur).min(bdur - src_s);
                let refs = attach_audio_refs();
                a2_segs.push(make_audio_segment(&aid, cur, chunk, src_s, bc.volume, refs));
                cur += chunk;
            }
            cursor = cursor.max(be);
        }
        if cursor < total_end_us {
            if let Some((aid, bdur)) = get_or_add_bgm(&tl.bgm_path) {
                if current_song != aid {
                    song_origin = if tl.music_structure.is_some() { 0 } else { cursor };
                }
                while cursor < total_end_us {
                    let src_s = (cursor - song_origin) % bdur;
                    let chunk = (total_end_us - cursor).min(bdur - src_s);
                    let refs = attach_audio_refs();
                    a2_segs.push(make_audio_segment(
                        &aid,
                        cursor,
                        chunk,
                        src_s,
                        (cartridge.bgm_volume * 1.35).min(0.32),
                        refs,
                    ));
                    cursor += chunk;
                }
            }
        }
    }

    let mut sfx_mat_cache: HashMap<SfxKind, (String, u64)> = HashMap::new();
    let mut get_or_add_sfx = |kind: SfxKind| -> Result<(String, u64)> {
        if let Some(c) = sfx_mat_cache.get(&kind) {
            return Ok(c.clone());
        }
        let Some(sp) = sfx_pack.path_for(kind) else {
            bail!("Missing SFX asset for {:?}", kind);
        };
        let sdur = probe_media(sp)
            .map(|p| p.duration_ms.max(120) * MS_TO_US)
            .unwrap_or(kind.default_duration_ms() * MS_TO_US);
        let amat = make_audio_material(sp, sdur);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        sfx_mat_cache.insert(kind, (aid.clone(), sdur));
        Ok((aid, sdur))
    };

    let mut a3_occupied: Vec<(u64, u64)> = Vec::new();
    for cue in &active_plan.sfx_cues {
        let (aid, sdur) = get_or_add_sfx(cue.kind)?;
        let mut start_us = cue.start_ms * MS_TO_US;
        let mut source_offset = 0;
        let use_dur = if cue.kind == SfxKind::RiserTension {
            let end = (start_us + cue.duration_ms * MS_TO_US).min(total_end_us);
            // Use the tail of the actual riser, never extend a cue back
            // across several unrelated beats just because the WAV is long.
            let length = sdur.min(end.saturating_sub(start_us));
            start_us = end - length;
            source_offset = sdur - length;
            end - start_us
        } else {
            (cue.duration_ms * MS_TO_US)
                .min(sdur)
                .min(total_end_us.saturating_sub(start_us))
        };
        if use_dur < 80_000 {
            continue;
        }
        let refs = attach_audio_refs();
        let gain = sfx_pack.gains.get(&cue.kind).copied().unwrap_or(cue.volume).min(cue.volume);
        let seg = make_audio_segment(&aid, start_us, use_dur, source_offset, gain, refs);
        if cue.track == "A4_ImpactAndRiserSFX" {
            a4_segs.push(seg);
        } else {
            a3_occupied.push((start_us, start_us + use_dur));
            a3_segs.push(seg);
        }
    }

    if let Some(rt_wav) = &room_tone_path {
        let rdur = probe_media(rt_wav)
            .map(|p| p.duration_ms.max(250) * MS_TO_US)
            .unwrap_or(1_000_000);
        let mut looped_ok = false;
        if rdur < total_end_us && rdur < 15_000_000 {
            let bed_wav = overlays_dir.join("mastered_audio").join("room_tone_bed.wav");
            if let Some(parent) = bed_wav.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let total_sec = format!("{:.3}", total_end_us as f64 / 1_000_000.0);
            let status = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-stream_loop",
                    "-1",
                    "-i",
                    &rt_wav.to_string_lossy(),
                    "-t",
                    &total_sec,
                    "-c:a",
                    "pcm_s16le",
                    &bed_wav.to_string_lossy(),
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if matches!(status, Ok(st) if st.success()) && bed_wav.is_file() {
                let bdur = probe_media(&bed_wav)
                    .map(|p| (p.duration_ms * MS_TO_US).min(total_end_us))
                    .unwrap_or(total_end_us);
                let amat = make_audio_material(&bed_wav, bdur);
                let aid = amat["id"].as_str().unwrap().to_string();
                audio_mats.push(amat);
                let refs = attach_audio_refs();
                a5_segs.push(make_audio_segment(&aid, 0, bdur, 0, 0.15, refs));
                looped_ok = true;
            }
        }
        if !looped_ok {
            let amat = make_audio_material(rt_wav, rdur);
            let aid = amat["id"].as_str().unwrap().to_string();
            audio_mats.push(amat);
            let mut cursor = 0u64;
            while cursor < total_end_us {
                let chunk = rdur.min(total_end_us - cursor);
                if chunk < 200_000 {
                    break;
                }
                let refs = attach_audio_refs();
                a5_segs.push(make_audio_segment(&aid, cursor, chunk, 0, 0.15, refs));
                cursor += chunk;
            }
        }
    } else if !tl.premixed && active_plan.ambience_volume > 0.0 && (total_end_us >= 10_000_000 || !active_plan.music_drops.is_empty()) {
        let (aid, adur) = get_or_add_sfx(SfxKind::AmbienceCinemaBed)?;
        let mut cursor = 0u64;
        while cursor < total_end_us {
            let chunk = adur.min(total_end_us - cursor);
            if chunk < 200_000 {
                break;
            }
            let refs = attach_audio_refs();
            a5_segs.push(make_audio_segment(
                &aid,
                cursor,
                chunk,
                0,
                active_plan.ambience_volume,
                refs,
            ));
            cursor += chunk;
        }
    }

    // CineCore 4.0 J-Cut Pre-Roll Audio Extraction on A3_TransitionSFX
    let jcuts_dir = overlays_dir.join("jcuts");
    for sn in &tl.nodes {
        let n = &sn.node;
        // Preserve intentional pre-roll in music-led edits. Never leak an
        // unrelated film/news voice under a recorded narrator.
        if montage || (!tl.voice_path.is_empty() && n.tier != BeatTier::Quote)
            || n.j_cut_ms == 0 || n.start_ms < 250 {
            continue;
        }
        let Some(aid) = &sn.chosen_atom_id else {
            continue;
        };
        let Some(atom) = atom_map.get(aid.as_str()).copied() else {
            continue;
        };
        if atom.is_photo() || atom.uri.is_empty() || !Path::new(&atom.uri).is_file() {
            continue;
        }
        if !probe_media(Path::new(&atom.uri)).is_ok_and(|p| p.has_audio) {
            continue;
        }
        let src_start_ms = sn.playback(atom, None)?.start_us / MS_TO_US;
        let mut jcut_ms = n.j_cut_ms.min(n.start_ms).min(src_start_ms).min(2500);
        for seg in &a1_segs {
            let r = &seg["target_timerange"];
            let end_ms = (r["start"].as_u64().unwrap_or(0) + r["duration"].as_u64().unwrap_or(0)) / MS_TO_US;
            if r["start"].as_u64().unwrap_or(0) < n.start_ms * MS_TO_US {
                jcut_ms = jcut_ms.min(n.start_ms.saturating_sub(end_ms));
            }
        }
        if jcut_ms < 200 {
            continue;
        }
        let _ = fs::create_dir_all(&jcuts_dir);
        let jwav = jcuts_dir.join(format!("jcut_beat_{}.wav", n.id));
        let pre_start_s = src_start_ms.saturating_sub(jcut_ms) as f64 / 1000.0;
        let jdur_s = jcut_ms as f64 / 1000.0;
        let ok = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
            .arg(format!("{pre_start_s:.3}"))
            .arg("-t")
            .arg(format!("{jdur_s:.3}"))
            .arg("-i")
            .arg(&atom.uri)
            .args(["-vn", "-ac", "2", "-ar", "44100", "-c:a", "pcm_s16le"])
            .arg(&jwav)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && jwav.is_file() {
            let j_us = jcut_ms * MS_TO_US;
            let start_us = (n.start_ms * MS_TO_US).saturating_sub(j_us);
            let amat = make_audio_material(&jwav, j_us);
            let mat_id = amat["id"].as_str().unwrap().to_string();
            audio_mats.push(amat);
            let refs = attach_audio_refs();
            a3_occupied.push((start_us, start_us + j_us));
            a3_segs.push(make_audio_segment(&mat_id, start_us, j_us, 0, 0.48, refs));
        }
    }

    // CineCore 7.0-beta: Diegetic Foley Layer on A3_TransitionSFX (strictly non-overlapping with A3 SFX/J-cuts/stems)
    for item in &a3_segs {
        if let Some(tr) = item.get("target_timerange") {
            let s = tr["start"].as_u64().unwrap_or(0);
            let d = tr["duration"].as_u64().unwrap_or(0);
            if d > 0 {
                a3_occupied.push((s, s + d));
            }
        }
    }
    if !active_plan.foley_cues.is_empty() {
        let foley_pack = ensure_foley_pack(&overlays_dir.join("foley_pack"))?;
        let mut foley_mat_cache: HashMap<cinecore_audio::FoleyKind, (String, u64)> = HashMap::new();
        for fc in &active_plan.foley_cues {
            let mut st_us = fc.start_ms * MS_TO_US;
            if st_us >= total_end_us {
                continue;
            }
            let Some(fp) = foley_pack.path_for(fc.kind) else {
                continue;
            };
            let (fid, fdur) = if let Some(c) = foley_mat_cache.get(&fc.kind) {
                c.clone()
            } else {
                let d_us = probe_media(fp)
                    .map(|p| p.duration_ms.max(400) * MS_TO_US)
                    .unwrap_or(fc.kind.default_duration_ms() * MS_TO_US);
                let amat = make_audio_material(fp, d_us);
                let aid = amat["id"].as_str().unwrap().to_string();
                audio_mats.push(amat);
                foley_mat_cache.insert(fc.kind, (aid.clone(), d_us));
                (aid, d_us)
            };
            let target_end = (st_us + (fc.duration_ms * MS_TO_US).min(fdur)).min(total_end_us);
            for &(os, oe) in &a3_occupied {
                if st_us < oe && os < target_end {
                    st_us = st_us.max(oe.saturating_add(40_000));
                }
            }
            if st_us + 250_000 > target_end {
                continue;
            }
            let f_dur_us = (target_end - st_us).min(fdur);
            let refs = attach_audio_refs();
            a3_occupied.push((st_us, st_us + f_dur_us));
            a3_segs.push(make_audio_segment(
                &fid, st_us, f_dur_us, 0, fc.volume, refs,
            ));
        }
    }

    if !fitted_beats.is_empty() {
        eprintln!("Fitted V1 to source handles at beats {fitted_beats:?}. Review speed or select longer takes.");
    }
    let mut tracks = vec![
        json!({ "id": new_id(), "name": "V1_MainFootage", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v1_segs }),
        json!({ "id": new_id(), "name": "V2_FilmGrain", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v2_grain_segs }),
        json!({ "id": new_id(), "name": "V3_Vignette", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v3_vig_segs }),
        json!({ "id": new_id(), "name": "V4_Watermark", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v4_wm_segs }),
        json!({ "id": new_id(), "name": "T1_TitlesAndSections", "type": "text", "flag": 0, "attribute": 0, "is_default_name": false, "segments": t1_segs }),
        json!({ "id": new_id(), "name": "T2_LowerThirds", "type": "text", "flag": 0, "attribute": 0, "is_default_name": false, "segments": t2_segs }),
        json!({ "id": new_id(), "name": "A1_Voiceover", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a1_segs }),
        json!({ "id": new_id(), "name": "A2_BackgroundMusic", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a2_segs }),
        json!({ "id": new_id(), "name": "A3_TransitionSFX", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a3_segs }),
        json!({ "id": new_id(), "name": "A4_ImpactAndRiserSFX", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a4_segs }),
        json!({ "id": new_id(), "name": "A5_AmbienceBed", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a5_segs }),
        json!({ "id": new_id(), "name": "V5_MotionGfxOverlay", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v5_gfx_segs }),
        json!({ "id": new_id(), "name": "T3_KineticCallouts", "type": "text", "flag": 0, "attribute": 0, "is_default_name": false, "segments": t3_kinetic_segs }),
    ];
    if !v6_caption_segs.is_empty() {
        tracks.push(json!({ "id": new_id(), "name": "V6_KineticCaptions", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v6_caption_segs }));
    }

    let timeline_id = new_uuid_upper();
    let draft_id = new_uuid_upper();
    let ts_us = now_us();
    let platform = json!({
        "os": "windows", "os_version": "10.0.26300",
        "app_id": 359289, "app_version": "9.3.0", "app_source": "cc",
        "device_id": "", "hard_disk_id": "", "mac_address": ""
    });

    let draft_content = json!({
        "id": timeline_id,
        "version": 360000,
        "new_version": "183.0.0",
        "name": final_name,
        "duration": total_end_us,
        "create_time": ts_us / 1_000_000,
        "update_time": ts_us / 1_000_000,
        "fps": 30.0,
        "is_drop_frame_timecode": false,
        "color_space": 0,
        "config": {
            "adjust_max_index": 1, "attachment_info": [], "combination_max_index": 1,
            "export_range": null, "extract_audio_last_index": 1, "lyrics_recognition_id": "",
            "lyrics_sync": true, "maintrack_adsorb": true, "material_save_mode": 0,
            "multi_language_mode": "none", "original_sound_last_index": 1,
            "record_audio_last_index": 1, "sticker_max_index": 1,
            "subtitle_recognition_id": "", "subtitle_sync": true,
            "system_font_list": [], "video_mute": false, "zoom_info_params": null
        },
        "canvas_config": { "width": canvas.width, "height": canvas.height, "ratio": canvas.ratio_tag },
        "tracks": tracks,
        "group_container": null,
        "materials": {
            "flowers": [], "videos": video_mats, "tail_leaders": [], "audios": audio_mats,
            "images": [], "texts": text_mats, "effects": [], "stickers": [],
            "canvases": canvas_mats, "transitions": transition_mats, "audio_effects": [],
            "audio_fades": [], "beats": [], "material_animations": [], "placeholders": [],
            "placeholder_infos": [], "speeds": speed_mats, "common_mask": [], "chromas": [],
            "text_templates": [], "realtime_denoises": [], "audio_pannings": [],
            "audio_pitch_shifts": [], "video_trackings": [], "hsl": [], "drafts": [],
            "color_curves": [], "hsl_curves": [], "primary_color_wheels": [],
            "log_color_wheels": [], "video_effects": [], "ai_text_effects": [],
            "audio_balances": [], "handwrites": [], "manual_deformations": [],
            "manual_beautys": [], "plugin_effects": [], "sound_channel_mappings": scm_mats,
            "green_screens": [], "shapes": [], "material_colors": color_mats,
            "digital_humans": [], "digital_human_model_dressing": [], "smart_crops": [],
            "ai_translates": [], "audio_track_indexes": [], "loudnesses": [],
            "vocal_beautifys": [], "vocal_separations": vocal_mats, "smart_relights": [],
            "time_marks": [], "multi_language_refs": [], "video_shadows": [],
            "video_strokes": [], "video_radius": []
        },
        "keyframes": { "alphas": [], "colors": [], "effects": [], "filters": [], "handwrites": [], "positions": [], "rotations": [], "scales": [], "texts": [], "videos": [] },
        "keyframe_graph_list": [],
        "platform": platform,
        "last_modified_platform": platform,
        "mutable_config": null,
        "cover": null, "retouch_cover": null, "extra_info": null,
        "relationships": [], "mixed_track_mode_on": false,
        "render_index_track_mode_on": false, "free_render_index_mode_on": true,
        "static_cover_image_path": "", "source": "default", "time_marks": null,
        "path": "", "lyrics_effects": [], "draft_type": "video"
    });
    let serialized = serde_json::to_string_pretty(&draft_content)?;
    fs::write(draft_dir.join("draft_content.json"), &serialized)?;
    fs::write(draft_dir.join("draft_content.json.bak"), &serialized)?;

    let timelines_dir = draft_dir.join("Timelines");
    let tl_sub = timelines_dir.join(&timeline_id);
    fs::create_dir_all(&tl_sub)?;
    fs::write(tl_sub.join("draft_content.json"), &serialized)?;
    fs::write(tl_sub.join("draft_content.json.bak"), &serialized)?;
    let project_json = json!({
        "config": { "color_space": -1, "mixed_track_mode_on": false, "render_index_track_mode_on": false, "use_float_render": false },
        "create_time": ts_us, "id": new_uuid_upper(), "main_timeline_id": timeline_id,
        "timelines": [{ "create_time": ts_us, "id": timeline_id, "is_marked_delete": false, "name": "Timeline 01", "update_time": ts_us }],
        "update_time": ts_us, "version": 0
    });
    fs::write(
        timelines_dir.join("project.json"),
        serde_json::to_string(&project_json)?,
    )?;

    write_metadata(
        &draft_dir,
        &root,
        &final_name,
        &draft_id,
        ts_us,
        total_end_us,
        &video_mats,
        &audio_mats,
        register_in_root,
    )?;

    Ok(CapCutExportResult {
        draft_dir,
        timeline_id,
        total_duration_ms: total_end_us / MS_TO_US,
        v1_segments: v1_segs.len(),
        transitions: transition_mats.len(),
        sfx_cues: release.map_or(active_plan.sfx_cues.len(), |r|r.report().score.cues.iter().filter(|c|c.track=="A4").count()),
        music_drops: active_plan.music_drops.len(),
        gfx_overlays: v5_gfx_segs.len(),
        kinetic_callouts: t3_kinetic_segs.len(),
        punch_ins: applied_punch_ins,
    })
}

#[cfg(test)]
mod tests;

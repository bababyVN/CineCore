#![recursion_limit = "256"]

use anyhow::{bail, Result};
use cinecore_audio::{
    build_sound_design_plan, carve_bgm_dynamic_eq, compute_breathing_voice_slices,
    ensure_foley_pack, ensure_sfx_pack, extract_room_tone_wav, separate_quote_vocal_stem,
    SfxKind, SoundDesignPlan,
};
use cinecore_gfx::{
    detect_image_focal_point, make_punch_in_keyframes, make_smart_ken_burns_keyframes,
    render_html_to_video, render_template_html, resolve_theme_name, HtmlRenderOptions,
    MotionGfxPlan, PunchInCue, WordEvent,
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
    let local = env::var("LOCALAPPDATA")
        .unwrap_or_else(|_| format!("{}\\AppData\\Local", env::var("USERPROFILE").unwrap_or_default()));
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
    let atom_map: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();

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
            bail!("Validation failed: Node {} has invalid timerange {}..{}", n.id, n.start_ms, n.end_ms);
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
                    bail!("Validation failed: Node {} references unknown atom_id '{}'", n.id, aid);
                };
                if !Path::new(&atom.uri).is_file() {
                    missing_files.push(format!("Node {}: {}", n.id, atom.uri));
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
        bail!("Validation failed: {} missing asset file(s), first: {}", missing_files.len(), missing_files[0]);
    }
    if strict && missing_assets > 0 {
        bail!("Validation failed: {} beat(s) have no chosen_atom_id (placeholders forbidden).", missing_assets);
    }
    if timeline_gaps_ms > 50 {
        bail!("Validation failed: Timeline has {}ms gaps/overlaps between beats.", timeline_gaps_ms);
    }
    if repeated_atoms > 0 {
        bail!("Validation failed: {} repeated atom(s) detected (zero-repeat invariant violated).", repeated_atoms);
    }
    if hero_mismatches > 0 {
        bail!("Validation failed: {} HERO beat(s) violated required_source_id constraint.", hero_mismatches);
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

pub fn ensure_default_overlays(pack_dir: &Path, watermark_label: &str) -> Result<HashMap<&'static str, PathBuf>> {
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
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black@0.0:s=1920x1080:d=1,format=rgba", "-vf", &draw, "-frames:v", "1"])
            .arg(&watermark)
            .status()?;
        if !status.success() {
            Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black@0.0:s=1920x1080:d=1,format=rgba", "-frames:v", "1"])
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

fn make_video_material(path: &Path, width: u32, height: u32, duration_us: u64, is_photo: bool, has_audio: bool) -> Value {
    let mid = new_id();
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let abs_str = abs.to_string_lossy().replace("\\\\?\\", "");
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("media").to_string();
    json!({
        "id": mid,
        "unique_id": "",
        "type": if is_photo { "photo" } else { "video" },
        "duration": duration_us,
        "path": abs_str,
        "media_path": "",
        "local_id": "",
        "has_audio": has_audio && !is_photo,
        "width": width.max(64),
        "height": height.max(64),
        "category_id": "",
        "category_name": "local",
        "material_id": mid,
        "material_name": name,
        "material_url": "",
        "crop": { "upper_left_x": 0.0, "upper_left_y": 0.0, "upper_right_x": 1.0, "upper_right_y": 0.0, "lower_left_x": 0.0, "lower_left_y": 1.0, "lower_right_x": 1.0, "lower_right_y": 1.0 },
        "crop_ratio": "free",
        "audio_fade": null,
        "crop_scale": 1.0,
        "extra_type_option": 0,
        "source": 0,
        "source_platform": 0,
        "formula_id": "",
        "check_flag": 63487,
        "aigc_type": "none",
        "is_copyright": false
    })
}

fn make_audio_material(path: &Path, duration_us: u64) -> Value {
    let mid = new_id();
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let abs_str = abs.to_string_lossy().replace("\\\\?\\", "");
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("audio").to_string();
    json!({
        "id": mid,
        "type": "extract_music",
        "path": abs_str,
        "name": name,
        "duration": duration_us,
        "category_id": "",
        "category_name": "local",
        "music_id": mid,
        "source_platform": 0,
        "check_flag": 1
    })
}

fn make_text_material(text: &str, font_size: f64, color_rgb: [f64; 3], bold: bool, align: i32) -> Value {
    let mid = new_id();
    let content_json = json!({
        "styles": [{
            "fill": { "alpha": 1.0, "content": { "render_type": "solid", "solid": { "alpha": 1.0, "color": color_rgb } } },
            "font": { "id": "", "path": "" },
            "size": font_size,
            "bold": bold,
            "range": [0, text.chars().count()]
        }],
        "text": text
    });
    json!({
        "id": mid,
        "type": "text",
        "content": content_json.to_string(),
        "alignment": align,
        "bold_width": if bold { 0.008 } else { 0.0 },
        "font_size": font_size,
        "global_alpha": 1.0,
        "check_flag": 7
    })
}

fn make_dissolve_transition(duration_us: u64) -> Value {
    json!({
        "id": new_id(),
        "name": "叠化",
        "type": "transition",
        "effect_id": "6724722130396647949",
        "resource_id": "6724722130396647949",
        "duration": duration_us,
        "is_overlap": true,
        "category_id": "",
        "category_name": "叠化"
    })
}

fn make_speed_with(speed: f64) -> Value {
    json!({ "id": new_id(), "type": "speed", "mode": 0, "speed": speed, "curve_speed": null })
}

fn stable_hash_str(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn make_speed_with_profile(profile: SpeedProfile, speed_override: Option<f64>) -> (Value, f64) {
    if let Some(spd) = speed_override {
        return (make_speed_with(spd), spd);
    }
    match profile {
        SpeedProfile::RampIn => {
            let eff = 1.18;
            let val = json!({
                "id": new_id(),
                "type": "speed",
                "mode": 1,
                "speed": eff,
                "curve_speed": {
                    "id": new_id(),
                    "name": "RampIn",
                    "type": "curve_speed",
                    "speed_points": [
                        { "x": 0.0, "y": 1.8 },
                        { "x": 0.35, "y": 1.0 },
                        { "x": 1.0, "y": 1.0 }
                    ]
                }
            });
            (val, eff)
        }
        SpeedProfile::ImpactSlowMo => {
            let eff = 0.92;
            let val = json!({
                "id": new_id(),
                "type": "speed",
                "mode": 1,
                "speed": eff,
                "curve_speed": {
                    "id": new_id(),
                    "name": "ImpactSlowMo",
                    "type": "curve_speed",
                    "speed_points": [
                        { "x": 0.0, "y": 1.5 },
                        { "x": 0.35, "y": 0.65 },
                        { "x": 0.75, "y": 0.65 },
                        { "x": 1.0, "y": 1.0 }
                    ]
                }
            });
            (val, eff)
        }
        SpeedProfile::FastMontage => {
            let eff = 1.35;
            (make_speed_with(eff), eff)
        }
        SpeedProfile::Normal => (make_speed_with(1.0), 1.0),
    }
}
fn make_speed() -> Value { make_speed_with(1.0) }
fn make_scm() -> Value { json!({ "id": new_id(), "type": "", "audio_channel_mapping": 0, "is_config_open": false }) }
fn make_vocal() -> Value { json!({ "id": new_id(), "type": "vocal_separation", "choice": 0, "production_path": "", "time_range": null }) }
fn make_color() -> Value { json!({ "id": new_id(), "type": "material_color", "gradient_angle": 90.0, "gradient_colors": [], "gradient_percents": [], "gradient_type": "", "is_color_gradient": false, "solid_color": "" }) }
fn make_canvas(blur: Option<f64>) -> Value {
    match blur {
        Some(b) => json!({ "id": new_id(), "type": "canvas_blur", "blur": b, "color": "", "image": "", "image_name": "", "source_platform": 0 }),
        None => json!({ "id": new_id(), "type": "canvas_color", "blur": 0.0, "color": "#00000000", "image": "", "image_name": "", "source_platform": 0 }),
    }
}

fn make_video_segment(
    mat_id: &str,
    ts: u64,
    td: u64,
    ss: u64,
    sd: u64,
    vol: f64,
    alpha: f64,
    scale: f64,
    common_keyframes: Vec<Value>,
    refs: Vec<String>,
) -> Value {
    let has_scale_kf = common_keyframes.iter().any(|k| {
        k.get("property_type")
            .and_then(|v| v.as_str())
            .map(|s| s.starts_with("KFTypeScale"))
            .unwrap_or(false)
    });
    let uniform_scale = if has_scale_kf {
        json!({ "on": false, "value": 1.0 })
    } else {
        json!({ "on": true, "value": scale })
    };
    json!({
        "id": new_id(), "material_id": mat_id,
        "source_timerange": { "start": ss, "duration": sd },
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "desc": "", "state": 0, "speed": 1.0, "is_loop": false, "is_tone_modify": false, "reverse": false,
        "intensifies_audio": false, "cartoon": false, "volume": vol, "last_nonzero_volume": 1.0,
        "clip": { "scale": { "x": scale, "y": scale }, "rotation": 0.0, "transform": { "x": 0.0, "y": 0.0 }, "flip": { "vertical": false, "horizontal": false }, "alpha": alpha },
        "uniform_scale": uniform_scale, "extra_material_refs": refs, "render_index": 0,
        "keyframe_refs": [], "enable_lut": true, "enable_adjust": true, "enable_hsl": true, "visible": true,
        "group_id": "", "track_render_index": 0, "track_attribute": 0, "is_placeholder": false,
        "template_id": "", "template_scene": "default", "common_keyframes": common_keyframes, "source": "segmentsourcenormal"
    })
}

fn make_audio_segment(mat_id: &str, ts: u64, td: u64, ss: u64, vol: f64, refs: Vec<String>) -> Value {
    json!({
        "id": new_id(), "material_id": mat_id,
        "source_timerange": { "start": ss, "duration": td },
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "speed": 1.0, "volume": vol, "last_nonzero_volume": 1.0, "extra_material_refs": refs,
        "visible": true, "render_index": 0, "track_render_index": 0, "track_attribute": 0,
        "is_placeholder": false, "common_keyframes": [], "source": "segmentsourcenormal"
    })
}

fn make_text_segment(mat_id: &str, ts: u64, td: u64, x: f64, y: f64) -> Value {
    json!({
        "id": new_id(), "material_id": mat_id,
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "clip": { "scale": { "x": 1.0, "y": 1.0 }, "rotation": 0.0, "transform": { "x": x, "y": y }, "flip": { "vertical": false, "horizontal": false }, "alpha": 1.0 },
        "uniform_scale": { "on": true, "value": 1.0 }, "extra_material_refs": [], "visible": true,
        "render_index": 14000, "track_render_index": 0, "track_attribute": 0, "is_placeholder": false, "common_keyframes": []
    })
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
    let separate_quote_stems = opts.separate_quote_stems;
    let master_audio = opts.master_audio;
    let studio_visuals = opts.studio_visuals;
    let raw_aspect = if !opts.aspect_ratio.trim().is_empty() {
        opts.aspect_ratio.trim()
    } else {
        tl.aspect_ratio.trim()
    };
    let is_vertical = matches!(
        raw_aspect.to_ascii_lowercase().as_str(),
        "9:16" | "vertical" | "shorts" | "portrait"
    );
    let (eff_aspect, canvas_w, canvas_h, canvas_ratio) = if is_vertical {
        ("9:16", 1080u32, 1920u32, "9:16")
    } else {
        ("16:9", 1920u32, 1080u32, "original")
    };
    let eff_theme = resolve_theme_name(&json!({ "theme": opts.theme }), Some(&cartridge.name));
    let max_studio_renders = if opts.max_studio_renders == 0 {
        12
    } else {
        opts.max_studio_renders
    };
    let _audit = validate_solved_timeline(tl, vault, strict)?;
    let atom_map: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let overlays = ensure_default_overlays(overlays_dir, &tl.watermark_label)?;
    let sfx_pack = ensure_sfx_pack(&overlays_dir.join("sfx_pack"))?;
    let auto_plan;
    let active_plan: &SoundDesignPlan = match sound_plan {
        Some(p) => p,
        None => {
            auto_plan = build_sound_design_plan(tl, vault, cartridge, None);
            &auto_plan
        }
    };

    let root = drafts_root.map(PathBuf::from).unwrap_or_else(default_capcut_drafts_dir);
    fs::create_dir_all(&root)?;

    let base_name = draft_name.unwrap_or(&tl.project_name).to_string();
    let mut final_name = base_name.clone();
    let mut draft_dir = root.join(&final_name);

    if draft_dir.exists() {
        if draft_dir.join(".locked").exists() {
            let mut v = 2u32;
            while root.join(format!("{base_name}_v{v}")).exists()
                && root.join(format!("{base_name}_v{v}")).join(".locked").exists()
            {
                v += 1;
            }
            final_name = format!("{base_name}_v{v}");
            draft_dir = root.join(&final_name);
        }
        if draft_dir.exists() {
            fs::remove_dir_all(&draft_dir)?;
        }
    }
    fs::create_dir_all(&draft_dir)?;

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

    let mut get_or_add_visual = |p: &Path, is_photo: bool| -> Result<(String, u64, u32, u32, bool)> {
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
        let dur_us = if is_photo { 10_800_000_000 } else { info.duration_ms.max(1000) * MS_TO_US };
        let mat = make_video_material(p, info.width, info.height, dur_us, is_photo, info.has_audio);
        let id = mat["id"].as_str().unwrap().to_string();
        video_mats.push(mat);
        let rec = (id, dur_us, info.width, info.height, is_photo);
        mat_cache.insert(key, rec.clone());
        Ok(rec)
    };

    let mut attach_visual_refs_profile =
        |blur: Option<f64>, profile: SpeedProfile, speed_override: Option<f64>| -> (Vec<String>, f64) {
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
        .unwrap_or_else(|| PathBuf::from("workers"));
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
    let mut v6_caption_segs: Vec<Value> = Vec::new();

    let render_pro_2d_cached = |tpl: &str,
                                mut data: Value,
                                custom_theme: Option<&str>,
                                dur_ms: u64,
                                word_events: Vec<WordEvent>,
                                tag: &str|
     -> Option<String> {
        if let Some(obj) = data.as_object_mut() {
            if !obj.contains_key("aspect") {
                obj.insert("aspect".into(), json!(eff_aspect));
            }
            let th = custom_theme
                .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("auto"))
                .unwrap_or(eff_theme);
            if !obj.contains_key("theme") {
                obj.insert("theme".into(), json!(th));
            }
        }
        let key_blob = format!(
            "{}:{}:{}:{}:{}x{}:{}:{}",
            tpl,
            data,
            dur_ms,
            eff_aspect,
            canvas_w,
            canvas_h,
            word_events.len(),
            tag
        );
        let kh = stable_hash_str(&key_blob);
        let out_webm = pro_overlays_dir.join(format!("{tag}_{kh:016x}.webm"));
        if out_webm.is_file() {
            return Some(out_webm.to_string_lossy().to_string());
        }
        if let Ok(html) = render_template_html(tpl, &data, true) {
            let _ = fs::create_dir_all(&pro_overlays_dir);
            let html_p = pro_overlays_dir.join(format!("{tag}_{kh:016x}.html"));
            if fs::write(&html_p, html).is_ok() {
                if render_html_to_video(
                    &html_p,
                    &out_webm,
                    &HtmlRenderOptions {
                        width: canvas_w,
                        height: canvas_h,
                        fps: 24,
                        duration_s: (dur_ms as f64 / 1000.0).clamp(0.8, 20.0),
                        transparent: true,
                        word_events,
                    },
                )
                .is_ok()
                    && out_webm.is_file()
                {
                    return Some(out_webm.to_string_lossy().to_string());
                }
            }
        }
        None
    };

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
    let mut prev_was_photo = false;
    let mut prev_seg_dur = 0u64;
    let mut photo_idx = 0usize;
    let mut applied_punch_ins = 0usize;
    let mut used_file_ranges: HashMap<String, Vec<(u64, u64)>> = HashMap::new();

    for sn in &tl.nodes {
        let n = &sn.node;
        let start_us = n.start_ms * MS_TO_US;
        let dur_us = (n.duration_ms() * MS_TO_US).max(500_000);
        total_end_us = total_end_us.max(start_us + dur_us);

        let Some(aid) = &sn.chosen_atom_id else {
            bail!("Node {} has no chosen_atom_id", n.id);
        };
        let atom = atom_map[aid.as_str()];
        let mut effective_uri = atom.uri.clone();
        let mut effective_is_photo = atom.is_photo();
        let orig_dur_ms = atom.duration_ms();

        if studio_visuals && !n.channel.eq_ignore_ascii_case("gfx") && Path::new(&effective_uri).is_file() {
            let _ = fs::create_dir_all(&studio_dir);
            let h_key = stable_hash_str(&effective_uri);
            if let Some(cm_cached) = color_cache.get(&effective_uri) {
                effective_uri = cm_cached.clone();
            } else if cm_script.is_file()
                && (effective_is_photo || (orig_dur_ms > 0 && orig_dur_ms <= 60_000))
            {
                let ext = Path::new(&effective_uri)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or(if effective_is_photo { "jpg" } else { "mp4" });
                let cm_out = studio_dir.join(format!("cm_{}_{:016x}.{ext}", cartridge.name, h_key));
                if !cm_out.is_file() {
                    let _ = Command::new(&py_exe)
                        .arg(&cm_script)
                        .arg("--input")
                        .arg(&effective_uri)
                        .arg("--output")
                        .arg(&cm_out)
                        .args(["--look", &cartridge.name])
                        .status();
                }
                if cm_out.is_file() {
                    let cm_s = cm_out.to_string_lossy().to_string();
                    color_cache.insert(effective_uri.clone(), cm_s.clone());
                    effective_uri = cm_s;
                }
            }

            if effective_is_photo && studio_renders_used < max_studio_renders {
                let probe_dim = probe_media(Path::new(&effective_uri)).ok();
                let aw = probe_dim.as_ref().map(|p| p.width).unwrap_or(atom.width);
                let ah = probe_dim.as_ref().map(|p| p.height).unwrap_or(atom.height);
                let p_aspect = if ah > 0 { aw as f64 / ah as f64 } else { 1.77 };
                let render_dur_s = (dur_us as f64 / 1_000_000.0).max(1.0);
                let h_render = stable_hash_str(&format!("{}:{}", effective_uri, n.id));
                if aw > 0 && ah > 0 && p_aspect < 1.45 {
                    let mp4_out = studio_dir.join(format!("archival_b{:03}_{:016x}.mp4", n.id, h_render));
                    if !mp4_out.is_file() {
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
                            let html_p = studio_dir.join(format!("archival_b{:03}_{:016x}.html", n.id, h_render));
                            if fs::write(&html_p, html).is_ok() {
                                let _ = render_html_to_video(
                                    &html_p,
                                    &mp4_out,
                                    &HtmlRenderOptions {
                                        width: 1920,
                                        height: 1080,
                                        fps: 30,
                                        duration_s: render_dur_s,
                                        transparent: false,
                                        word_events: Vec::new(),
                                    },
                                );
                            }
                        }
                    }
                    if mp4_out.is_file() {
                        effective_uri = mp4_out.to_string_lossy().to_string();
                        effective_is_photo = false;
                        studio_renders_used += 1;
                    }
                } else if dp_script.is_file() {
                    let depth_png = studio_dir.join(format!("depth_{:016x}.png", h_key));
                    if !depth_png.is_file() {
                        let _ = Command::new(&py_exe)
                            .arg(&dp_script)
                            .arg("--input")
                            .arg(&effective_uri)
                            .arg("--out-depth")
                            .arg(&depth_png)
                            .status();
                    }
                    if depth_png.is_file() {
                        let mp4_out = studio_dir.join(format!("parallax_b{:03}_{:016x}.mp4", n.id, h_render));
                        if !mp4_out.is_file() {
                            let data = json!({
                                "photo_path": effective_uri,
                                "depth_path": depth_png.to_string_lossy().to_string(),
                            });
                            if let Ok(html) = render_template_html("parallax_25d", &data, false) {
                                let html_p = studio_dir.join(format!("parallax_b{:03}_{:016x}.html", n.id, h_render));
                                if fs::write(&html_p, html).is_ok() {
                                    let _ = render_html_to_video(
                                        &html_p,
                                        &mp4_out,
                                        &HtmlRenderOptions {
                                            width: 1920,
                                            height: 1080,
                                            fps: 30,
                                            duration_s: render_dur_s,
                                            transparent: false,
                                            word_events: Vec::new(),
                                        },
                                    );
                                }
                            }
                        }
                        if mp4_out.is_file() {
                            effective_uri = mp4_out.to_string_lossy().to_string();
                            effective_is_photo = false;
                            studio_renders_used += 1;
                        }
                    }
                }
            }
        }

        let mut sam2_video_replaced = false;
        if !effective_is_photo
            && sam2_script.is_file()
            && (n.overlay_track_target.is_some() || n.text_behind_subject.is_some())
            && Path::new(&effective_uri).is_file()
        {
            let _ = fs::create_dir_all(&sam2_dir);
            let mode_fx = if n.text_behind_subject.is_some()
                || n.overlay_track_mode.eq_ignore_ascii_case("text_behind")
            {
                "text_behind"
            } else if n.overlay_track_mode.eq_ignore_ascii_case("spotlight") {
                "spotlight"
            } else {
                "callout"
            };
            let target_prompt = n.overlay_track_target.as_deref().unwrap_or("person");
            let track_label = n.overlay_track_label.as_deref().unwrap_or("");
            let text_behind = n.text_behind_subject.as_deref().unwrap_or("");
            let sam2_key = stable_hash_str(&format!(
                "{}:{}:{}:{}:{}:{}",
                effective_uri, n.id, mode_fx, target_prompt, track_label, text_behind
            ));
            let track_json = sam2_dir.join(format!("track_b{:03}_{:016x}.json", n.id, sam2_key));
            let track_start_ms = atom.start_ms.saturating_add(sn.best_in_offset_ms);
            let track_dur_ms = n.duration_ms().max(800);

            if mode_fx == "callout" {
                if !track_json.is_file() {
                    let mut cmd = Command::new(&py_exe);
                    cmd.arg(&sam2_script)
                        .args(["--mode", "track", "--video"])
                        .arg(&effective_uri)
                        .args([
                            "--start-ms",
                            &track_start_ms.to_string(),
                            "--duration-ms",
                            &track_dur_ms.to_string(),
                            "--target",
                            target_prompt,
                            "--mode-fx",
                            "callout",
                            "--label",
                            track_label,
                            "--fps",
                            "15",
                            "--out-json",
                        ])
                        .arg(&track_json);
                    if std::env::var("HF_HOME").is_err() && Path::new(r"F:\AME_models\hf").exists() {
                        cmd.env("HF_HOME", r"F:\AME_models\hf");
                    }
                    let _ = cmd.status();
                }
                if track_json.is_file() {
                    let webm_out = sam2_dir.join(format!("callout_b{:03}_{:016x}.webm", n.id, sam2_key));
                    if !webm_out.is_file() {
                        let lbl_use = if track_label.is_empty() {
                            target_prompt.to_uppercase()
                        } else {
                            track_label.to_string()
                        };
                        let data = json!({
                            "track_boxes_path": track_json.to_string_lossy().to_string(),
                            "label": lbl_use,
                            "sublabel": "SAM2 TRACKING",
                            "accent": "#38bdf8"
                        });
                        if let Ok(html) = render_template_html("tracked_callout", &data, true) {
                            let html_p = sam2_dir.join(format!("callout_b{:03}_{:016x}.html", n.id, sam2_key));
                            if fs::write(&html_p, html).is_ok() {
                                let _ = render_html_to_video(
                                    &html_p,
                                    &webm_out,
                                    &HtmlRenderOptions {
                                        width: 1920,
                                        height: 1080,
                                        fps: 30,
                                        duration_s: (track_dur_ms as f64 / 1000.0).max(1.0),
                                        transparent: true,
                                        word_events: Vec::new(),
                                    },
                                );
                            }
                        }
                    }
                    if webm_out.is_file() {
                        pending_sam2_overlays.push((
                            n.start_ms,
                            track_dur_ms,
                            webm_out.to_string_lossy().to_string(),
                        ));
                    }
                }
            } else {
                let sam2_mp4 = sam2_dir.join(format!("sam2_b{:03}_{:016x}.mp4", n.id, sam2_key));
                if !sam2_mp4.is_file() {
                    let mut cmd = Command::new(&py_exe);
                    cmd.arg(&sam2_script)
                        .args(["--mode", "track", "--video"])
                        .arg(&effective_uri)
                        .args([
                            "--start-ms",
                            &track_start_ms.to_string(),
                            "--duration-ms",
                            &track_dur_ms.to_string(),
                            "--target",
                            target_prompt,
                            "--mode-fx",
                            mode_fx,
                            "--label",
                            track_label,
                            "--text-behind",
                            text_behind,
                            "--fps",
                            "24",
                            "--out-json",
                        ])
                        .arg(&track_json)
                        .arg("--out-video")
                        .arg(&sam2_mp4);
                    if std::env::var("HF_HOME").is_err() && Path::new(r"F:\AME_models\hf").exists() {
                        cmd.env("HF_HOME", r"F:\AME_models\hf");
                    }
                    let _ = cmd.status();
                }
                if sam2_mp4.is_file() {
                    effective_uri = sam2_mp4.to_string_lossy().to_string();
                    sam2_video_replaced = true;
                }
            }
        }

        let is_photo = effective_is_photo;
        let studio_video_replaced = sam2_video_replaced || (!is_photo && atom.is_photo());
        let (mat_id, mat_dur_us, w, h, _) = get_or_add_visual(Path::new(&effective_uri), is_photo)?;

        let aspect = if h > 0 { w as f64 / h as f64 } else { 1.77 };
        let explicit_spd = if !is_photo && n.speed > 0.05 && (n.speed as f64 - 1.0).abs() > 0.02 {
            Some((n.speed as f64).clamp(0.25, 4.0))
        } else {
            None
        };
        let eff_profile = if is_photo || studio_video_replaced {
            SpeedProfile::Normal
        } else {
            sn.speed_profile
        };
        let (refs, clip_speed) = attach_visual_refs_profile(
            if aspect < 1.65 { Some(0.62) } else { None },
            eff_profile,
            explicit_spd,
        );

        if let Some(prev) = v1_segs.last_mut() {
            let needs_dissolve = cartridge.dissolve_all
                || (cartridge.dissolve_on_section && n.is_section_start)
                || (cartridge.dissolve_on_photo_shift && prev_was_photo != is_photo);
            if needs_dissolve && prev_seg_dur >= 1_200_000 && dur_us >= 1_200_000 {
                let tmat = make_dissolve_transition(cartridge.dissolve_ms * MS_TO_US);
                let tid = tmat["id"].as_str().unwrap().to_string();
                transition_mats.push(tmat);
                if let Some(arr) = prev["extra_material_refs"].as_array_mut() {
                    arr.push(Value::String(tid));
                }
            }
        }

        let needed_src_dur = ((dur_us as f64) * clip_speed).round() as u64;
        let in_base_ms = if studio_video_replaced {
            0
        } else {
            atom.start_ms.saturating_add(sn.best_in_offset_ms)
        };
        let mut src_start = if is_photo || studio_video_replaced {
            0
        } else {
            (in_base_ms * MS_TO_US).min(mat_dur_us.saturating_sub(needed_src_dur.min(mat_dur_us)))
        };
        let mut src_dur = if is_photo {
            dur_us
        } else {
            needed_src_dur.min(mat_dur_us.saturating_sub(src_start)).max(500_000)
        };
        if !is_photo {
            let file_key = fs::canonicalize(Path::new(&atom.uri))
                .unwrap_or_else(|_| PathBuf::from(&atom.uri))
                .to_string_lossy()
                .to_string();
            let ranges = used_file_ranges.entry(file_key).or_default();
            let orig_start = src_start;
            for _ in 0..5 {
                let end_pos = src_start.saturating_add(src_dur);
                let max_hit_end = ranges
                    .iter()
                    .filter(|(u0, u1)| src_start < *u1 && *u0 < end_pos)
                    .map(|(_, u1)| *u1)
                    .max();
                let Some(hit_end) = max_hit_end else { break };
                let shifted = hit_end.saturating_add(100_000);
                if shifted <= orig_start.saturating_add(4_000_000)
                    && shifted.saturating_add(500_000) <= mat_dur_us
                {
                    src_start = shifted;
                    src_dur = needed_src_dur.min(mat_dur_us.saturating_sub(src_start)).max(500_000);
                } else {
                    break;
                }
            }
            ranges.push((src_start, src_start.saturating_add(src_dur)));
        }
        let mut vol = compute_v1_segment_volume(n.tier, is_photo, cartridge);
        if separate_quote_stems
            && n.tier == BeatTier::Quote
            && !is_photo
            && !atom.uri.is_empty()
            && Path::new(&atom.uri).is_file()
        {
            let stem_wav = quote_stems_dir.join(format!("quote_beat_{}.wav", n.id));
            if separate_quote_vocal_stem(
                Path::new(&atom.uri),
                src_start / MS_TO_US,
                (src_dur / MS_TO_US).max(500),
                &stem_wav,
            )
            .is_ok()
            {
                pending_quote_stems.push((start_us, dur_us, stem_wav, vol));
                vol = 0.0;
            }
        }
        let base_scale = (atom.crop_zoom as f64).clamp(1.0, 1.34);
        let keyframes = if is_photo {
            let (fx, fy) = if let Some([cx, cy]) = n.camera_focus {
                (cx as f64, cy as f64)
            } else if (atom.focal_x - 0.5).abs() > 0.02 || (atom.focal_y - 0.5).abs() > 0.02 {
                (atom.focal_x as f64, atom.focal_y as f64)
            } else {
                let fp = detect_image_focal_point(Path::new(&atom.uri)).unwrap_or_default();
                (fp.x as f64, fp.y as f64)
            };
            let kf = make_smart_ken_burns_keyframes(dur_us, photo_idx % 2 == 0, base_scale, fx, fy);
            photo_idx += 1;
            kf
        } else if let Some(pc) = punch_by_beat.get(&n.id) {
            applied_punch_ins += 1;
            make_punch_in_keyframes(dur_us, base_scale, pc.peak_scale, pc.hold_ms * MS_TO_US)
        } else {
            Vec::new()
        };

        let mut seg = make_video_segment(&mat_id, start_us, dur_us, src_start, src_dur, vol, 1.0, base_scale, keyframes, refs);
        if (clip_speed - 1.0).abs() > 0.01 {
            seg["speed"] = json!(clip_speed);
        }
        v1_segs.push(seg);
        prev_was_photo = is_photo;
        prev_seg_dur = dur_us;

        if cartridge.show_section_titles {
            if n.is_title_card && !tl.video_title.is_empty() {
                let tmat = make_text_material(&tl.video_title, 13.5, [0.98, 0.82, 0.16], true, 1);
                let tid = tmat["id"].as_str().unwrap().to_string();
                text_mats.push(tmat);
                t1_segs.push(make_text_segment(&tid, start_us, dur_us.min(2_800_000), 0.0, 0.0));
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
                    t1_segs.push(make_text_segment(&tid, start_us, dur_us.min(3_600_000), -0.35, 0.55));
                }
            }
        }

        if opts.pro_overlays {
            for (o_idx, oe) in n.overlay_elements.iter().enumerate() {
                let st_ms = n.start_ms.saturating_add(oe.start_offset_ms);
                let du_ms = oe.duration_ms.unwrap_or_else(|| n.duration_ms().saturating_sub(oe.start_offset_ms)).max(600);
                let we: Vec<WordEvent> = n
                    .words
                    .iter()
                    .map(|w| WordEvent {
                        word: w.word.clone(),
                        start_ms: w.start_ms,
                        end_ms: w.end_ms,
                    })
                    .collect();
                let data_val = if oe.data.is_object() {
                    oe.data.clone()
                } else {
                    json!({})
                };
                if let Some(p_webm) = render_pro_2d_cached(
                    &oe.template,
                    data_val,
                    oe.theme.as_deref(),
                    du_ms,
                    we,
                    &format!("b{:03}_oe{}", n.id, o_idx),
                ) {
                    pending_sam2_overlays.push((st_ms, du_ms, p_webm));
                }
            }
            if cartridge.show_lower_thirds
                && !n.lower_third_label.is_empty()
                && !n.is_section_start
                && n.overlay_elements.is_empty()
            {
                let l3_dur = n.duration_ms().min(3200).max(900);
                if let Some(l3_webm) = render_pro_2d_cached(
                    "lower_third_pro",
                    json!({
                        "badge": if n.section_title.is_empty() { "BRIEF" } else { n.section_title.as_str() },
                        "title": n.lower_third_label,
                        "subtitle": "",
                    }),
                    None,
                    l3_dur,
                    Vec::new(),
                    &format!("b{:03}_l3", n.id),
                ) {
                    pending_sam2_overlays.push((n.start_ms, l3_dur, l3_webm));
                    upgraded_l3_beats.insert(n.id);
                }
            }
        }

        if opts.kinetic_captions && !n.narration.trim().is_empty() && !n.channel.eq_ignore_ascii_case("gfx") {
            let cap_dur = n.duration_ms().max(700);
            let we: Vec<WordEvent> = n
                .words
                .iter()
                .map(|w| WordEvent {
                    word: w.word.clone(),
                    start_ms: w.start_ms,
                    end_ms: w.end_ms,
                })
                .collect();
            if let Some(cap_webm) = render_pro_2d_cached(
                "kinetic_caption",
                json!({
                    "text": n.narration,
                }),
                None,
                cap_dur,
                we,
                &format!("b{:03}_cap", n.id),
            ) {
                pending_kinetic_captions.push((n.start_ms, cap_dur, cap_webm));
            }
        }

        if cartridge.show_lower_thirds
            && !n.lower_third_label.is_empty()
            && !n.is_section_start
            && !upgraded_l3_beats.contains(&n.id)
        {
            let tmat = make_text_material(&n.lower_third_label, 6.2, [0.06, 0.06, 0.08], true, 0);
            let tid = tmat["id"].as_str().unwrap().to_string();
            text_mats.push(tmat);
            t2_segs.push(make_text_segment(&tid, start_us, dur_us.min(3_200_000), -0.45, -0.72));
        }
    }

    if total_end_us > 0 && cartridge.grain_opacity > 0.01 {
        let (gid, gdur, _, _, _) = get_or_add_visual(&overlays["grain"], false)?;
        let mut cursor = 0u64;
        while cursor < total_end_us {
            let chunk = gdur.min(total_end_us - cursor).max(1);
            let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
            v2_grain_segs.push(make_video_segment(&gid, cursor, chunk, 0, chunk, 0.0, cartridge.grain_opacity, 1.0, Vec::new(), refs));
            cursor += chunk;
        }
    }
    if total_end_us > 0 && cartridge.vignette_opacity > 0.01 {
        let (vid, _, _, _, _) = get_or_add_visual(&overlays["vignette"], true)?;
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v3_vig_segs.push(make_video_segment(&vid, 0, total_end_us, 0, total_end_us, 0.0, cartridge.vignette_opacity, 1.0, Vec::new(), refs));
    }
    if total_end_us > 0 && cartridge.watermark_opacity > 0.01 {
        let (wid, _, _, _, _) = get_or_add_visual(&overlays["watermark"], true)?;
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v4_wm_segs.push(make_video_segment(&wid, 0, total_end_us, 0, total_end_us, 0.0, cartridge.watermark_opacity, 1.0, Vec::new(), refs));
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
            let st_us = kc.start_ms * MS_TO_US;
            if st_us >= total_end_us {
                continue;
            }
            let td = (kc.duration_ms * MS_TO_US).min(total_end_us - st_us).max(300_000);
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
        let td = (du_ms * MS_TO_US).min(gdur_us).min(total_end_us - st_us).max(300_000);
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v5_gfx_segs.push(make_video_segment(&gid, st_us, td, 0, td, 0.0, 1.0, 1.0, Vec::new(), refs));
        prev_v5_end_us = st_us + td;
    }

    let mut prev_v6_end_us = 0u64;
    for (st_ms, du_ms, path_str) in &pending_kinetic_captions {
        if path_str.is_empty() || !Path::new(path_str).is_file() {
            continue;
        }
        let st_us = st_ms * MS_TO_US;
        if st_us >= total_end_us || st_us < prev_v6_end_us {
            continue;
        }
        let (cid, cdur_us, _, _, _) = get_or_add_visual(Path::new(path_str), false)?;
        let td = (du_ms * MS_TO_US).min(cdur_us).min(total_end_us - st_us).max(300_000);
        let refs = attach_visual_refs_profile(None, SpeedProfile::Normal, None).0;
        v6_caption_segs.push(make_video_segment(&cid, st_us, td, 0, td, 0.0, 1.0, 1.0, Vec::new(), refs));
        prev_v6_end_us = st_us + td;
    }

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

    let has_breathing_pauses = tl
        .nodes
        .iter()
        .any(|sn| sn.node.pre_pause_ms > 0 || sn.node.post_pause_ms > 0);
    let mut room_tone_path: Option<PathBuf> = None;
    if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
        let vp = Path::new(&tl.voice_path);
        let vdur_ms = probe_media(vp)?.duration_ms;
        let vdur = vdur_ms * MS_TO_US;
        let amat = make_audio_material(vp, vdur);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        let tl_nodes: Vec<cinecore_ir::StoryNode> = tl.nodes.iter().map(|sn| sn.node.clone()).collect();
        let slices = compute_breathing_voice_slices(&tl_nodes, vdur_ms);
        for sl in slices {
            let sl_dur_us = sl.duration_ms * MS_TO_US;
            let tl_start_us = sl.timeline_start_ms * MS_TO_US;
            let src_start_us = sl.source_start_ms * MS_TO_US;
            if sl_dur_us == 0 {
                continue;
            }
            let refs = attach_audio_refs();
            a1_segs.push(make_audio_segment(&aid, tl_start_us, sl_dur_us, src_start_us, 1.0, refs));
            total_end_us = total_end_us.max(tl_start_us + sl_dur_us);
        }
        if has_breathing_pauses {
            let rt_wav = overlays_dir.join("mastered_audio").join("room_tone.wav");
            match extract_room_tone_wav(vp, None, &rt_wav) {
                Ok(true) => room_tone_path = Some(rt_wav),
                Ok(false) => {}
                Err(e) => eprintln!("⚠️ Room-tone extraction skipped: {e}"),
            }
        }
    }
    for (st_us, d_us, stem_wav, q_vol) in pending_quote_stems {
        let stem_dur_us = probe_media(&stem_wav)
            .map(|m| (m.duration_ms * MS_TO_US).min(d_us))
            .unwrap_or(d_us)
            .max(200_000);
        let amat = make_audio_material(&stem_wav, stem_dur_us);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        let refs = attach_audio_refs();
        a3_segs.push(make_audio_segment(&aid, st_us, stem_dur_us, 0, q_vol, refs));
    }
    if total_end_us > 0 {
        let mut mastered_bgm_paths: HashMap<String, String> = HashMap::new();
        let mut bgm_mat_cache: HashMap<String, (String, u64)> = HashMap::new();
        let voice_ok = !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file();
        let mut get_or_add_bgm = |path_str: &str| -> Option<(String, u64)> {
            if path_str.is_empty() || !Path::new(path_str).is_file() {
                return None;
            }
            let effective_path = if master_audio && voice_ok {
                if let Some(m) = mastered_bgm_paths.get(path_str) {
                    m.clone()
                } else {
                    let stem_name = Path::new(path_str)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("bgm");
                    let carved = overlays_dir
                        .join("mastered_audio")
                        .join(format!("{stem_name}_{:02}.wav", mastered_bgm_paths.len()));
                    let chosen = match carve_bgm_dynamic_eq(
                        Path::new(path_str),
                        Path::new(&tl.voice_path),
                        &carved,
                        -16.0,
                    ) {
                        Ok(()) if carved.is_file() => carved.to_string_lossy().to_string(),
                        Ok(()) => path_str.to_string(),
                        Err(e) => {
                            eprintln!("⚠️ Dynamic EQ BGM mastering skipped for {path_str}: {e}");
                            path_str.to_string()
                        }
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

            if bs > cursor {
                let mut g = cursor;
                while g < bs {
                    let src_s = g % bdur;
                    let chunk = (bs - g).min(bdur - src_s);
                    let refs = attach_audio_refs();
                    a2_segs.push(make_audio_segment(&aid, g, chunk, src_s, (cartridge.bgm_volume * 1.35).min(0.32), refs));
                    g += chunk;
                }
            }
            let mut cur = bs;
            while cur < be {
                let src_s = cur % bdur;
                let chunk = (be - cur).min(bdur - src_s);
                let refs = attach_audio_refs();
                a2_segs.push(make_audio_segment(&aid, cur, chunk, src_s, bc.volume, refs));
                cur += chunk;
            }
            cursor = cursor.max(be);
        }
        if cursor < total_end_us {
            if let Some((aid, bdur)) = get_or_add_bgm(&tl.bgm_path) {
                while cursor < total_end_us {
                    let src_s = cursor % bdur;
                    let chunk = (total_end_us - cursor).min(bdur - src_s);
                    let refs = attach_audio_refs();
                    a2_segs.push(make_audio_segment(&aid, cursor, chunk, src_s, (cartridge.bgm_volume * 1.35).min(0.32), refs));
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
        let start_us = cue.start_ms * MS_TO_US;
        if start_us >= total_end_us {
            continue;
        }
        let (aid, sdur) = get_or_add_sfx(cue.kind)?;
        let use_dur = (cue.duration_ms * MS_TO_US)
            .min(sdur)
            .min(total_end_us - start_us);
        if use_dur < 80_000 {
            continue;
        }
        let refs = attach_audio_refs();
        let seg = make_audio_segment(&aid, start_us, use_dur, 0, cue.volume, refs);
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
    } else if total_end_us >= 10_000_000 || !active_plan.music_drops.is_empty() {
        let (aid, adur) = get_or_add_sfx(SfxKind::AmbienceCinemaBed)?;
        let mut cursor = 0u64;
        while cursor < total_end_us {
            let chunk = adur.min(total_end_us - cursor);
            if chunk < 200_000 {
                break;
            }
            let refs = attach_audio_refs();
            a5_segs.push(make_audio_segment(&aid, cursor, chunk, 0, active_plan.ambience_volume, refs));
            cursor += chunk;
        }
    }

    // CineCore 4.0 J-Cut Pre-Roll Audio Extraction on A3_TransitionSFX
    let jcuts_dir = overlays_dir.join("jcuts");
    for sn in &tl.nodes {
        let n = &sn.node;
        if n.j_cut_ms == 0 || n.start_ms < 250 {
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
        let jcut_ms = n.j_cut_ms.min(n.start_ms).min(2500);
        if jcut_ms < 200 {
            continue;
        }
        let _ = fs::create_dir_all(&jcuts_dir);
        let jwav = jcuts_dir.join(format!("jcut_beat_{}.wav", n.id));
        let src_start_ms = atom.start_ms;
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
            a3_segs.push(make_audio_segment(&fid, st_us, f_dur_us, 0, fc.volume, refs));
        }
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
        "canvas_config": { "width": canvas_w, "height": canvas_h, "ratio": canvas_ratio },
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
    fs::write(timelines_dir.join("project.json"), serde_json::to_string(&project_json)?)?;

    let draft_fold_posix = draft_dir.to_string_lossy().replace('\\', "/");
    let ts_sec = ts_us / 1_000_000;
    let ts_ms = ts_us / 1000;
    let mut meta_vids = Vec::new();
    for m in &video_mats {
        meta_vids.push(json!({
            "create_time": ts_sec, "duration": m["duration"], "extra_info": m["material_name"],
            "file_Path": m["path"], "height": m["height"], "id": m["id"],
            "import_time": ts_sec, "import_time_ms": ts_ms, "metetype": m["type"],
            "roughcut_time_range": { "duration": -1, "start": -1 },
            "sub_time_range": { "duration": -1, "start": -1 }, "type": 0, "width": m["width"]
        }));
    }
    for a in &audio_mats {
        meta_vids.push(json!({
            "create_time": ts_sec, "duration": a["duration"], "extra_info": a["name"],
            "file_Path": a["path"], "height": 0, "id": a["id"],
            "import_time": ts_sec, "import_time_ms": ts_ms, "metetype": "music",
            "roughcut_time_range": { "duration": -1, "start": -1 },
            "sub_time_range": { "duration": -1, "start": -1 }, "type": 0, "width": 0
        }));
    }

    let draft_meta = json!({
        "cloud_draft_cover": false, "cloud_draft_sync": false, "draft_cover": "draft_cover.jpg",
        "draft_fold_path": draft_fold_posix, "draft_id": draft_id,
        "draft_is_ai_packaging_used": false, "draft_is_ai_shorts": false, "draft_is_ai_translate": false,
        "draft_is_article_video_draft": false, "draft_is_cloud_temp_draft": false,
        "draft_is_from_deeplink": "false", "draft_is_infinite_canvas_draft": false, "draft_is_invisible": false,
        "draft_materials": [
            { "type": 0, "value": meta_vids }, { "type": 1, "value": [] },
            { "type": 2, "value": [] }, { "type": 3, "value": [] }, { "type": 6, "value": [] }
        ],
        "draft_materials_copied_info": [], "draft_name": final_name, "draft_need_rename_folder": false,
        "draft_new_version": "", "draft_root_path": root.to_string_lossy().to_string(),
        "draft_segment_extra_info": [], "draft_timeline_materials_size_": 0, "draft_type": "",
        "tm_draft_create": ts_us, "tm_draft_modified": ts_us, "tm_draft_removed": 0, "tm_duration": total_end_us
    });
    fs::write(draft_dir.join("draft_meta_info.json"), serde_json::to_string_pretty(&draft_meta)?)?;
    fs::write(draft_dir.join("draft_agency_config.json"), r#"{"use_converter":false,"m_use_converter":false}"#)?;
    fs::write(draft_dir.join("draft_biz_config.json"), r#"{"canvas_config":{"width":1920,"height":1080}}"#)?;
    fs::write(draft_dir.join("draft_settings"), "[General]\ncloud_last_modify_platform=windows\n")?;

    if register_in_root {
        let root_meta_path = root.join("root_meta_info.json");
        let mut root_meta: Value = if root_meta_path.is_file() {
            serde_json::from_str(&fs::read_to_string(&root_meta_path)?)?
        } else {
            json!({ "all_draft_store": [], "draft_ids": 0, "root_path": root.to_string_lossy().replace('\\', "/") })
        };
        if let Some(arr) = root_meta.get_mut("all_draft_store").and_then(|v| v.as_array_mut()) {
            arr.retain(|d| d.get("draft_name").and_then(|n| n.as_str()) != Some(&final_name));
            arr.insert(0, json!({
                "cloud_draft_cover": false, "cloud_draft_sync": false,
                "draft_cover": format!("{draft_fold_posix}\\draft_cover.jpg"),
                "draft_fold_path": draft_fold_posix, "draft_id": draft_id,
                "draft_json_file": format!("{draft_fold_posix}\\draft_content.json"),
                "draft_name": final_name, "draft_new_version": "",
                "draft_root_path": root.to_string_lossy().to_string(),
                "draft_timeline_materials_size": 0, "draft_type": "",
                "streaming_edit_draft_ready": true,
                "tm_draft_create": ts_us, "tm_draft_modified": ts_us,
                "tm_draft_removed": 0, "tm_duration": total_end_us
            }));
            let len = arr.len() as u64;
            root_meta["draft_ids"] = Value::from(len);
        }
        fs::write(&root_meta_path, serde_json::to_string(&root_meta)?)?;
    }

    Ok(CapCutExportResult {
        draft_dir,
        timeline_id,
        total_duration_ms: total_end_us / MS_TO_US,
        v1_segments: v1_segs.len(),
        transitions: transition_mats.len(),
        sfx_cues: active_plan.sfx_cues.len(),
        music_drops: active_plan.music_drops.len(),
        gfx_overlays: v5_gfx_segs.len(),
        kinetic_callouts: t3_kinetic_segs.len(),
        punch_ins: applied_punch_ins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{MediaMode, Mood, ShotSize, SolvedNode, StoryNode};

    #[test]
    fn quote_beat_preserves_film_audio_while_broll_mutes() {
        let mut cart: CartridgeSpec = serde_json::from_str(r#"{"name":"t"}"#).unwrap();
        cart.quote_volume = 0.95;
        assert!((compute_v1_segment_volume(BeatTier::Quote, false, &cart) - 0.95).abs() < 1e-6);
        assert_eq!(compute_v1_segment_volume(BeatTier::Quote, true, &cart), 0.0);
        assert_eq!(compute_v1_segment_volume(BeatTier::Broll, false, &cart), 0.0);
        assert_eq!(compute_v1_segment_volume(BeatTier::Hero, false, &cart), 0.0);
    }

    #[test]
    fn export_writes_a3_a4_a5_and_music_drop_silence() {
        let base = std::env::temp_dir().join("cinecore_export_audio_v3_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let img = base.join("pic.jpg");
        let bgm = base.join("bgm.wav");
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=gray:s=320x180:d=1", "-frames:v", "1"])
            .arg(&img)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=44100:cl=mono:d=12", "-c:a", "pcm_s16le"])
            .arg(&bgm)
            .status()
            .unwrap()
            .success());

        let mk_atom = |id: &str, kind: &str, phase: &str| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(),
            uri: img.to_string_lossy().to_string(), kind: kind.into(), phase: phase.into(),
            start_ms: 0, end_ms: 3500, width: 1280, height: 720, luma: 0.5, motion_energy: 0.1,
            shot_size: ShotSize::MS, has_lip_flap: false, transcript: "".into(), action_caption: "".into(),
            phash: format!("{:016x}", id.len()), clean: true, tags: vec![], embedding: vec![1.0],
            thumb_path: "".into(), crop_zoom: 1.0, has_corner_bug: false, letterbox_ratio: 0.0,
            scene_id: "".into(), characters: vec![], dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };
        let mk_node = |id, start_ms, end_ms, narr: &str, tier, mood| StoryNode {
            id, start_ms, end_ms, narration: narr.into(), visual_cue: "".into(),
            tier, media_mode: MediaMode::Photo, mood,
            section_number: None, section_title: "".into(), is_hook: false, is_title_card: false,
            is_section_start: false, lower_third_label: "".into(), required_source_id: None,
            required_scope: None, required_phase: None, quote_keywords: vec![],
            required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
            dense_2fps_action: false, narrative_arc: None, ..Default::default()
        };

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_atom("v1", "video", "then"),
                mk_atom("p2", "photo", "now"),
                mk_atom("p3", "photo", "now"),
            ],
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "AudioV3Test".into(), video_title: "AudioV3Test".into(),
            cartridge_name: "top15_docu".into(), voice_path: "".into(), srt_path: "".into(),
            bgm_path: bgm.to_string_lossy().to_string(), watermark_label: "CC".into(),
            nodes: vec![
                SolvedNode { node: mk_node(1, 0, 3500, "Calm opening years.", BeatTier::Broll, Mood::Nostalgic), chosen_atom_id: Some("v1".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(2, 3500, 7500, "However the shocking truth changed everything.", BeatTier::Hero, Mood::Tense), chosen_atom_id: Some("p2".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: mk_node(3, 7500, 11000, "Today in 2026 look at this portrait.", BeatTier::Broll, Mood::Neutral), chosen_atom_id: Some("p3".into()), top_candidates: vec![], ..Default::default() },
            ],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu","bgm_volume":0.18}"#).unwrap();
        let res = export_capcut_v9(&tl, &vault, &spec, &base.join("overlays"), Some(&base.join("drafts")), Some("AudioDraft"), false, true).unwrap();
        assert_eq!(res.music_drops, 1);
        assert!(res.sfx_cues >= 2);

        let dc: Value = serde_json::from_str(&fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 13);
        assert_eq!(tracks[7]["name"].as_str(), Some("A2_BackgroundMusic"));
        assert_eq!(tracks[8]["name"].as_str(), Some("A3_TransitionSFX"));
        assert_eq!(tracks[9]["name"].as_str(), Some("A4_ImpactAndRiserSFX"));
        assert_eq!(tracks[10]["name"].as_str(), Some("A5_AmbienceBed"));
        assert_eq!(tracks[11]["name"].as_str(), Some("V5_MotionGfxOverlay"));
        assert_eq!(tracks[12]["name"].as_str(), Some("T3_KineticCallouts"));

        let a2 = tracks[7]["segments"].as_array().unwrap();
        assert!(a2.iter().any(|s| s["volume"].as_f64() == Some(0.0)));
        assert!(!tracks[9]["segments"].as_array().unwrap().is_empty());
        assert!(!tracks[10]["segments"].as_array().unwrap().is_empty());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn export_writes_v5_t3_and_punch_ins() {
        use cinecore_gfx::{GfxStats, KineticCallout, NewspaperCardCue};
        let base = std::env::temp_dir().join("cinecore_export_gfx_v3_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let img = base.join("pic.jpg");
        let overlay = base.join("card.mp4");
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=gray:s=320x180:d=1", "-frames:v", "1"])
            .arg(&img).status().unwrap().success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=640x360:d=2:r=30", "-c:v", "libx264", "-preset", "ultrafast"])
            .arg(&overlay).status().unwrap().success());

        let atom = MediaAtom {
            atom_id: "v1".into(), source_id: "v1".into(), source_title: "v1".into(),
            uri: img.to_string_lossy().to_string(), kind: "video".into(), phase: "then".into(),
            start_ms: 0, end_ms: 4000, width: 1280, height: 720, luma: 0.5, motion_energy: 0.1,
            shot_size: ShotSize::MS, has_lip_flap: false, transcript: "".into(), action_caption: "".into(),
            phash: "0".into(), clean: true, tags: vec![], embedding: vec![1.0],
            thumb_path: "".into(), crop_zoom: 1.0, has_corner_bug: false, letterbox_ratio: 0.0,
            scene_id: "".into(), characters: vec![], dense_labels: vec![], virtual_url: None, scene_card: None, ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "GfxExport".into(), video_title: "GfxExport".into(),
            cartridge_name: "docu".into(), voice_path: "".into(), srt_path: "".into(),
            bgm_path: "".into(), watermark_label: "CC".into(),
            nodes: vec![SolvedNode {
                node: StoryNode {
                    id: 1, start_ms: 0, end_ms: 4000, narration: "$40 MILLION".into(), visual_cue: "".into(),
                    tier: BeatTier::Hero, media_mode: MediaMode::Film, mood: Mood::Tense,
                    section_number: None, section_title: "".into(), is_hook: false, is_title_card: false,
                    is_section_start: false, lower_third_label: "".into(), required_source_id: None,
                    required_scope: None, required_phase: None, quote_keywords: vec![],
                    required_scene_id: None, preferred_scene_ids: vec![], required_characters: vec![],
                    dense_2fps_action: false, narrative_arc: None, ..Default::default()
                },
                chosen_atom_id: Some("v1".into()),
                top_candidates: vec![],
                ..Default::default()
            }],
            ..Default::default()
        };
        let gfx = MotionGfxPlan {
            project_name: "GfxExport".into(),
            punch_ins: vec![PunchInCue { beat_id: 1, start_ms: 0, duration_ms: 4000, peak_scale: 1.12, hold_ms: 800, reason: "test".into() }],
            kinetic_callouts: vec![KineticCallout { beat_id: 1, start_ms: 200, duration_ms: 2000, text: "$40 MILLION".into(), style: "big_number".into(), color_rgb: [1.0, 0.85, 0.2], font_size: 11.5, pos_x: 0.4, pos_y: 0.55 }],
            split_screens: vec![],
            newspaper_cards: vec![NewspaperCardCue { beat_id: 1, start_ms: 500, duration_ms: 1800, domain: "bbc.co.uk".into(), headline: "Test".into(), published_date: "".into(), snippet: "".into(), highlight_phrase: "".into(), rendered_path: overlay.to_string_lossy().to_string() }],
            html_overlays: vec![],
            stats: GfxStats { total_punch_ins: 1, total_kinetic_callouts: 1, total_split_screens: 0, total_newspaper_cards: 1, visual_interrupts_per_min: 10.0 },
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"docu"}"#).unwrap();
        let res = export_capcut_v9_full(
            &tl,
            &VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![atom], ..Default::default() },
            &spec,
            &base.join("overlays"),
            Some(&base.join("drafts")),
            Some("GfxDraft"),
            false,
            true,
            None,
            Some(&gfx),
        ).unwrap();
        assert_eq!(res.gfx_overlays, 1);
        assert_eq!(res.kinetic_callouts, 1);
        assert_eq!(res.punch_ins, 1);

        let dc: Value = serde_json::from_str(&fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        assert_eq!(tracks[0]["segments"][0]["common_keyframes"].as_array().unwrap().len(), 2);
        assert_eq!(tracks[11]["segments"].as_array().unwrap().len(), 1);
        assert_eq!(tracks[12]["segments"].as_array().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn export_supports_multimood_bgm_and_jcut_preroll() {
        let base = std::env::temp_dir().join("cinecore_export_multimood_jcut_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let vid = base.join("clip_with_audio.mp4");
        let bgm_funny = base.join("bgm_funny.wav");
        let bgm_tense = base.join("bgm_tense.wav");
        assert!(Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=green:s=320x180:r=24:d=4",
                "-f", "lavfi", "-i", "sine=frequency=520:sample_rate=44100:duration=4",
                "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac",
            ])
            .arg(&vid).status().unwrap().success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=44100:duration=5", "-c:a", "pcm_s16le"])
            .arg(&bgm_funny).status().unwrap().success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=180:sample_rate=44100:duration=5", "-c:a", "pcm_s16le"])
            .arg(&bgm_tense).status().unwrap().success());

        let mk_a = |id: &str| MediaAtom {
            atom_id: id.into(), source_id: id.into(), source_title: id.into(),
            uri: vid.to_string_lossy().to_string(), kind: "video".into(), phase: "now".into(),
            start_ms: 1000, end_ms: 4000, width: 1280, height: 720, luma: 0.5, motion_energy: 0.2,
            shot_size: ShotSize::MS, has_lip_flap: false, transcript: "".into(), action_caption: "".into(),
            phash: format!("{:016x}", id.len()), clean: true, tags: vec![], embedding: vec![1.0],
            thumb_path: "".into(), crop_zoom: 1.0, has_corner_bug: false, letterbox_ratio: 0.0,
            scene_id: "".into(), characters: vec![], dense_labels: vec![], virtual_url: None, scene_card: None,
            ..Default::default()
        };
        let mut n1 = StoryNode {
            id: 1, start_ms: 0, end_ms: 3000, narration: "Haha joke setup.".into(),
            tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Funny,
            ..Default::default()
        };
        n1.intent = cinecore_ir::DirectorIntent::UpbeatFun;
        let mut n2 = StoryNode {
            id: 2, start_ms: 3000, end_ms: 6000, narration: "Then the storm hit.".into(),
            tier: BeatTier::Hero, media_mode: MediaMode::Film, mood: Mood::Tense,
            ..Default::default()
        };
        n2.j_cut_ms = 1000;

        let mut bgm_map = HashMap::new();
        bgm_map.insert("funny".to_string(), bgm_funny.to_string_lossy().to_string());
        bgm_map.insert("tense".to_string(), bgm_tense.to_string_lossy().to_string());

        let tl = SolvedTimeline {
            project_name: "MultiMoodJCut".into(),
            video_title: "Test".into(),
            cartridge_name: "top15_docu".into(),
            bgm_path: bgm_funny.to_string_lossy().to_string(),
            bgm_by_mood: bgm_map,
            nodes: vec![
                SolvedNode { node: n1, chosen_atom_id: Some("a1".into()), top_candidates: vec![], ..Default::default() },
                SolvedNode { node: n2, chosen_atom_id: Some("a2".into()), top_candidates: vec![], ..Default::default() },
            ],
            ..Default::default()
        };
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![mk_a("a1"), mk_a("a2")], ..Default::default() };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu","bgm_volume":0.16}"#).unwrap();
        let res = export_capcut_v9(&tl, &vault, &spec, &base.join("overlays"), Some(&base.join("drafts")), Some("MultiMoodDraft"), false, true).unwrap();

        let dc: Value = serde_json::from_str(&fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        let a2_segs = tracks[7]["segments"].as_array().unwrap();
        let distinct_bgm_mats: std::collections::HashSet<&str> = a2_segs
            .iter()
            .filter_map(|s| s["material_id"].as_str())
            .collect();
        assert_eq!(distinct_bgm_mats.len(), 2, "Multi-mood BGM should emit 2 distinct audio materials!");

        let a3_segs = tracks[8]["segments"].as_array().unwrap();
        assert!(
            a3_segs.iter().any(|s| s["target_timerange"]["start"].as_u64() == Some(2_000_000)),
            "Expected J-Cut pre-roll starting at 2.0s (1.0s before 3.0s cut)"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn v5_skips_newspaper_card_when_html_overlay_covers_same_beat() {
        use cinecore_gfx::{GfxStats, HtmlGfxCue, NewspaperCardCue};

        let base = std::env::temp_dir().join("cinecore_export_v5_dedup_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let img = base.join("frame.jpg");
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=navy:s=320x180:d=1", "-frames:v", "1"])
            .arg(&img)
            .status()
            .unwrap()
            .success());
        let ov_card = base.join("news_card.mp4");
        let ov_html = base.join("html_gfx.mp4");
        for ov in [&ov_card, &ov_html] {
            assert!(Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=320x180:r=24:d=3", "-c:v", "libx264", "-preset", "ultrafast"])
                .arg(ov)
                .status()
                .unwrap()
                .success());
        }

        let atom = MediaAtom {
            atom_id: "p1".into(), source_id: "p1".into(), source_title: "P1".into(),
            uri: img.to_string_lossy().to_string(), kind: "photo".into(), phase: "now".into(),
            start_ms: 0, end_ms: 4000, width: 1920, height: 1080, luma: 0.4, motion_energy: 0.0,
            shot_size: ShotSize::MS, clean: true, ..Default::default()
        };
        let n1 = StoryNode { id: 1, start_ms: 0, end_ms: 4000, narration: "Evidence.".into(), tier: BeatTier::Hero, ..Default::default() };
        let tl = SolvedTimeline {
            project_name: "V5Dedup".into(), video_title: "V5Dedup".into(), cartridge_name: "top15_docu".into(),
            nodes: vec![SolvedNode { node: n1, chosen_atom_id: Some("p1".into()), ..Default::default() }],
            ..Default::default()
        };
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![atom], ..Default::default() };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
        let gfx = MotionGfxPlan {
            project_name: "V5Dedup".into(),
            punch_ins: vec![],
            kinetic_callouts: vec![],
            split_screens: vec![],
            newspaper_cards: vec![NewspaperCardCue {
                beat_id: 1, start_ms: 0, duration_ms: 3000, domain: "bbc.com".into(), headline: "Test".into(),
                published_date: "".into(), snippet: "".into(), highlight_phrase: "".into(),
                rendered_path: ov_card.to_string_lossy().to_string(),
            }],
            html_overlays: vec![HtmlGfxCue {
                beat_id: 1, start_ms: 0, duration_ms: 3000, html_path: "".into(),
                transparent: false, rendered_path: ov_html.to_string_lossy().to_string(),
            }],
            stats: GfxStats { total_punch_ins: 0, total_kinetic_callouts: 0, total_split_screens: 0, total_newspaper_cards: 1, visual_interrupts_per_min: 15.0 },
        };
        let res = export_capcut_v9_full(
            &tl, &vault, &spec, &base.join("overlays"), Some(&base.join("drafts")), Some("V5DedupDraft"),
            false, true, None, Some(&gfx),
        ).unwrap();
        assert_eq!(res.gfx_overlays, 1);
        let dc: Value = serde_json::from_str(&fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let v5_segs = dc["tracks"].as_array().unwrap()[11]["segments"].as_array().unwrap();
        assert_eq!(v5_segs.len(), 1);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a1_voiceover_splits_around_breathing_pauses() {
        let base = std::env::temp_dir().join("cinecore_export_breath_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let img = base.join("frame.jpg");
        let voice = base.join("voice.wav");
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=navy:s=320x180:d=1", "-frames:v", "1"])
            .arg(&img)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-ar", "16000", "-ac", "1"])
            .arg(&voice)
            .status()
            .unwrap()
            .success());

        let atom1 = MediaAtom {
            atom_id: "p1".into(), source_id: "p1".into(), source_title: "P1".into(),
            uri: img.to_string_lossy().to_string(), kind: "photo".into(), phase: "now".into(),
            start_ms: 0, end_ms: 8000, width: 1920, height: 1080, luma: 0.4, motion_energy: 0.0,
            shot_size: ShotSize::MS, clean: true, ..Default::default()
        };
        let atom2 = MediaAtom {
            atom_id: "p2".into(), source_id: "p2".into(), source_title: "P2".into(),
            uri: img.to_string_lossy().to_string(), kind: "photo".into(), phase: "now".into(),
            start_ms: 0, end_ms: 8000, width: 1920, height: 1080, luma: 0.4, motion_energy: 0.0,
            shot_size: ShotSize::WS, clean: true, ..Default::default()
        };
        let n1 = StoryNode { id: 1, start_ms: 0, end_ms: 3000, narration: "Intro.".into(), ..Default::default() };
        let n2 = StoryNode {
            id: 2, start_ms: 3000, end_ms: 7000,
            pre_pause_ms: 1000, narration: "Dramatic reveal.".into(), tier: BeatTier::Hero, ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "BreathTest".into(), video_title: "BreathTest".into(), cartridge_name: "top15_docu".into(),
            voice_path: voice.to_string_lossy().to_string(),
            nodes: vec![
                SolvedNode { node: n1, chosen_atom_id: Some("p1".into()), ..Default::default() },
                SolvedNode { node: n2, chosen_atom_id: Some("p2".into()), ..Default::default() },
            ],
            ..Default::default()
        };
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![atom1, atom2], ..Default::default() };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();

        let res = export_capcut_v9_full_opts(
            &tl, &vault, &spec, &base.join("overlays"), Some(&base.join("drafts")), Some("BreathDraft"),
            false, false, None, None, false,
        ).unwrap();
        let dc: Value = serde_json::from_str(&fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        let a1 = tracks.iter().find(|t| t["name"] == "A1_Voiceover").unwrap()["segments"].as_array().unwrap();
        assert_eq!(a1.len(), 2);
        assert_eq!(a1[0]["target_timerange"]["start"], 0);
        assert_eq!(a1[1]["target_timerange"]["start"], 4_000_000);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_export_curve_speed_and_foley_track() {
        let base = std::env::temp_dir().join("cinecore_export_v7_curve_foley");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let vid = base.join("clip.mp4");
        assert!(Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=blue:s=640x360:d=5:r=24",
                "-c:v", "libx264", "-preset", "ultrafast",
            ])
            .arg(&vid)
            .status()
            .unwrap()
            .success());

        let atom = MediaAtom {
            atom_id: "v1".into(),
            source_id: "v1".into(),
            source_title: "radar cockpit scan".into(),
            uri: vid.to_string_lossy().to_string(),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: 0,
            end_ms: 5000,
            width: 640,
            height: 360,
            shot_size: ShotSize::MS,
            clean: true,
            ..Default::default()
        };
        let n1 = StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            narration: "Radar signal flickered in the cockpit.".into(),
            visual_cue: "radar screen cockpit".into(),
            tier: BeatTier::Hero,
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "CurveFoley".into(),
            video_title: "CurveFoley".into(),
            cartridge_name: "top15_docu".into(),
            nodes: vec![SolvedNode {
                node: n1,
                chosen_atom_id: Some("v1".into()),
                speed_profile: SpeedProfile::ImpactSlowMo,
                best_in_offset_ms: 500,
                ..Default::default()
            }],
            ..Default::default()
        };
        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![atom],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
        let res = export_capcut_v9_studio(
            &tl,
            &vault,
            &spec,
            &base.join("overlays"),
            Some(&base.join("drafts")),
            Some("CurveFoleyDraft"),
            false,
            true,
            None,
            None,
            &CapCutExportOptions::default(),
        )
        .unwrap();

        let dc: Value = serde_json::from_str(
            &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
        )
        .unwrap();
        let speeds = dc["materials"]["speeds"].as_array().unwrap();
        assert!(speeds.iter().any(|s| {
            s["mode"] == 1
                && s["curve_speed"]["name"] == "ImpactSlowMo"
                && s["curve_speed"]["speed_points"].as_array().map(|p| p.len() == 4).unwrap_or(false)
        }));
        let tracks = dc["tracks"].as_array().unwrap();
        let a3 = tracks.iter().find(|t| t["name"] == "A3_TransitionSFX").unwrap()["segments"]
            .as_array()
            .unwrap();
        assert!(!a3.is_empty(), "Expected diegetic foley cue on A3_TransitionSFX");
        assert!(base.join("overlays").join("foley_pack").join("foley_radar_sonar.wav").is_file());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_v9_vertical_export_pro_overlays_and_kinetic_captions_track() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base = env::temp_dir().join(format!("cinecore_v9_exp_{uniq}"));
        fs::create_dir_all(&base).unwrap();
        let vid = base.join("v.mp4");
        assert!(Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=navy:s=720x1280:d=3:r=24",
                "-c:v", "libx264", "-preset", "ultrafast",
            ])
            .arg(&vid)
            .status()
            .unwrap()
            .success());

        let atom = MediaAtom {
            atom_id: "v1".into(),
            source_id: "v1".into(),
            source_title: "vertical test".into(),
            uri: vid.to_string_lossy().to_string(),
            kind: "video".into(),
            phase: "now".into(),
            start_ms: 0,
            end_ms: 3000,
            width: 720,
            height: 1280,
            shot_size: ShotSize::MS,
            clean: true,
            ..Default::default()
        };
        let n1 = StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 1400,
            narration: "Luật đầu tiên trong thị trấn.".into(),
            lower_third_label: "QUY TẮC 01".into(),
            overlay_elements: vec![cinecore_ir::OverlayElementSpec {
                template: "counter_ticker".into(),
                data: serde_json::json!({ "label": "SỐ NGƯỜI", "from": 0, "to": 100 }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let tl = SolvedTimeline {
            project_name: "Shorts916".into(),
            video_title: "Shorts916".into(),
            cartridge_name: "top15_docu".into(),
            aspect_ratio: "9:16".into(),
            nodes: vec![SolvedNode {
                node: n1,
                chosen_atom_id: Some("v1".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![atom],
            ..Default::default()
        };
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"top15_docu"}"#).unwrap();
        let res = export_capcut_v9_studio(
            &tl,
            &vault,
            &spec,
            &base.join("overlays"),
            Some(&base.join("drafts")),
            Some("Shorts916Draft"),
            false,
            true,
            None,
            None,
            &CapCutExportOptions {
                aspect_ratio: "9:16".into(),
                theme: "high_energy".into(),
                pro_overlays: true,
                kinetic_captions: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dc: Value = serde_json::from_str(
            &fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(dc["canvas_config"]["width"], 1080);
        assert_eq!(dc["canvas_config"]["height"], 1920);
        assert_eq!(dc["canvas_config"]["ratio"], "9:16");
        let tracks = dc["tracks"].as_array().unwrap();
        let v5 = tracks.iter().find(|t| t["name"] == "V5_MotionGfxOverlay").unwrap()["segments"]
            .as_array()
            .unwrap();
        let v6 = tracks.iter().find(|t| t["name"] == "V6_KineticCaptions").unwrap()["segments"]
            .as_array()
            .unwrap();
        assert!(!v5.is_empty(), "Expected pro overlay WebM on V5_MotionGfxOverlay");
        assert!(!v6.is_empty(), "Expected kinetic caption WebM on V6_KineticCaptions");
        let _ = fs::remove_dir_all(&base);
    }
}

#![recursion_limit = "256"]

use anyhow::{bail, Result};
use cinecore_ir::{BeatTier, CartridgeSpec, MediaAtom, SolvedTimeline, VaultStore};
use cinecore_vault::probe_media;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::env;
use std::f64::consts::PI;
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

    let sfx = pack_dir.join("whoosh_transition.wav");
    if !sfx.is_file() {
        write_whoosh_wav(&sfx, 0.55, 44100)?;
    }

    let mut map = HashMap::new();
    map.insert("vignette", vignette);
    map.insert("grain", grain);
    map.insert("watermark", watermark);
    map.insert("sfx", sfx);
    Ok(map)
}

fn write_whoosh_wav(out: &Path, duration_s: f64, sample_rate: u32) -> Result<()> {
    let n_samples = (duration_s * sample_rate as f64) as usize;
    let mut lp1 = 0.0f64;
    let mut lp2 = 0.0f64;
    let mut seed: u64 = 0x5EED_101;
    let mut pcm = Vec::with_capacity(n_samples * 2);

    for i in 0..n_samples {
        let t = i as f64 / (n_samples.saturating_sub(1).max(1)) as f64;
        let env = (PI * t).sin().powf(1.7);
        let cutoff = 0.02 + 0.14 * (PI * t).sin();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let white = ((seed as f64 / u64::MAX as f64) * 2.0) - 1.0;
        lp1 += cutoff * (white - lp1);
        lp2 += cutoff * (lp1 - lp2);
        let val = (lp2 * env * 1.8).clamp(-1.0, 1.0);
        let sample = (val * 22000.0) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }

    let data_len = pcm.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut buf = Vec::with_capacity(44 + pcm.len());
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(&pcm);
    fs::write(out, buf)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CapCutExportResult {
    pub draft_dir: PathBuf,
    pub timeline_id: String,
    pub total_duration_ms: u64,
    pub v1_segments: usize,
    pub transitions: usize,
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

fn make_speed() -> Value { json!({ "id": new_id(), "type": "speed", "mode": 0, "speed": 1.0, "curve_speed": null }) }
fn make_scm() -> Value { json!({ "id": new_id(), "type": "", "audio_channel_mapping": 0, "is_config_open": false }) }
fn make_vocal() -> Value { json!({ "id": new_id(), "type": "vocal_separation", "choice": 0, "production_path": "", "time_range": null }) }
fn make_color() -> Value { json!({ "id": new_id(), "type": "material_color", "gradient_angle": 90.0, "gradient_colors": [], "gradient_percents": [], "gradient_type": "", "is_color_gradient": false, "solid_color": "" }) }
fn make_canvas(blur: Option<f64>) -> Value {
    match blur {
        Some(b) => json!({ "id": new_id(), "type": "canvas_blur", "blur": b, "color": "", "image": "", "image_name": "", "source_platform": 0 }),
        None => json!({ "id": new_id(), "type": "canvas_color", "blur": 0.0, "color": "#00000000", "image": "", "image_name": "", "source_platform": 0 }),
    }
}

fn make_ken_burns_keyframes(dur_us: u64, zoom_in: bool, base_scale: f64) -> Vec<Value> {
    let s0 = if zoom_in { 1.02 * base_scale } else { 1.11 * base_scale };
    let s1 = if zoom_in { 1.11 * base_scale } else { 1.02 * base_scale };
    vec![
        json!({
            "id": new_id(),
            "property_type": "KFTypeScaleX",
            "keyframe_list": [
                { "id": new_id(), "time_offset": 0, "values": [s0], "curveType": "Line", "left_control": { "x": 0.0, "y": 0.0 }, "right_control": { "x": 0.0, "y": 0.0 }, "string_value": "" },
                { "id": new_id(), "time_offset": dur_us, "values": [s1], "curveType": "Line", "left_control": { "x": 0.0, "y": 0.0 }, "right_control": { "x": 0.0, "y": 0.0 }, "string_value": "" }
            ]
        }),
        json!({
            "id": new_id(),
            "property_type": "KFTypeScaleY",
            "keyframe_list": [
                { "id": new_id(), "time_offset": 0, "values": [s0], "curveType": "Line", "left_control": { "x": 0.0, "y": 0.0 }, "right_control": { "x": 0.0, "y": 0.0 }, "string_value": "" },
                { "id": new_id(), "time_offset": dur_us, "values": [s1], "curveType": "Line", "left_control": { "x": 0.0, "y": 0.0 }, "right_control": { "x": 0.0, "y": 0.0 }, "string_value": "" }
            ]
        }),
    ]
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
    json!({
        "id": new_id(), "material_id": mat_id,
        "source_timerange": { "start": ss, "duration": sd },
        "target_timerange": { "start": ts, "duration": td },
        "render_timerange": { "start": 0, "duration": 0 },
        "desc": "", "state": 0, "speed": 1.0, "is_loop": false, "is_tone_modify": false, "reverse": false,
        "intensifies_audio": false, "cartoon": false, "volume": vol, "last_nonzero_volume": 1.0,
        "clip": { "scale": { "x": scale, "y": scale }, "rotation": 0.0, "transform": { "x": 0.0, "y": 0.0 }, "flip": { "vertical": false, "horizontal": false }, "alpha": alpha },
        "uniform_scale": { "on": true, "value": scale }, "extra_material_refs": refs, "render_index": 0,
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
    let _audit = validate_solved_timeline(tl, vault, strict)?;
    let atom_map: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let overlays = ensure_default_overlays(overlays_dir, &tl.watermark_label)?;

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

    let mut attach_visual_refs = |blur: Option<f64>| -> Vec<String> {
        let sp = make_speed();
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
        refs
    };

    let mut v1_segs: Vec<Value> = Vec::new();
    let mut v2_grain_segs: Vec<Value> = Vec::new();
    let mut v3_vig_segs: Vec<Value> = Vec::new();
    let mut v4_wm_segs: Vec<Value> = Vec::new();
    let mut t1_segs: Vec<Value> = Vec::new();
    let mut t2_segs: Vec<Value> = Vec::new();
    let mut a1_segs: Vec<Value> = Vec::new();
    let mut a2_segs: Vec<Value> = Vec::new();
    let mut a3_segs: Vec<Value> = Vec::new();

    let mut total_end_us = 0u64;
    let mut prev_was_photo = false;
    let mut prev_seg_dur = 0u64;
    let mut photo_idx = 0usize;

    for sn in &tl.nodes {
        let n = &sn.node;
        let start_us = n.start_ms * MS_TO_US;
        let dur_us = (n.duration_ms() * MS_TO_US).max(500_000);
        total_end_us = total_end_us.max(start_us + dur_us);

        let Some(aid) = &sn.chosen_atom_id else {
            bail!("Node {} has no chosen_atom_id", n.id);
        };
        let atom = atom_map[aid.as_str()];
        let is_photo = atom.is_photo();
        let (mat_id, mat_dur_us, w, h, _) = get_or_add_visual(Path::new(&atom.uri), is_photo)?;

        let aspect = if h > 0 { w as f64 / h as f64 } else { 1.77 };
        let refs = attach_visual_refs(if aspect < 1.65 { Some(0.62) } else { None });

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

        let src_start = if is_photo {
            0
        } else {
            (atom.start_ms * MS_TO_US).min(mat_dur_us.saturating_sub(dur_us.min(mat_dur_us)))
        };
        let src_dur = if is_photo { dur_us } else { dur_us.min(mat_dur_us.saturating_sub(src_start)).max(500_000) };
        let vol = compute_v1_segment_volume(n.tier, is_photo, cartridge);
        let base_scale = (atom.crop_zoom as f64).clamp(1.0, 1.34);
        let keyframes = if is_photo {
            let kf = make_ken_burns_keyframes(dur_us, photo_idx % 2 == 0, base_scale);
            photo_idx += 1;
            kf
        } else {
            Vec::new()
        };

        v1_segs.push(make_video_segment(&mat_id, start_us, dur_us, src_start, src_dur, vol, 1.0, base_scale, keyframes, refs));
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

        if cartridge.show_lower_thirds && !n.lower_third_label.is_empty() && !n.is_section_start {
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
            let refs = attach_visual_refs(None);
            v2_grain_segs.push(make_video_segment(&gid, cursor, chunk, 0, chunk, 0.0, cartridge.grain_opacity, 1.0, Vec::new(), refs));
            cursor += chunk;
        }
    }
    if total_end_us > 0 && cartridge.vignette_opacity > 0.01 {
        let (vid, _, _, _, _) = get_or_add_visual(&overlays["vignette"], true)?;
        let refs = attach_visual_refs(None);
        v3_vig_segs.push(make_video_segment(&vid, 0, total_end_us, 0, total_end_us, 0.0, cartridge.vignette_opacity, 1.0, Vec::new(), refs));
    }
    if total_end_us > 0 && cartridge.watermark_opacity > 0.01 {
        let (wid, _, _, _, _) = get_or_add_visual(&overlays["watermark"], true)?;
        let refs = attach_visual_refs(None);
        v4_wm_segs.push(make_video_segment(&wid, 0, total_end_us, 0, total_end_us, 0.0, cartridge.watermark_opacity, 1.0, Vec::new(), refs));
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

    if !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file() {
        let vp = Path::new(&tl.voice_path);
        let vdur = probe_media(vp)?.duration_ms * MS_TO_US;
        let amat = make_audio_material(vp, vdur);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        let refs = attach_audio_refs();
        a1_segs.push(make_audio_segment(&aid, 0, vdur, 0, 1.0, refs));
        total_end_us = total_end_us.max(vdur);
    }
    if total_end_us > 0 && !tl.bgm_path.is_empty() && Path::new(&tl.bgm_path).is_file() {
        let bp = Path::new(&tl.bgm_path);
        let bdur = probe_media(bp)?.duration_ms.max(1000) * MS_TO_US;
        let amat = make_audio_material(bp, bdur);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);

        // Voice-aware audio ducking per node while sliding src_start continuously
        let mut cursor = 0u64;
        for sn in &tl.nodes {
            let n = &sn.node;
            let ns = n.start_ms * MS_TO_US;
            let nd = (n.duration_ms() * MS_TO_US).max(500_000);
            if ns > cursor {
                let mut g = cursor;
                while g < ns {
                    let src_s = g % bdur;
                    let chunk = (ns - g).min(bdur - src_s);
                    let refs = attach_audio_refs();
                    a2_segs.push(make_audio_segment(&aid, g, chunk, src_s, (cartridge.bgm_volume * 1.35).min(0.32), refs));
                    g += chunk;
                }
            }
            let vol = if n.tier == BeatTier::Quote {
                (cartridge.bgm_volume * 0.40).max(0.03)
            } else if n.narration.trim().is_empty() || n.is_title_card {
                (cartridge.bgm_volume * 1.35).min(0.32)
            } else {
                cartridge.bgm_volume
            };
            let mut cur = ns;
            let end_u = ns + nd;
            while cur < end_u {
                let src_s = cur % bdur;
                let chunk = (end_u - cur).min(bdur - src_s);
                let refs = attach_audio_refs();
                a2_segs.push(make_audio_segment(&aid, cur, chunk, src_s, vol, refs));
                cur += chunk;
            }
            cursor = cursor.max(end_u);
        }
        while cursor < total_end_us {
            let src_s = cursor % bdur;
            let chunk = (total_end_us - cursor).min(bdur - src_s);
            let refs = attach_audio_refs();
            a2_segs.push(make_audio_segment(&aid, cursor, chunk, src_s, (cartridge.bgm_volume * 1.35).min(0.32), refs));
            cursor += chunk;
        }
    }
    if cartridge.show_section_titles && overlays["sfx"].is_file() {
        let sp = &overlays["sfx"];
        let sdur = probe_media(sp)?.duration_ms.max(300) * MS_TO_US;
        let amat = make_audio_material(sp, sdur);
        let aid = amat["id"].as_str().unwrap().to_string();
        audio_mats.push(amat);
        for sn in &tl.nodes {
            if sn.node.is_section_start {
                let start_us = sn.node.start_ms * MS_TO_US;
                let use_dur = sdur.min((sn.node.duration_ms() * MS_TO_US).max(300_000));
                let refs = attach_audio_refs();
                a3_segs.push(make_audio_segment(&aid, start_us, use_dur, 0, 0.35, refs));
            }
        }
    }

    let tracks = vec![
        json!({ "id": new_id(), "name": "V1_MainFootage", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v1_segs }),
        json!({ "id": new_id(), "name": "V2_FilmGrain", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v2_grain_segs }),
        json!({ "id": new_id(), "name": "V3_Vignette", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v3_vig_segs }),
        json!({ "id": new_id(), "name": "V4_Watermark", "type": "video", "flag": 0, "attribute": 0, "is_default_name": false, "segments": v4_wm_segs }),
        json!({ "id": new_id(), "name": "T1_TitlesAndSections", "type": "text", "flag": 0, "attribute": 0, "is_default_name": false, "segments": t1_segs }),
        json!({ "id": new_id(), "name": "T2_LowerThirds", "type": "text", "flag": 0, "attribute": 0, "is_default_name": false, "segments": t2_segs }),
        json!({ "id": new_id(), "name": "A1_Voiceover", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a1_segs }),
        json!({ "id": new_id(), "name": "A2_BackgroundMusic", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a2_segs }),
        json!({ "id": new_id(), "name": "A3_TransitionSFX", "type": "audio", "flag": 0, "attribute": 0, "is_default_name": false, "segments": a3_segs }),
    ];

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
        "canvas_config": { "width": 1920, "height": 1080, "ratio": "original" },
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_beat_preserves_film_audio_while_broll_mutes() {
        let mut cart: CartridgeSpec = serde_json::from_str(r#"{"name":"t"}"#).unwrap();
        cart.quote_volume = 0.95;
        assert!((compute_v1_segment_volume(BeatTier::Quote, false, &cart) - 0.95).abs() < 1e-6);
        assert_eq!(compute_v1_segment_volume(BeatTier::Quote, true, &cart), 0.0);
        assert_eq!(compute_v1_segment_volume(BeatTier::Broll, false, &cart), 0.0);
        assert_eq!(compute_v1_segment_volume(BeatTier::Hero, false, &cart), 0.0);
    }
}

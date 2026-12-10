use crate::{cosine_sim_f32, map_srt_to_window, probe_media, python_gpu_exe, transcribe_voice_to_srt};
use anyhow::{bail, Context, Result};
use cinecore_ir::{
    parse_srt, FilmScene, FilmStoryBible, MediaAtom, QuoteHighlight, ShotSize, SrtCue, VaultStore,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

fn format_mm_ss(ms: u64) -> String {
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

fn clean_file_stem(uri: &str) -> String {
    Path::new(uri)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("source")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

/// Pure Rust greedy cosine clustering over CU/MS visual embeddings to identify recurring characters.
pub fn cluster_subjects(atoms: &mut [MediaAtom], sim_threshold: f32, min_cluster_size: usize, max_clusters: usize) -> HashMap<String, String> {
    let candidates: Vec<usize> = atoms
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.clean
                && !a.is_photo()
                && !a.embedding.is_empty()
                && matches!(a.shot_size, ShotSize::CU | ShotSize::MS)
        })
        .map(|(i, _)| i)
        .collect();

    struct Cluster {
        centroid: Vec<f32>,
        members: Vec<usize>,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for idx in candidates {
        let emb = &atoms[idx].embedding;
        let mut best_c = None;
        let mut best_sim = sim_threshold;
        for (c_i, cl) in clusters.iter().enumerate() {
            let s = cosine_sim_f32(emb, &cl.centroid);
            if s >= best_sim {
                best_sim = s;
                best_c = Some(c_i);
            }
        }
        if let Some(ci) = best_c {
            let cl = &mut clusters[ci];
            let n = cl.members.len() as f32;
            for (d, val) in cl.centroid.iter_mut().enumerate() {
                if d < emb.len() {
                    *val = (*val * n + emb[d]) / (n + 1.0);
                }
            }
            let norm: f32 = cl.centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for val in &mut cl.centroid {
                    *val /= norm;
                }
            }
            cl.members.push(idx);
        } else {
            clusters.push(Cluster {
                centroid: emb.clone(),
                members: vec![idx],
            });
        }
    }

    clusters.retain(|c| c.members.len() >= min_cluster_size);
    clusters.sort_by(|a, b| b.members.len().cmp(&a.members.len()));
    clusters.truncate(max_clusters);

    let mut char_map = HashMap::new();
    for (k, cl) in clusters.into_iter().enumerate() {
        let label = format!("CHAR_{:02}", k + 1);
        char_map.insert(label.clone(), format!("Unlabeled Character {:02}", k + 1));
        for a_idx in cl.members {
            if !atoms[a_idx].characters.contains(&label) {
                atoms[a_idx].characters.push(label.clone());
            }
        }
    }
    char_map
}

/// Pure Rust hierarchical scene segmentation combining visual continuity jumps, gaps, and SRT quotes.
pub fn segment_atoms_into_scenes(
    atoms: &mut [MediaAtom],
    srt_by_uri: &HashMap<String, Vec<SrtCue>>,
    max_scenes: usize,
) -> Vec<FilmScene> {
    let mut by_source: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, a) in atoms.iter().enumerate() {
        if a.clean && !a.is_photo() {
            by_source.entry(a.source_id.clone()).or_default().push(idx);
        }
    }

    let mut src_keys: Vec<String> = by_source.keys().cloned().collect();
    src_keys.sort();

    // Estimate target max atoms/scene if max_scenes is tight
    let total_vid_atoms: usize = by_source.values().map(Vec::len).sum();
    let max_atoms_per_scene = if max_scenes > 0 && total_vid_atoms > max_scenes * 8 {
        (total_vid_atoms / max_scenes).clamp(8, 22)
    } else {
        12
    };

    let mut raw_groups: Vec<(String, Vec<usize>)> = Vec::new();
    for src_id in src_keys {
        let mut idxs = by_source.remove(&src_id).unwrap_or_default();
        idxs.sort_by_key(|&i| atoms[i].start_ms);
        if idxs.is_empty() {
            continue;
        }
        let mut cur_group: Vec<usize> = vec![idxs[0]];
        for &a_idx in idxs.iter().skip(1) {
            let prev_idx = *cur_group.last().unwrap();
            let first_idx = cur_group[0];
            let gap_ms = atoms[a_idx].start_ms.saturating_sub(atoms[prev_idx].end_ms);
            let span_ms = atoms[a_idx].end_ms.saturating_sub(atoms[first_idx].start_ms);
            let vis_sim = cosine_sim_f32(&atoms[prev_idx].embedding, &atoms[a_idx].embedding);
            let visual_cut = !atoms[prev_idx].embedding.is_empty()
                && !atoms[a_idx].embedding.is_empty()
                && cur_group.len() >= 3
                && vis_sim < 0.62;

            if cur_group.len() >= max_atoms_per_scene || span_ms >= 75_000 || gap_ms > 12_000 || visual_cut {
                raw_groups.push((src_id.clone(), cur_group));
                cur_group = vec![a_idx];
            } else {
                cur_group.push(a_idx);
            }
        }
        if !cur_group.is_empty() {
            raw_groups.push((src_id, cur_group));
        }
    }

    // Sort globally by source_id + start_ms and assign scene_001..scene_N
    let mut scenes = Vec::with_capacity(raw_groups.len());
    for (s_idx, (src_id, atom_indices)) in raw_groups.into_iter().enumerate() {
        let scene_id = format!("scene_{:03}", s_idx + 1);
        let start_ms = atom_indices.iter().map(|&i| atoms[i].start_ms).min().unwrap_or(0);
        let end_ms = atom_indices.iter().map(|&i| atoms[i].end_ms).max().unwrap_or(start_ms);
        let uri = atoms[atom_indices[0]].uri.clone();

        let mut chars_seen: Vec<String> = Vec::new();
        let mut atom_ids: Vec<String> = Vec::new();
        for &i in &atom_indices {
            atoms[i].scene_id = scene_id.clone();
            atom_ids.push(atoms[i].atom_id.clone());
            for ch in &atoms[i].characters {
                if !chars_seen.contains(ch) {
                    chars_seen.push(ch.clone());
                }
            }
        }

        let mut dialogue_parts: Vec<String> = Vec::new();
        let mut quotes: Vec<QuoteHighlight> = Vec::new();
        if let Some(cues) = srt_by_uri.get(&uri) {
            for c in cues {
                if c.end_ms > start_ms && c.start_ms < end_ms {
                    let t = c.text.trim();
                    if !t.is_empty() {
                        dialogue_parts.push(t.to_string());
                        let cdur = c.end_ms.saturating_sub(c.start_ms);
                        if (1800..=5500).contains(&cdur) && quotes.len() < 3 && t.len() >= 8 {
                            quotes.push(QuoteHighlight {
                                start_ms: c.start_ms,
                                end_ms: c.end_ms,
                                text: t.to_string(),
                                speaker: chars_seen.first().cloned().unwrap_or_default(),
                            });
                        }
                    }
                }
            }
        } else {
            for &i in &atom_indices {
                let t = atoms[i].transcript.trim();
                if !t.is_empty() && !dialogue_parts.iter().any(|p| p == t) {
                    dialogue_parts.push(t.to_string());
                }
            }
        }

        scenes.push(FilmScene {
            scene_id,
            source_id: src_id,
            start_ms,
            end_ms,
            location_hint: String::new(),
            characters: chars_seen,
            srt_dialogue: dialogue_parts.join(" | "),
            summary: String::new(),
            emotional_tone: "neutral".to_string(),
            quote_highlights: quotes,
            atom_ids,
            keyframe_sheet_path: String::new(),
        });
    }
    scenes
}

fn render_storyboard_sheets(
    bible: &mut FilmStoryBible,
    vault: &VaultStore,
    sheets_dir: &Path,
) -> Result<()> {
    fs::create_dir_all(sheets_dir)?;
    let atom_thumbs: HashMap<&str, &str> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a.thumb_path.as_str()))
        .collect();

    let mut scene_rows = Vec::new();
    for sc in &bible.scenes {
        let mut thumbs: Vec<String> = Vec::new();
        let n = sc.atom_ids.len();
        if n > 0 {
            let pick_indices = [0, n / 3, (2 * n) / 3, n.saturating_sub(1)];
            let mut seen = HashSet::new();
            for pi in pick_indices {
                let aid = &sc.atom_ids[pi];
                if let Some(&tp) = atom_thumbs.get(aid.as_str()) {
                    if !tp.is_empty() && Path::new(tp).is_file() && seen.insert(aid.clone()) {
                        thumbs.push(tp.to_string());
                    }
                }
            }
        }
        scene_rows.push(serde_json::json!({
            "scene_id": sc.scene_id,
            "source_id": sc.source_id,
            "time_range": format!("{} - {}", format_mm_ss(sc.start_ms), format_mm_ss(sc.end_ms)),
            "chars": sc.characters.join(", "),
            "dialogue": sc.srt_dialogue.chars().take(160).collect::<String>(),
            "thumbs": thumbs,
        }));
    }

    let mut char_rows = Vec::new();
    let mut char_keys: Vec<String> = bible.character_map.keys().cloned().collect();
    char_keys.sort();
    for ck in char_keys {
        let mut thumbs = Vec::new();
        for a in &vault.atoms {
            if a.characters.contains(&ck) && !a.thumb_path.is_empty() && Path::new(&a.thumb_path).is_file() {
                thumbs.push(a.thumb_path.clone());
                if thumbs.len() >= 4 {
                    break;
                }
            }
        }
        if !thumbs.is_empty() {
            char_rows.push(serde_json::json!({
                "char_id": ck,
                "name": bible.character_map.get(&ck).cloned().unwrap_or_default(),
                "thumbs": thumbs,
            }));
        }
    }

    let spec = serde_json::json!({
        "film_title": bible.film_title,
        "scenes": scene_rows,
        "characters": char_rows,
        "sheets_dir": sheets_dir.to_string_lossy().to_string(),
    });
    let spec_path = sheets_dir.join("_render_spec.json");
    let map_out_path = sheets_dir.join("_sheet_map.json");
    fs::write(&spec_path, serde_json::to_string_pretty(&spec)?)?;

    // Minimal PIL sheet compositor
    let py_script = r#"
import json, math, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

spec = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
out_map = Path(sys.argv[2])
sdir = Path(spec['sheets_dir'])

def pick_font(candidates, size):
    for fp in candidates:
        if Path(fp).is_file():
            try:
                return ImageFont.truetype(fp, size)
            except Exception:
                pass
    return ImageFont.load_default()

font_b = pick_font([
    'C:/Windows/Fonts/msyhbd.ttc',
    'C:/Windows/Fonts/msyh.ttc',
    'C:/Windows/Fonts/simhei.ttf',
    'C:/Windows/Fonts/arialbd.ttf',
    'C:/Windows/Fonts/arial.ttf',
], 15)
font_s = pick_font([
    'C:/Windows/Fonts/msyh.ttc',
    'C:/Windows/Fonts/simhei.ttf',
    'C:/Windows/Fonts/arial.ttf',
], 13)

def safe_text(s):
    return (s or '').replace('\r', ' ').replace('\n', ' ').strip()

scene_to_sheet = {}
scenes = spec.get('scenes', [])
per_sheet = 6
tw, th = 280, 158
lw = 340
sheet_w = lw + 4 * (tw + 8) + 20
total_sheets = max(1, math.ceil(len(scenes) / per_sheet))

for sh_i in range(total_sheets):
    batch = scenes[sh_i * per_sheet : (sh_i + 1) * per_sheet]
    if not batch:
        continue
    sh_h = 40 + len(batch) * (th + 18) + 12
    canvas = Image.new('RGB', (sheet_w, sh_h), (18, 20, 26))
    draw = ImageDraw.Draw(canvas)
    draw.text((14, 10), safe_text(f"Story Bible Sheet {sh_i+1}/{total_sheets} | {spec.get('film_title','')}"), fill=(248, 196, 62), font=font_b)
    for r, sc in enumerate(batch):
        y = 40 + r * (th + 18)
        draw.line([(10, y - 6), (sheet_w - 10, y - 6)], fill=(42, 46, 58), width=1)
        draw.text((14, y + 2), safe_text(f"{sc['scene_id']} [{sc['time_range']}] ({sc['source_id']})"), fill=(255, 220, 110), font=font_b)
        draw.text((14, y + 24), safe_text(f"Chars: {sc['chars'] or 'none'}"), fill=(150, 220, 255), font=font_s)
        dlg = safe_text(sc.get('dialogue', ''))
        for li, chunk in enumerate([dlg[k:k+26] for k in range(0, min(len(dlg), 130), 26)]):
            draw.text((14, y + 48 + li * 19), chunk, fill=(215, 220, 230), font=font_s)
        for ci, tp in enumerate(sc.get('thumbs', [])[:4]):
            x = lw + ci * (tw + 8)
            try:
                im = Image.open(tp).convert('RGB').resize((tw, th), Image.Resampling.LANCZOS)
                canvas.paste(im, (x, y))
            except Exception:
                pass
            draw.rectangle([(x, y), (x + tw, y + th)], outline=(75, 82, 100), width=1)
        out_jpg = sdir / f"scene_sheet_{sh_i+1:02d}.jpg"
        scene_to_sheet[sc['scene_id']] = str(out_jpg)
    out_jpg = sdir / f"scene_sheet_{sh_i+1:02d}.jpg"
    canvas.save(out_jpg, quality=88)

chars = spec.get('characters', [])
if chars:
    ch_h = 40 + len(chars) * (th + 16) + 12
    c_canvas = Image.new('RGB', (220 + 4 * (tw + 8) + 20, ch_h), (18, 20, 26))
    c_draw = ImageDraw.Draw(c_canvas)
    c_draw.text((14, 10), safe_text(f"Character Cast Clusters ({len(chars)} clusters) | {spec.get('film_title','')}"), fill=(248, 196, 62), font=font_b)
    for r, ch in enumerate(chars):
        y = 40 + r * (th + 16)
        c_draw.text((14, y + 8), safe_text(ch['char_id']), fill=(255, 220, 110), font=font_b)
        c_draw.text((14, y + 32), safe_text(ch.get('name',''))[:28], fill=(200, 210, 220), font=font_s)
        for ci, tp in enumerate(ch.get('thumbs', [])[:4]):
            x = 220 + ci * (tw + 8)
            try:
                im = Image.open(tp).convert('RGB').resize((tw, th), Image.Resampling.LANCZOS)
                c_canvas.paste(im, (x, y))
            except Exception:
                pass
    c_canvas.save(sdir / "character_cast_sheet.jpg", quality=88)

out_map.write_text(json.dumps(scene_to_sheet), encoding='utf-8')
"#;

    let out = Command::new(python_gpu_exe())
        .arg("-c")
        .arg(py_script)
        .arg(&spec_path)
        .arg(&map_out_path)
        .output()
        .context("Failed to render story bible sheets")?;
    if !out.status.success() {
        bail!("Storyboard sheet render failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    if map_out_path.is_file() {
        let map: HashMap<String, String> = serde_json::from_str(&fs::read_to_string(&map_out_path)?)?;
        for sc in &mut bible.scenes {
            if let Some(sp) = map.get(&sc.scene_id) {
                sc.keyframe_sheet_path = sp.clone();
            }
        }
    }
    let _ = fs::remove_file(&spec_path);
    let _ = fs::remove_file(&map_out_path);
    Ok(())
}

/// Build an interactive FilmStoryBible + Character Clusters + Scene Sheets from an ingested VaultStore.
pub fn index_film_to_story_bible(
    vault_path: &Path,
    out_bible: &Path,
    sheets_dir: &Path,
    explicit_srt: Option<&Path>,
    film_title: &str,
    whisper_cache_dir: &Path,
    max_scenes: usize,
) -> Result<FilmStoryBible> {
    let mut vault = VaultStore::load(vault_path)?;
    fs::create_dir_all(whisper_cache_dir)?;

    let mut unique_uris: Vec<String> = Vec::new();
    let mut seen_uris: HashSet<String> = HashSet::new();
    let mut total_dur_ms = 0u64;
    let mut primary_source = String::new();

    for a in &vault.atoms {
        if !a.is_photo() && !a.uri.is_empty() && seen_uris.insert(a.uri.clone()) {
            if primary_source.is_empty() {
                primary_source = a.uri.clone();
            }
            unique_uris.push(a.uri.clone());
        }
    }

    let mut srt_by_uri: HashMap<String, Vec<SrtCue>> = HashMap::new();
    let mut primary_srt = String::new();
    let explicit_cues = if let Some(sp) = explicit_srt {
        if sp.is_file() {
            primary_srt = sp.to_string_lossy().to_string();
            Some(parse_srt(&fs::read_to_string(sp)?)?)
        } else {
            None
        }
    } else {
        None
    };

    for uri in &unique_uris {
        let up = Path::new(uri);
        if let Ok(info) = probe_media(up) {
            total_dur_ms = total_dur_ms.saturating_add(info.duration_ms);
        }
        if let Some(ref ec) = explicit_cues {
            if unique_uris.len() == 1 {
                srt_by_uri.insert(uri.clone(), ec.clone());
                continue;
            }
        }
        let sidecar = up.with_extension("srt");
        let cached_srt = whisper_cache_dir.join(format!("{}.srt", clean_file_stem(uri)));
        let srt_file = if sidecar.is_file() {
            Some(sidecar)
        } else if cached_srt.is_file() {
            Some(cached_srt.clone())
        } else {
            let has_tr = vault.atoms.iter().any(|a| a.uri == *uri && !a.transcript.is_empty());
            if !has_tr {
                println!("Transcribing film audio once to cache -> {}", cached_srt.display());
                if let Err(err) = transcribe_voice_to_srt(up, &cached_srt) {
                    eprintln!("Whisper skip for {}: {}", uri, err);
                }
            }
            if cached_srt.is_file() { Some(cached_srt) } else { None }
        };

        if let Some(sf) = srt_file {
            if primary_srt.is_empty() {
                primary_srt = sf.to_string_lossy().to_string();
            }
            if let Ok(raw) = fs::read_to_string(&sf) {
                if let Ok(cues) = parse_srt(&raw) {
                    srt_by_uri.insert(uri.clone(), cues);
                }
            }
        }
    }

    // Stamp dialogue transcript + lip_flap onto vault atoms from resolved SRTs
    for a in &mut vault.atoms {
        if a.is_photo() || !a.transcript.is_empty() {
            continue;
        }
        if let Some(cues) = srt_by_uri.get(&a.uri) {
            let (tr, lf) = map_srt_to_window(cues, a.start_ms, a.end_ms);
            a.transcript = tr;
            a.has_lip_flap = lf;
        }
    }

    let char_map = cluster_subjects(&mut vault.atoms, 0.78, 3, 12);
    let scenes = segment_atoms_into_scenes(&mut vault.atoms, &srt_by_uri, max_scenes);

    let title = if film_title.trim().is_empty() {
        vault.topic.clone()
    } else {
        film_title.to_string()
    };

    let mut bible = FilmStoryBible {
        film_title: title,
        source_path: primary_source,
        srt_path: primary_srt,
        total_duration_ms: total_dur_ms,
        character_map: char_map,
        scenes,
    };

    render_storyboard_sheets(&mut bible, &vault, sheets_dir)?;
    bible.save(out_bible)?;
    vault.save(vault_path)?;
    Ok(bible)
}

/// Apply Antigravity LLM/VLM character names & scene summaries to StoryBible and VaultStore atoms.
pub fn enrich_story_bible(bible_path: &Path, vault_path: &Path, enrichment_path: &Path) -> Result<(usize, usize)> {
    let mut bible = FilmStoryBible::load(bible_path)?;
    let mut vault = VaultStore::load(vault_path)?;
    let raw = fs::read_to_string(enrichment_path)
        .with_context(|| format!("Failed to read enrichment JSON: {}", enrichment_path.display()))?;
    let val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;

    let mut char_updates = 0usize;
    if let Some(cnames) = val.get("character_names").and_then(|v| v.as_object()) {
        for (cid, name_v) in cnames {
            if let Some(real_name) = name_v.as_str() {
                bible.character_map.insert(cid.clone(), real_name.to_string());
                char_updates += 1;
            }
        }
        // Propagate real character names into scenes & atoms
        for sc in &mut bible.scenes {
            for c in &mut sc.characters {
                if let Some(rn) = bible.character_map.get(c) {
                    *c = rn.clone();
                }
            }
        }
        for a in &mut vault.atoms {
            for c in &mut a.characters {
                if let Some(rn) = bible.character_map.get(c) {
                    *c = rn.clone();
                }
            }
        }
    }

    let mut scene_updates = 0usize;
    let mut scene_captions: HashMap<String, (String, Vec<String>)> = HashMap::new();
    if let Some(ssums) = val.get("scene_summaries").and_then(|v| v.as_object()) {
        for sc in &mut bible.scenes {
            if let Some(info) = ssums.get(&sc.scene_id).and_then(|v| v.as_object()) {
                if let Some(loc) = info.get("location").and_then(|v| v.as_str()) {
                    sc.location_hint = loc.to_string();
                }
                if let Some(sum) = info.get("summary").and_then(|v| v.as_str()) {
                    sc.summary = sum.to_string();
                }
                if let Some(emo) = info.get("emotion").and_then(|v| v.as_str()) {
                    sc.emotional_tone = emo.to_string();
                }
                if let Some(carr) = info.get("characters").and_then(|v| v.as_array()) {
                    let mut named: Vec<String> = Vec::new();
                    for item in carr {
                        if let Some(s) = item.as_str() {
                            let resolved = bible.character_map.get(s).cloned().unwrap_or_else(|| s.to_string());
                            if !named.contains(&resolved) {
                                named.push(resolved);
                            }
                        }
                    }
                    if !named.is_empty() {
                        sc.characters = named;
                    }
                }
                let caption = format!(
                    "{} {} {}",
                    sc.location_hint, sc.summary, sc.emotional_tone
                )
                .trim()
                .to_string();
                scene_captions.insert(sc.scene_id.clone(), (caption, sc.characters.clone()));
                scene_updates += 1;
            }
        }
    }

    for a in &mut vault.atoms {
        if let Some((cap, chars)) = scene_captions.get(&a.scene_id) {
            if !cap.is_empty() {
                a.action_caption = cap.clone();
            }
            for ch in chars {
                if !a.characters.contains(ch) {
                    a.characters.push(ch.clone());
                }
            }
        }
    }

    bible.save(bible_path)?;
    vault.save(vault_path)?;
    Ok((char_updates, scene_updates))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn mk_atom(id: &str, src: &str, s_ms: u64, e_ms: u64, emb: Vec<f32>, shot: ShotSize) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: src.into(),
            uri: format!("{src}.mp4"),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: s_ms,
            end_ms: e_ms,
            width: 1920,
            height: 1080,
            luma: 0.5,
            motion_energy: 0.2,
            shot_size: shot,
            has_lip_flap: false,
            transcript: String::new(),
            action_caption: String::new(),
            phash: String::new(),
            clean: true,
            tags: vec!["film_nmb".into()],
            embedding: emb,
            thumb_path: String::new(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: String::new(),
            characters: vec![],
            dense_labels: vec![],
            virtual_url: None,
        }
    }

    #[test]
    fn clusters_subjects_and_segments_scenes_on_visual_jump() {
        let e1 = vec![1.0, 0.0, 0.0];
        let e2 = vec![0.0, 1.0, 0.0];
        let mut atoms = vec![
            mk_atom("a1", "p1", 0, 3000, e1.clone(), ShotSize::CU),
            mk_atom("a2", "p1", 3100, 6000, e1.clone(), ShotSize::MS),
            mk_atom("a3", "p1", 6100, 9000, e1.clone(), ShotSize::CU),
            mk_atom("a4", "p1", 9500, 13000, e2.clone(), ShotSize::CU),
            mk_atom("a5", "p1", 13200, 16500, e2.clone(), ShotSize::MS),
            mk_atom("a6", "p1", 16800, 20000, e2.clone(), ShotSize::CU),
        ];

        let cmap = cluster_subjects(&mut atoms, 0.78, 3, 12);
        assert_eq!(cmap.len(), 2);
        assert_eq!(atoms[0].characters, vec!["CHAR_01".to_string()]);
        assert_eq!(atoms[3].characters, vec!["CHAR_02".to_string()]);

        let mut srt_map = HashMap::new();
        srt_map.insert(
            "p1.mp4".to_string(),
            vec![SrtCue {
                index: 1,
                start_ms: 1000,
                end_ms: 4000,
                text: "Who is calling?".into(),
            }],
        );
        let scenes = segment_atoms_into_scenes(&mut atoms, &srt_map, 20);
        assert_eq!(scenes.len(), 2);
        assert_eq!(atoms[0].scene_id, "scene_001");
        assert_eq!(atoms[3].scene_id, "scene_002");
        assert_eq!(scenes[0].quote_highlights.len(), 1);
    }

    #[test]
    fn enrich_bible_propagates_character_names_and_captions() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinecore_bible_test_{uniq}"));
        fs::create_dir_all(&dir).unwrap();

        let bpath = dir.join("story_bible.json");
        let vpath = dir.join("vault.json");
        let epath = dir.join("enrich.json");

        let mut atom = mk_atom("a1", "p1", 0, 3000, vec![1.0, 0.0], ShotSize::CU);
        atom.scene_id = "scene_001".into();
        atom.characters = vec!["CHAR_01".into()];
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![atom] };
        vault.save(&vpath).unwrap();

        let mut cm = HashMap::new();
        cm.insert("CHAR_01".into(), "Unlabeled Character 01".into());
        let bible = FilmStoryBible {
            film_title: "No More Bets".into(),
            source_path: "p1.mp4".into(),
            srt_path: String::new(),
            total_duration_ms: 10_000,
            character_map: cm,
            scenes: vec![FilmScene {
                scene_id: "scene_001".into(),
                source_id: "p1".into(),
                start_ms: 0,
                end_ms: 3000,
                location_hint: String::new(),
                characters: vec!["CHAR_01".into()],
                srt_dialogue: String::new(),
                summary: String::new(),
                emotional_tone: String::new(),
                quote_highlights: vec![],
                atom_ids: vec!["a1".into()],
                keyframe_sheet_path: String::new(),
            }],
        };
        bible.save(&bpath).unwrap();

        fs::write(
            &epath,
            r#"{
  "character_names": { "CHAR_01": "Pan Sheng" },
  "scene_summaries": {
    "scene_001": { "location": "Tech Office", "summary": "Pan Sheng quits job", "emotion": "tense", "characters": ["Pan Sheng"] }
  }
}"#,
        )
        .unwrap();

        let (cu, su) = enrich_story_bible(&bpath, &vpath, &epath).unwrap();
        assert_eq!((cu, su), (1, 1));
        let v2 = VaultStore::load(&vpath).unwrap();
        assert_eq!(v2.atoms[0].characters, vec!["Pan Sheng".to_string()]);
        assert!(v2.atoms[0].action_caption.contains("Pan Sheng quits job"));
        let _ = fs::remove_dir_all(&dir);
    }
}

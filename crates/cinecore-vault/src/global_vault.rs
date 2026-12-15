use anyhow::{bail, Context, Result};
use cinecore_ir::{MediaAtom, VaultStore};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

pub fn default_global_vault_dir() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_GLOBAL_VAULT") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    PathBuf::from("global_vault")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalSyncStats {
    pub added: usize,
    pub updated: usize,
    pub total_global_atoms: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub media_url: String,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub start_s: f64,
    #[serde(default)]
    pub end_s: f64,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn stable_key(prefix: &str, key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{prefix}_{:012x}", h & 0xffff_ffff_ffff)
}

fn tokenize_query(s: &str) -> HashSet<String> {
    let mut toks = HashSet::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.chars().count() >= 2 {
                toks.insert(cur.clone());
            }
            cur.clear();
        }
    }
    if !cur.is_empty() && cur.chars().count() >= 2 {
        toks.insert(cur);
    }
    toks
}

fn atom_dedupe_key(a: &MediaAtom) -> String {
    format!(
        "{}|{}|{}|{}",
        a.source_id.trim(),
        a.start_ms,
        a.end_ms,
        a.atom_id.trim()
    )
}

pub fn load_global_atoms(global_dir: &Path) -> Result<Vec<MediaAtom>> {
    let path = global_dir.join("global_atoms.jsonl");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let f = File::open(&path).with_context(|| format!("Open {}", path.display()))?;
    let reader = BufReader::new(f);
    let mut atoms = Vec::new();
    for line in reader.lines() {
        let Ok(ln) = line else { continue };
        let t = ln.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(a) = serde_json::from_str::<MediaAtom>(t) {
            atoms.push(a);
        }
    }
    Ok(atoms)
}

/// Merge clean local-backed atoms from a project VaultStore into the compounding Global Vault.
pub fn sync_project_to_global_vault(
    vault: &VaultStore,
    global_dir: &Path,
) -> Result<GlobalSyncStats> {
    fs::create_dir_all(global_dir)?;
    let existing = load_global_atoms(global_dir)?;
    let mut by_key: HashMap<String, usize> = HashMap::with_capacity(existing.len());
    let mut merged: Vec<MediaAtom> = Vec::with_capacity(existing.len() + vault.atoms.len());

    for a in existing {
        let k = atom_dedupe_key(&a);
        if let Some(&idx) = by_key.get(&k) {
            merged[idx] = a;
        } else {
            by_key.insert(k, merged.len());
            merged.push(a);
        }
    }

    let mut stats = GlobalSyncStats::default();
    for atom in &vault.atoms {
        if !atom.clean || atom.uri.trim().is_empty() || !Path::new(&atom.uri).is_file() {
            continue;
        }
        let k = atom_dedupe_key(atom);
        if let Some(&idx) = by_key.get(&k) {
            let mut merged_atom = atom.clone();
            for p in &merged[idx].origin_packs {
                if !merged_atom.origin_packs.contains(p) {
                    merged_atom.origin_packs.push(p.clone());
                }
            }
            for o in &merged[idx].detected_objects {
                if merged_atom.detected_objects.is_empty() {
                    merged_atom.detected_objects.push(o.clone());
                }
            }
            merged[idx] = merged_atom;
            stats.updated += 1;
        } else {
            by_key.insert(k, merged.len());
            merged.push(atom.clone());
            stats.added += 1;
        }
    }

    let final_path = global_dir.join("global_atoms.jsonl");
    let tmp_path = global_dir.join(format!("global_atoms.tmp.{}", std::process::id()));
    {
        let f = File::create(&tmp_path)?;
        let mut w = BufWriter::new(f);
        for a in &merged {
            serde_json::to_writer(&mut w, a)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path)?;

    stats.total_global_atoms = merged.len();
    let stats_json = global_dir.join("global_stats.json");
    fs::write(stats_json, serde_json::to_string_pretty(&stats)?)?;
    let _ = crate::global_index::rebuild_disk_index(global_dir);
    Ok(stats)
}

fn cosine_vec(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        let xf = *x as f64;
        let yf = *y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom > 1e-9 {
        dot / denom
    } else {
        0.0
    }
}

/// Fast local retrieval (<20ms for thousands of atoms) across the compounding Global Vault.
pub fn query_global_vault(
    global_dir: &Path,
    query: &str,
    max_results: usize,
) -> Result<Vec<MediaAtom>> {
    query_global_vault_with_embedding(global_dir, query, None, max_results)
}

/// Hybrid retrieval combining lexical token overlap with SigLIP2 visual/story vector cosine similarity.
pub fn query_global_vault_with_embedding(
    global_dir: &Path,
    query: &str,
    query_emb: Option<&[f32]>,
    max_results: usize,
) -> Result<Vec<MediaAtom>> {
    if let Ok(Some(fast_hits)) =
        crate::global_index::query_disk_index(global_dir, query, query_emb, max_results)
    {
        if !fast_hits.is_empty() {
            return Ok(fast_hits);
        }
    }
    let atoms = load_global_atoms(global_dir)?;
    if atoms.is_empty() {
        return Ok(Vec::new());
    }
    let q_toks = tokenize_query(query);
    let has_vec = query_emb.map(|e| !e.is_empty()).unwrap_or(false);
    if q_toks.is_empty() && !has_vec {
        return Ok(Vec::new());
    }

    let mut scored: Vec<(f64, MediaAtom)> = Vec::new();
    for a in atoms {
        if !a.clean || a.uri.trim().is_empty() || !Path::new(&a.uri).is_file() {
            continue;
        }
        let mut overlap = 0usize;
        if !q_toks.is_empty() {
            let mut blob = format!(
                "{} {} {} {} {} {}",
                a.source_title,
                a.context_text,
                a.transcript,
                a.ocr_text,
                a.tags.join(" "),
                a.origin_packs.join(" ")
            );
            if let Some(sc) = &a.scene_card {
                blob.push(' ');
                blob.push_str(&sc.literal_action);
            }
            for obj in &a.detected_objects {
                if obj.score >= 0.25 {
                    blob.push(' ');
                    blob.push_str(&obj.label);
                }
            }
            let a_toks = tokenize_query(&blob);
            overlap = q_toks.intersection(&a_toks).count();
        }
        let best_cos = if let Some(qvec) = query_emb {
            let c_vis = cosine_vec(qvec, &a.embedding);
            let c_story = cosine_vec(qvec, &a.story_embedding);
            c_vis.max(c_story)
        } else {
            0.0
        };
        if overlap == 0 && best_cos < 0.08 {
            continue;
        }
        let mut score = overlap as f64 * 2.0;
        if best_cos >= 0.08 {
            score += best_cos * 18.0;
        }
        if !a.is_photo() {
            score += 0.6;
        }
        if a.width >= 1280 {
            score += 0.3;
        }
        scored.push((score, a));
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(scored
        .into_iter()
        .take(max_results.max(1))
        .map(|(_, a)| a)
        .collect())
}

fn parse_csv_or_tsv_line(line: &str, delim: char) -> Vec<String> {
    if delim == '\t' {
        return line.split('\t').map(|s| s.trim().trim_matches('"').to_string()).collect();
    }
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c == delim && !in_quotes => {
                fields.push(cur.trim().to_string());
                cur.clear();
            }
            c => cur.push(c),
        }
    }
    fields.push(cur.trim().to_string());
    fields
}

/// Import public metadata dumps (Archive.org / Wikimedia `.jsonl`, or Panda-70M `.tsv`/`.csv`)
/// into `global_dir/offline_catalog.jsonl` without duplicating media URLs.
pub fn import_offline_catalog(
    input_path: &Path,
    source_kind: &str,
    global_dir: &Path,
) -> Result<usize> {
    if !input_path.is_file() {
        bail!("Catalog dump not found: {}", input_path.display());
    }
    fs::create_dir_all(global_dir)?;
    let cat_path = global_dir.join("offline_catalog.jsonl");

    let mut seen: HashSet<String> = HashSet::new();
    let mut entries: Vec<CatalogEntry> = Vec::new();
    if cat_path.is_file() {
        let reader = BufReader::new(File::open(&cat_path)?);
        for line in reader.lines() {
            if let Ok(ln) = line {
                let clean_ln = ln.trim().trim_start_matches('\u{feff}').trim();
                if let Ok(ce) = serde_json::from_str::<CatalogEntry>(clean_ln) {
                    seen.insert(format!("{}|{:.2}", ce.media_url, ce.start_s));
                    entries.push(ce);
                }
            }
        }
    }

    let ext = input_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let f = File::open(input_path)?;
    let reader = BufReader::new(f);
    let mut imported = 0usize;

    if ext == "tsv" || ext == "csv" {
        let delim = if ext == "tsv" { '\t' } else { ',' };
        for (idx, line_res) in reader.lines().enumerate() {
            let Ok(ln) = line_res else { continue };
            let t = ln.trim().trim_start_matches('\u{feff}').trim();
            if t.is_empty() {
                continue;
            }
            let cols = parse_csv_or_tsv_line(t, delim);
            if idx == 0 && cols.first().map(|c| c.eq_ignore_ascii_case("videoid") || c.eq_ignore_ascii_case("video_id") || c.eq_ignore_ascii_case("id")).unwrap_or(false) {
                continue;
            }
            if cols.len() < 2 {
                continue;
            }
            let (vid_or_url, start_s, end_s, caption) = if cols.len() >= 4 {
                let s0: f64 = cols[1].parse().unwrap_or(0.0);
                let e0: f64 = cols[2].parse().unwrap_or(s0 + 4.0);
                (&cols[0], s0, e0, cols[3..].join(" "))
            } else {
                (&cols[0], 0.0, 4.0, cols[1].clone())
            };
            let media_url = if vid_or_url.starts_with("http") {
                vid_or_url.clone()
            } else {
                format!("https://www.youtube.com/watch?v={vid_or_url}")
            };
            let dedup = format!("{media_url}|{start_s:.2}");
            if seen.insert(dedup) {
                entries.push(CatalogEntry {
                    id: stable_key("cat", &format!("{media_url}_{start_s}")),
                    source_kind: source_kind.to_string(),
                    title: caption.chars().take(90).collect(),
                    caption,
                    media_url: media_url.clone(),
                    page_url: media_url,
                    start_s,
                    end_s,
                    tags: vec![source_kind.to_string()],
                });
                imported += 1;
            }
        }
    } else {
        for line_res in reader.lines() {
            let Ok(ln) = line_res else { continue };
            let t = ln.trim().trim_start_matches('\u{feff}').trim();
            if t.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else {
                continue;
            };
            let media_url = v["media_url"]
                .as_str()
                .or_else(|| v["url"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if media_url.is_empty() {
                continue;
            }
            let start_s = v["start_s"].as_f64().unwrap_or(0.0);
            let end_s = v["end_s"].as_f64().unwrap_or(start_s + 5.0);
            let title = v["title"].as_str().unwrap_or("").to_string();
            let caption = v["caption"]
                .as_str()
                .or_else(|| v["description"].as_str())
                .unwrap_or(&title)
                .to_string();
            let page_url = v["page_url"]
                .as_str()
                .unwrap_or(&media_url)
                .to_string();
            let tags: Vec<String> = v["tags"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| vec![source_kind.to_string()]);
            let dedup = format!("{media_url}|{start_s:.2}");
            if seen.insert(dedup) {
                entries.push(CatalogEntry {
                    id: stable_key("cat", &format!("{media_url}_{start_s}")),
                    source_kind: v["source_kind"]
                        .as_str()
                        .unwrap_or(source_kind)
                        .to_string(),
                    title,
                    caption,
                    media_url,
                    page_url,
                    start_s,
                    end_s,
                    tags,
                });
                imported += 1;
            }
        }
    }

    let tmp_path = global_dir.join(format!("offline_catalog.tmp.{}", std::process::id()));
    {
        let mut w = BufWriter::new(File::create(&tmp_path)?);
        for ce in &entries {
            serde_json::to_writer(&mut w, ce)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    if cat_path.exists() {
        let _ = fs::remove_file(&cat_path);
    }
    fs::rename(&tmp_path, &cat_path)?;
    Ok(imported)
}

/// Fast local query (<20ms) against imported offline Archive/Wikimedia/Panda-70M catalog entries.
pub fn query_offline_catalog(
    global_dir: &Path,
    query: &str,
    max_results: usize,
) -> Result<Vec<CatalogEntry>> {
    let cat_path = global_dir.join("offline_catalog.jsonl");
    if !cat_path.is_file() {
        return Ok(Vec::new());
    }
    let q_toks = tokenize_query(query);
    if q_toks.is_empty() {
        return Ok(Vec::new());
    }
    let reader = BufReader::new(File::open(&cat_path)?);
    let mut scored: Vec<(f64, CatalogEntry)> = Vec::new();
    for line in reader.lines() {
        let Ok(ln) = line else { continue };
        let t = ln.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(ce) = serde_json::from_str::<CatalogEntry>(t) else {
            continue;
        };
        let blob = format!("{} {} {}", ce.title, ce.caption, ce.tags.join(" "));
        let e_toks = tokenize_query(&blob);
        let ov = q_toks.intersection(&e_toks).count();
        if ov > 0 {
            scored.push((ov as f64, ce));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(scored
        .into_iter()
        .take(max_results.max(1))
        .map(|(_, ce)| ce)
        .collect())
}

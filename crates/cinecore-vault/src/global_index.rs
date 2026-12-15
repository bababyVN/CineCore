use anyhow::Result;
use cinecore_ir::MediaAtom;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexEntry {
    jsonl_offset: u64,
    jsonl_len: usize,
    vec_offset: usize,
    vec_len: usize,
    is_photo: bool,
    width: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DiskIndexMeta {
    version: u32,
    dim: usize,
    entries: Vec<IndexEntry>,
    postings: HashMap<String, Vec<usize>>,
}

fn tokenize(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.chars().count() >= 2 {
                out.insert(cur.clone());
            }
            cur.clear();
        }
    }
    if !cur.is_empty() && cur.chars().count() >= 2 {
        out.insert(cur);
    }
    out
}

pub fn quantize_l2_i8(v: &[f32]) -> Vec<i8> {
    if v.is_empty() {
        return Vec::new();
    }
    let norm = v.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>().sqrt().max(1e-9);
    v.iter()
        .map(|&x| ((x as f64 / norm) * 127.0).round().clamp(-127.0, 127.0) as i8)
        .collect()
}

pub fn dot_i8_bytes(a: &[i8], b_bytes: &[u8]) -> f64 {
    if a.is_empty() || a.len() != b_bytes.len() {
        return 0.0;
    }
    let sum: i64 = a
        .iter()
        .zip(b_bytes.iter())
        .map(|(&x, &yb)| (x as i64) * ((yb as i8) as i64))
        .sum();
    sum as f64 / (127.0 * 127.0)
}

/// Build an inverted lexical index + byte-offset `int8` packed vector store (`4x` smaller than `f32`)
/// alongside `global_atoms.jsonl`, enabling sub-20ms queries without parsing the entire JSONL into RAM.
pub fn rebuild_disk_index(global_dir: &Path) -> Result<usize> {
    let jsonl_path = global_dir.join("global_atoms.jsonl");
    if !jsonl_path.is_file() {
        return Ok(0);
    }
    fs::create_dir_all(global_dir)?;
    let mut reader = BufReader::new(File::open(&jsonl_path)?);
    let mut line = String::new();
    let mut offset = 0u64;
    let mut meta = DiskIndexMeta {
        version: 1,
        dim: 0,
        entries: Vec::new(),
        postings: HashMap::new(),
    };
    let mut vec_bytes: Vec<u8> = Vec::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let line_len = n;
        let line_off = offset;
        offset = offset.saturating_add(n as u64);

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(a) = serde_json::from_str::<MediaAtom>(trimmed.trim_start_matches('\u{feff}')) else {
            continue;
        };
        if !a.clean {
            continue;
        }
        let idx = meta.entries.len();
        let best_vec = if !a.story_embedding.is_empty() {
            &a.story_embedding
        } else {
            &a.embedding
        };
        let q = quantize_l2_i8(best_vec);
        if meta.dim == 0 && !q.is_empty() {
            meta.dim = q.len();
        }
        let v_off = vec_bytes.len();
        let v_len = q.len();
        for b in q {
            vec_bytes.push(b as u8);
        }

        let mut blob = format!(
            "{} {} {} {} {}",
            a.source_title,
            a.context_text,
            a.transcript,
            a.ocr_text,
            a.tags.join(" ")
        );
        if let Some(sc) = &a.scene_card {
            blob.push(' ');
            blob.push_str(&sc.literal_action);
        }
        for tok in tokenize(&blob) {
            meta.postings.entry(tok).or_default().push(idx);
        }

        meta.entries.push(IndexEntry {
            jsonl_offset: line_off,
            jsonl_len: line_len,
            vec_offset: v_off,
            vec_len: v_len,
            is_photo: a.is_photo(),
            width: a.width,
        });
    }

    let meta_p = global_dir.join("global_index_meta.json");
    let vecs_p = global_dir.join("global_vecs_i8.bin");
    fs::write(&meta_p, serde_json::to_vec(&meta)?)?;
    let mut vf = File::create(&vecs_p)?;
    vf.write_all(&vec_bytes)?;
    Ok(meta.entries.len())
}

/// Fast byte-offset hybrid query against `global_index_meta.json` + `global_vecs_i8.bin`.
/// Returns `Ok(None)` if the disk index has not been built yet.
pub fn query_disk_index(
    global_dir: &Path,
    query: &str,
    query_emb: Option<&[f32]>,
    max_results: usize,
) -> Result<Option<Vec<MediaAtom>>> {
    let meta_p = global_dir.join("global_index_meta.json");
    let vecs_p = global_dir.join("global_vecs_i8.bin");
    let jsonl_p = global_dir.join("global_atoms.jsonl");
    if !meta_p.is_file() || !vecs_p.is_file() || !jsonl_p.is_file() {
        return Ok(None);
    }

    let meta: DiskIndexMeta = serde_json::from_slice(&fs::read(&meta_p)?)?;
    if meta.entries.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let vec_buf = fs::read(&vecs_p)?;
    let q_toks = tokenize(query);
    let q_i8 = query_emb.map(quantize_l2_i8).unwrap_or_default();
    if q_toks.is_empty() && q_i8.is_empty() {
        return Ok(Some(Vec::new()));
    }

    let mut overlap_counts: HashMap<usize, usize> = HashMap::new();
    for tok in &q_toks {
        if let Some(list) = meta.postings.get(tok) {
            for &idx in list {
                *overlap_counts.entry(idx).or_insert(0) += 1;
            }
        }
    }

    let scan_indices: Vec<usize> = if !q_i8.is_empty() || overlap_counts.is_empty() {
        (0..meta.entries.len()).collect()
    } else {
        overlap_counts.keys().copied().collect()
    };

    let mut ranked: Vec<(f64, usize)> = Vec::new();
    for idx in scan_indices {
        let entry = &meta.entries[idx];
        let ov = overlap_counts.get(&idx).copied().unwrap_or(0);
        let cos = if !q_i8.is_empty() && entry.vec_len == q_i8.len() && entry.vec_offset + entry.vec_len <= vec_buf.len() {
            dot_i8_bytes(&q_i8, &vec_buf[entry.vec_offset..entry.vec_offset + entry.vec_len])
        } else {
            0.0
        };
        if ov == 0 && cos < 0.08 {
            continue;
        }
        let mut sc = ov as f64 * 2.0 + if cos >= 0.08 { cos * 18.0 } else { 0.0 };
        if !entry.is_photo {
            sc += 0.6;
        }
        if entry.width >= 1280 {
            sc += 0.3;
        }
        ranked.push((sc, idx));
    }

    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut f = File::open(&jsonl_p)?;
    let mut results = Vec::new();
    for (_, idx) in ranked.into_iter().take(max_results.max(1) * 3) {
        let entry = &meta.entries[idx];
        f.seek(SeekFrom::Start(entry.jsonl_offset))?;
        let mut buf = vec![0u8; entry.jsonl_len];
        f.read_exact(&mut buf)?;
        let s = String::from_utf8_lossy(&buf);
        let Ok(atom) = serde_json::from_str::<MediaAtom>(s.trim().trim_start_matches('\u{feff}')) else {
            continue;
        };
        if !atom.clean || atom.uri.trim().is_empty() || !Path::new(&atom.uri).is_file() {
            continue;
        }
        results.push(atom);
        if results.len() >= max_results.max(1) {
            break;
        }
    }
    Ok(Some(results))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufWriter;

    #[test]
    fn int8_quantization_preserves_cosine_fidelity_and_disk_index_retrieves() {
        let dir = std::env::temp_dir().join("cinecore_global_disk_idx_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dummy = dir.join("clip.mp4");
        fs::write(&dummy, b"vid").unwrap();

        let v1 = vec![0.8f32, 0.2, 0.1, 0.0];
        let v2 = vec![0.0f32, 0.0, 0.0, 1.0];
        let q1 = quantize_l2_i8(&v1);
        let q1_u8: Vec<u8> = q1.iter().map(|&b| b as u8).collect();
        assert!(dot_i8_bytes(&q1, &q1_u8) > 0.98);

        let atoms = vec![
            MediaAtom {
                atom_id: "a1".into(),
                source_title: "midnight ocean sonar".into(),
                uri: dummy.to_string_lossy().into(),
                kind: "video".into(),
                width: 1920,
                clean: true,
                embedding: v1.clone(),
                ..Default::default()
            },
            MediaAtom {
                atom_id: "a2".into(),
                source_title: "sunny meadow field".into(),
                uri: dummy.to_string_lossy().into(),
                kind: "video".into(),
                width: 1920,
                clean: true,
                embedding: v2,
                ..Default::default()
            },
        ];
        {
            let mut w = BufWriter::new(File::create(dir.join("global_atoms.jsonl")).unwrap());
            for a in &atoms {
                serde_json::to_writer(&mut w, a).unwrap();
                w.write_all(b"\n").unwrap();
            }
        }
        assert_eq!(rebuild_disk_index(&dir).unwrap(), 2);
        let hits = query_disk_index(&dir, "ocean", Some(&v1), 5).unwrap().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].atom_id, "a1");
    }
}

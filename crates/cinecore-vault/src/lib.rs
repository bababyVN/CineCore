use anyhow::{bail, Context, Result};
use cinecore_ir::{parse_srt, DirectorBlueprint, MediaAtom, ShotSize, SourceManifest, SrtCue, VaultStore};
use regex::Regex;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod dense_2fps;
pub mod story_bible;
pub mod virtual_media;

pub fn cosine_sim_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn load_dotenv_map() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let cwd_env = PathBuf::from(".env");
    let exe_env = env::current_exe()
        .ok()
        .and_then(|p| p.parent()?.parent()?.parent().map(|r| r.join(".env")));
    for p in [Some(cwd_env), exe_env].into_iter().flatten() {
        if let Ok(raw) = fs::read_to_string(&p) {
            for ln in raw.lines() {
                let s = ln.trim();
                if s.is_empty() || s.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = s.split_once('=') {
                    let key = k.trim().to_string();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if !key.is_empty() && !val.is_empty() {
                        out.entry(key).or_insert(val);
                    }
                }
            }
        }
    }
    for k in [
        "TMDB_API_KEY",
        "PEXELS_API_KEY",
        "BRAVE_API_KEY",
        "SEARXNG_URL",
        "YOUTUBE_API_KEY",
        "CINECORE_COOKIES_BROWSER",
    ] {
        if let Ok(val) = env::var(k) {
            if !val.trim().is_empty() {
                out.insert(k.to_string(), val.trim().to_string());
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct MediaProbe {
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub has_audio: bool,
}

pub fn probe_media(path: &Path) -> Result<MediaProbe> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,width,height:format=duration", "-of", "json"])
        .arg(path)
        .output()
        .with_context(|| format!("Failed to run ffprobe on {}", path.display()))?;
    if !out.status.success() {
        bail!("ffprobe failed for {}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_audio = false;
    if let Some(streams) = v.get("streams").and_then(|s| s.as_array()) {
        for st in streams {
            match st.get("codec_type").and_then(|c| c.as_str()) {
                Some("video") if width == 0 => {
                    width = st.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    height = st.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                }
                Some("audio") => has_audio = true,
                _ => {}
            }
        }
    }
    let dur_s: f64 = v
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);

    Ok(MediaProbe {
        width,
        height,
        duration_ms: (dur_s * 1000.0).round() as u64,
        has_audio,
    })
}

pub fn adaptive_max_shots(duration_ms: u64, requested_max: usize) -> usize {
    if requested_max > 0 {
        return requested_max;
    }
    if duration_ms >= 1_800_000 {
        1500
    } else if duration_ms >= 600_000 {
        320
    } else {
        48
    }
}

pub fn build_shot_windows_from_cuts(cuts_ms: &[u64], cap: usize) -> Vec<(u64, u64)> {
    let mut all_windows: Vec<(u64, u64)> = Vec::new();
    for w in cuts_ms.windows(2) {
        let s = w[0];
        let e = w[1];
        let span = e.saturating_sub(s);
        if span < 2000 {
            continue;
        }
        if span <= 5500 {
            all_windows.push((s, e.min(s + 4800)));
        } else {
            let mut cur = s;
            while cur + 2000 <= e {
                let end = (cur + 4500).min(e);
                all_windows.push((cur, end));
                cur += 4500;
            }
        }
    }

    if cap == 0 || all_windows.len() <= cap {
        return all_windows;
    }
    if cap == 1 {
        return vec![all_windows[0]];
    }
    let total = all_windows.len();
    let mut sampled = Vec::with_capacity(cap);
    for i in 0..cap {
        let idx = i * (total - 1) / (cap - 1);
        sampled.push(all_windows[idx]);
    }
    sampled
}

pub fn detect_shot_windows(video_path: &Path, info: MediaProbe, max_shots: usize) -> Vec<(u64, u64)> {
    let cap = adaptive_max_shots(info.duration_ms, max_shots);
    if info.duration_ms < 2500 {
        return Vec::new();
    }
    let (safe_start, safe_end) = if info.duration_ms < 300_000 {
        (
            (info.duration_ms as f64 * 0.06) as u64,
            (info.duration_ms as f64 * 0.86) as u64,
        )
    } else {
        (1_500, info.duration_ms.saturating_sub(1_500))
    };
    if safe_end <= safe_start + 2000 {
        return vec![(0, info.duration_ms.min(4500))];
    }

    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-i"])
        .arg(video_path)
        .args(["-vf", "scdet=threshold=11:sc_pass=0", "-an", "-f", "null", "-"])
        .output();

    let mut cuts_ms: Vec<u64> = vec![safe_start];
    if let Ok(res) = out {
        let stderr = String::from_utf8_lossy(&res.stderr);
        let re = Regex::new(r"lavfi\.scd\.time:\s*([0-9]+(?:\.[0-9]+)?)").unwrap();
        for cap_re in re.captures_iter(&stderr) {
            if let Ok(sec) = cap_re[1].parse::<f64>() {
                let ms = (sec * 1000.0).round() as u64;
                if ms > safe_start + 1800 && ms < safe_end - 1800 && cuts_ms.last().is_none_or(|&p| ms >= p + 1800) {
                    cuts_ms.push(ms);
                }
            }
        }
    }
    cuts_ms.push(safe_end);

    let mut windows = build_shot_windows_from_cuts(&cuts_ms, cap);

    if (windows.len() < 6 && info.duration_ms >= 12_000) || windows.len() < 4 {
        windows.clear();
        let step = ((safe_end - safe_start) / cap.max(1) as u64).max(3200);
        let win_len = if info.duration_ms >= 12_000 { 3200.min(step) } else { 4500 };
        let mut cur = safe_start;
        while cur + win_len <= safe_end && windows.len() < cap {
            windows.push((cur, cur + win_len));
            cur += step;
        }
    }
    windows
}

fn map_srt_to_window(cues: &[SrtCue], s_ms: u64, e_ms: u64) -> (String, bool) {
    if cues.is_empty() {
        return (String::new(), false);
    }
    let dur = e_ms.saturating_sub(s_ms).max(1) as f64;
    let mut ov_ms = 0u64;
    let mut texts = Vec::new();
    for c in cues {
        let ov = e_ms.min(c.end_ms).saturating_sub(s_ms.max(c.start_ms));
        if ov > 0 {
            ov_ms += ov;
            texts.push(c.text.as_str());
        }
    }
    (texts.join(" "), (ov_ms as f64 / dur) >= 0.35)
}

fn python_gpu_exe() -> PathBuf {
    env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"))
}

fn hf_home_dir() -> PathBuf {
    env::var("HF_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\AME_models\hf"))
}

fn worker_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_ANALYZER") {
        return PathBuf::from(p);
    }
    let direct = PathBuf::from(r"C:\Users\Admin\.gemini\antigravity\scratch\cinecore\workers\deep_analyze.py");
    if direct.is_file() {
        return direct;
    }
    PathBuf::from("workers").join("deep_analyze.py")
}

fn source_hunter_script_path() -> PathBuf {
    if let Ok(p) = env::var("CINECORE_HUNTER") {
        return PathBuf::from(p);
    }
    let direct = PathBuf::from(r"C:\Users\Admin\.gemini\antigravity\scratch\cinecore\workers\source_hunter.py");
    if direct.is_file() {
        return direct;
    }
    PathBuf::from("workers").join("source_hunter.py")
}

pub fn build_deep_vault(
    manifest: &SourceManifest,
    vault_dir: &Path,
    model_id: &str,
    max_shots_per_source: usize,
    no_whisper: bool,
    force_rebuild: bool,
) -> Result<VaultStore> {
    fs::create_dir_all(vault_dir)?;
    let vault_json = vault_dir.join("vault.json");
    let mut cached_by_key: HashMap<(String, u64, u64), MediaAtom> = HashMap::new();
    let mut cached_by_uri: HashMap<String, Vec<MediaAtom>> = HashMap::new();
    if !force_rebuild && vault_json.is_file() {
        if let Ok(existing) = VaultStore::load(&vault_json) {
            for a in existing.atoms {
                if !a.embedding.is_empty()
                    && !a.thumb_path.is_empty()
                    && Path::new(&a.thumb_path).is_file()
                    && a.crop_zoom >= 1.0
                {
                    cached_by_uri.entry(a.uri.clone()).or_default().push(a.clone());
                    cached_by_key.insert((a.uri.clone(), a.start_ms, a.end_ms), a);
                }
            }
        }
    }

    let mut cached_atoms: Vec<MediaAtom> = Vec::new();
    let mut new_atoms: Vec<MediaAtom> = Vec::new();

    for src in &manifest.sources {
        let p = Path::new(&src.path);
        if !p.is_file() {
            bail!("Source file missing: {} ({})", src.id, src.path);
        }
        let abs = fs::canonicalize(p)?.to_string_lossy().replace("\\\\?\\", "");
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp");

        if is_photo {
            if let Some(mut c) = cached_by_key.get(&(abs.clone(), 0, 0)).cloned() {
                c.atom_id = format!("{}_p01", src.id);
                c.source_id = src.id.clone();
                c.source_title = src.title.clone();
                c.phase = src.phase.clone();
                c.tags = src.tags.clone();
                cached_atoms.push(c);
                continue;
            }
            let info = probe_media(p).unwrap_or(MediaProbe { width: 1280, height: 720, duration_ms: 0, has_audio: false });
            new_atoms.push(MediaAtom {
                atom_id: format!("{}_p01", src.id),
                source_id: src.id.clone(),
                source_title: src.title.clone(),
                uri: abs,
                kind: "photo".to_string(),
                phase: src.phase.clone(),
                start_ms: 0,
                end_ms: 0,
                width: info.width,
                height: info.height,
                luma: 0.5,
                motion_energy: 0.0,
                shot_size: ShotSize::Unknown,
                has_lip_flap: false,
                transcript: String::new(),
                action_caption: String::new(),
                phash: String::new(),
                clean: true,
                tags: src.tags.clone(),
                embedding: Vec::new(),
                thumb_path: String::new(),
                crop_zoom: 1.0,
                has_corner_bug: false,
                letterbox_ratio: 0.0,
                scene_id: String::new(),
                characters: Vec::new(),
                dense_labels: Vec::new(),
                virtual_url: None,
            });
            continue;
        }

        if max_shots_per_source == 0 {
            if let Some(prev_atoms) = cached_by_uri.get(&abs) {
                for mut c in prev_atoms.iter().cloned() {
                    c.source_id = src.id.clone();
                    c.source_title = src.title.clone();
                    c.phase = src.phase.clone();
                    c.tags = src.tags.clone();
                    cached_atoms.push(c);
                }
                continue;
            }
        }

        let info = probe_media(p)?;
        let sidecar_srt = p.with_extension("srt");
        let srt_cues: Vec<SrtCue> = if sidecar_srt.is_file() {
            fs::read_to_string(&sidecar_srt)
                .ok()
                .and_then(|raw| parse_srt(&raw).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let windows = detect_shot_windows(p, info, max_shots_per_source);
        for (idx, (s_ms, e_ms)) in windows.into_iter().enumerate() {
            let aid = format!("{}_s{:03}", src.id, idx + 1);
            if let Some(mut c) = cached_by_key.get(&(abs.clone(), s_ms, e_ms)).cloned() {
                c.atom_id = aid;
                c.source_id = src.id.clone();
                c.source_title = src.title.clone();
                c.phase = src.phase.clone();
                c.tags = src.tags.clone();
                if !srt_cues.is_empty() && c.transcript.is_empty() {
                    let (tr, lf) = map_srt_to_window(&srt_cues, s_ms, e_ms);
                    c.transcript = tr;
                    c.has_lip_flap = lf;
                }
                cached_atoms.push(c);
                continue;
            }
            let (transcript, has_lip_flap) = map_srt_to_window(&srt_cues, s_ms, e_ms);
            new_atoms.push(MediaAtom {
                atom_id: aid,
                source_id: src.id.clone(),
                source_title: src.title.clone(),
                uri: abs.clone(),
                kind: "video".to_string(),
                phase: src.phase.clone(),
                start_ms: s_ms,
                end_ms: e_ms,
                width: info.width,
                height: info.height,
                luma: 0.5,
                motion_energy: 0.0,
                shot_size: ShotSize::Unknown,
                has_lip_flap,
                transcript,
                action_caption: String::new(),
                phash: String::new(),
                clean: true,
                tags: src.tags.clone(),
                embedding: Vec::new(),
                thumb_path: String::new(),
                crop_zoom: 1.0,
                has_corner_bug: false,
                letterbox_ratio: 0.0,
                scene_id: String::new(),
                characters: Vec::new(),
                dense_labels: Vec::new(),
                virtual_url: None,
            });
        }
    }

    println!(
        "Incremental Vault Ingest: {} cached atom(s), {} new atom(s) to analyze.",
        cached_atoms.len(),
        new_atoms.len()
    );

    let mut all_atoms = cached_atoms;
    if !new_atoms.is_empty() {
        let in_json = vault_dir.join("atoms_raw.json");
        let out_json = vault_dir.join("atoms_analyzed.json");
        let thumbs_dir = vault_dir.join("thumbs");
        fs::write(&in_json, serde_json::to_string_pretty(&new_atoms)?)?;

        let py = python_gpu_exe();
        let script = worker_script_path();
        let mut cmd = Command::new(&py);
        cmd.env("HF_HOME", hf_home_dir())
            .arg(&script)
            .args(["--mode", "atoms", "--model", model_id, "--input"])
            .arg(&in_json)
            .args(["--output"])
            .arg(&out_json)
            .args(["--thumbs-dir"])
            .arg(&thumbs_dir);
        if no_whisper {
            cmd.arg("--no-whisper");
        }

        let status = cmd.status().context("Failed to execute deep_analyze.py")?;
        if !status.success() {
            bail!("deep_analyze.py failed with status {}", status);
        }

        let analyzed: Vec<MediaAtom> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
        all_atoms.extend(analyzed);
    }

    let store = VaultStore {
        topic: manifest.topic.clone(),
        model_id: model_id.to_string(),
        atoms: all_atoms,
    };
    store.save(&vault_json)?;
    Ok(store)
}

pub fn transcribe_voice_to_srt(audio_path: &Path, out_srt: &Path) -> Result<()> {
    let status = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "transcribe-srt", "--input"])
        .arg(audio_path)
        .args(["--output"])
        .arg(out_srt)
        .status()
        .context("Failed to execute deep_analyze.py --mode transcribe-srt")?;
    if !status.success() {
        bail!("deep_analyze.py --mode transcribe-srt failed with status {}", status);
    }
    Ok(())
}

pub fn run_source_hunter(args: &[String]) -> Result<String> {
    let out = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(source_hunter_script_path())
        .args(args)
        .output()
        .context("Failed to execute source_hunter.py")?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        bail!("source_hunter.py failed ({}): {}\n{}", out.status, stdout, stderr);
    }
    Ok(stdout)
}

pub fn encode_text_queries(texts: &[String], work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    fs::create_dir_all(work_dir)?;
    let in_json = work_dir.join("query_texts.json");
    let out_json = work_dir.join("query_embeddings.json");
    fs::write(&in_json, serde_json::to_string(texts)?)?;
    let status = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "texts", "--model", model_id, "--input"])
        .arg(&in_json)
        .args(["--output"])
        .arg(&out_json)
        .status()
        .context("Failed to execute deep_analyze.py --mode texts")?;
    if !status.success() {
        bail!("deep_analyze.py --mode texts failed with status {}", status);
    }
    let vecs: Vec<Vec<f32>> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
    Ok(vecs)
}

pub fn encode_image_paths(paths: &[PathBuf], work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    fs::create_dir_all(work_dir)?;
    let strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let in_json = work_dir.join("image_paths.json");
    let out_json = work_dir.join("image_embeddings.json");
    fs::write(&in_json, serde_json::to_string(&strs)?)?;
    let status = Command::new(python_gpu_exe())
        .env("HF_HOME", hf_home_dir())
        .arg(worker_script_path())
        .args(["--mode", "images", "--model", model_id, "--input"])
        .arg(&in_json)
        .args(["--output"])
        .arg(&out_json)
        .status()
        .context("Failed to execute deep_analyze.py --mode images")?;
    if !status.success() {
        bail!("deep_analyze.py --mode images failed with status {}", status);
    }
    let vecs: Vec<Vec<f32>> = serde_json::from_str(&fs::read_to_string(&out_json)?)?;
    Ok(vecs)
}

pub fn encode_blueprint_cues(bp: &DirectorBlueprint, work_dir: &Path, model_id: &str) -> Result<Vec<Vec<f32>>> {
    let texts: Vec<String> = bp.nodes.iter().map(|n| n.effective_cue()).collect();
    encode_text_queries(&texts, work_dir, model_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_gap_subdivides_long_scenes_and_stride_samples() {
        // 97s uncut interval [207_000, 304_000] must subdivide into contiguous ~4.5s windows (0ms gaps)
        let cuts = vec![207_000u64, 304_000u64];
        let windows = build_shot_windows_from_cuts(&cuts, 320);
        assert!(windows.len() >= 21);
        assert_eq!(windows.first().unwrap().0, 207_000);
        for pair in windows.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        assert!(windows.last().unwrap().1 >= 301_500);

        // Stride sampling preserves both start and tail of a long movie when raw windows > cap
        let mut many_cuts = vec![1_500u64];
        for k in 1..=200u64 {
            many_cuts.push(1_500 + k * 4_500);
        }
        let sampled = build_shot_windows_from_cuts(&many_cuts, 40);
        assert_eq!(sampled.len(), 40);
        assert_eq!(sampled.first().unwrap().0, 1_500);
        assert!(sampled.last().unwrap().1 >= many_cuts[199]);
    }

    #[test]
    fn incremental_reingest_reuses_cached_video_atoms_without_probing() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("cinecore_vault_fast_reingest_{uniq}"));
        let vault_dir = root.join("vault");
        fs::create_dir_all(&vault_dir).unwrap();

        let dummy_video = root.join("cached_movie.mp4");
        fs::write(&dummy_video, b"not_a_real_mp4_so_ffprobe_would_fail_if_called").unwrap();
        let abs_vid = fs::canonicalize(&dummy_video)
            .unwrap()
            .to_string_lossy()
            .replace("\\\\?\\", "");

        let dummy_thumb = vault_dir.join("thumb_01.jpg");
        fs::write(&dummy_thumb, b"thumb_ok").unwrap();

        let pre_atom = MediaAtom {
            atom_id: "old_src_s001".into(),
            source_id: "old_src".into(),
            source_title: "Old Title".into(),
            uri: abs_vid,
            kind: "video".into(),
            phase: "then".into(),
            start_ms: 1000,
            end_ms: 5000,
            width: 1920,
            height: 1080,
            luma: 0.5,
            motion_energy: 0.1,
            shot_size: ShotSize::MS,
            has_lip_flap: false,
            transcript: "".into(),
            action_caption: "cached caption".into(),
            phash: "0123456789abcdef".into(),
            clean: true,
            tags: vec!["old".into()],
            embedding: vec![0.25, 0.75],
            thumb_path: dummy_thumb.to_string_lossy().to_string(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: "scene_007".into(),
            characters: vec!["Pan Sheng".into()],
            dense_labels: vec![],
            virtual_url: None,
        };
        VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![pre_atom],
        }
        .save(&vault_dir.join("vault.json"))
        .unwrap();

        let manifest = SourceManifest {
            topic: "t".into(),
            sources: vec![cinecore_ir::SourceEntry {
                id: "renamed_src".into(),
                title: "Updated Movie".into(),
                path: dummy_video.to_string_lossy().to_string(),
                phase: "now".into(),
                tags: vec!["char_01".into(), "now".into()],
            }],
        };

        let store = build_deep_vault(&manifest, &vault_dir, "m", 0, true, false).unwrap();
        assert_eq!(store.atoms.len(), 1);
        assert_eq!(store.atoms[0].atom_id, "old_src_s001");
        assert_eq!(store.atoms[0].source_id, "renamed_src");
        assert_eq!(store.atoms[0].source_title, "Updated Movie");
        assert_eq!(store.atoms[0].phase, "now");
        assert_eq!(store.atoms[0].tags, vec!["char_01", "now"]);
        assert_eq!(store.atoms[0].scene_id, "scene_007");
        let _ = fs::remove_dir_all(&root);
    }
}

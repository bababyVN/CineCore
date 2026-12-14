use crate::load_dotenv_map;
use anyhow::{bail, Context, Result};
use cinecore_ir::{MaterializePick, SourceEntry, SourceManifest, VirtualMediaIndex, VirtualMediaItem};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn safe_id(prefix: &str, key: &str) -> String {
    // Stable FNV-1a 64-bit hash -> 10 hex chars
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{prefix}_{:010x}", h & 0xffff_ffff_ff)
}

fn curl_json(url: &str, headers: &[(&str, &str)]) -> Result<Value> {
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-sSL", "--max-time", "12", "-A", "CineCore/2.0"]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.arg(url);
    let out = cmd.output().with_context(|| format!("curl.exe failed for {url}"))?;
    if !out.status.success() {
        bail!("curl.exe HTTP error for {url}");
    }
    let val: Value = serde_json::from_slice(&out.stdout)
        .with_context(|| format!("Invalid JSON response from {url}"))?;
    Ok(val)
}

fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn query_archive_org(query: &str, limit: usize) -> Vec<VirtualMediaItem> {
    let q = percent_encode(&format!("({query}) AND mediatype:movies"));
    let url = format!(
        "https://archive.org/advancedsearch.php?q={q}&fl[]=identifier,title,description&rows={limit}&output=json"
    );
    let Ok(v) = curl_json(&url, &[]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(docs) = v.pointer("/response/docs").and_then(|d| d.as_array()) else {
        return out;
    };
    for doc in docs {
        let Some(ident) = doc.get("identifier").and_then(|x| x.as_str()) else {
            continue;
        };
        let meta_url = format!("https://archive.org/metadata/{ident}");
        let Ok(meta) = curl_json(&meta_url, &[]) else {
            continue;
        };
        let Some(files) = meta.get("files").and_then(|f| f.as_array()) else {
            continue;
        };
        let mut mp4_name = None;
        let mut dur_s = 0.0f64;
        for f in files {
            let name = f.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.to_ascii_lowercase().ends_with(".mp4") && !name.to_ascii_lowercase().contains("512kb") {
                let sz: u64 = f.get("size").and_then(|s| s.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0);
                if sz > 200_000 && sz < 1_500_000_000 {
                    mp4_name = Some(name.to_string());
                    dur_s = f.get("length").and_then(|l| l.as_str()).and_then(|l| l.parse().ok()).unwrap_or(0.0);
                    break;
                }
            }
        }
        let Some(fname) = mp4_name else { continue };
        let stream_url = format!("https://archive.org/download/{ident}/{}", percent_encode(&fname).replace('+', "%20"));
        let title = doc.get("title").and_then(|t| t.as_str()).unwrap_or(ident);
        let desc = doc.get("description").and_then(|d| d.as_str()).unwrap_or("");
        out.push(VirtualMediaItem {
            virtual_id: safe_id("ia", &stream_url),
            channel: "archive_org".into(),
            kind: "video".into(),
            title: title.chars().take(100).collect(),
            virtual_url: stream_url,
            thumb_url: format!("https://archive.org/services/img/{ident}"),
            duration_s: dur_s,
            transcript_excerpt: strip_html(desc).chars().take(300).collect(),
            tags: vec!["archive_org".into(), "public_domain".into()],
        });
    }
    out
}

fn query_wikimedia(query: &str, limit: usize) -> Vec<VirtualMediaItem> {
    let url = format!(
        "https://commons.wikimedia.org/w/api.php?action=query&format=json&generator=search&gsrnamespace=6&gsrsearch={}filetype%3Abitmap&gsrlimit={}&prop=imageinfo&iiprop=url|size|mime&iiurlwidth=1600",
        percent_encode(&format!("{query} ")),
        limit * 2
    );
    let Ok(v) = curl_json(&url, &[]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(pages) = v.pointer("/query/pages").and_then(|p| p.as_object()) else {
        return out;
    };
    for pg in pages.values() {
        let Some(info) = pg.pointer("/imageinfo/0") else { continue };
        let mime = info.get("mime").and_then(|m| m.as_str()).unwrap_or("");
        if mime != "image/jpeg" && mime != "image/png" {
            continue;
        }
        let w = info.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
        let h = info.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
        if w.min(h) < 550 {
            continue;
        }
        let hd_url = info
            .get("thumburl")
            .and_then(|u| u.as_str())
            .or_else(|| info.get("url").and_then(|u| u.as_str()))
            .unwrap_or("");
        if hd_url.is_empty() {
            continue;
        }
        let title = pg.get("title").and_then(|t| t.as_str()).unwrap_or("").trim_start_matches("File:");
        out.push(VirtualMediaItem {
            virtual_id: safe_id("wm", hd_url),
            channel: "wikimedia".into(),
            kind: "photo".into(),
            title: title.chars().take(100).collect(),
            virtual_url: hd_url.to_string(),
            thumb_url: hd_url.to_string(),
            duration_s: 0.0,
            transcript_excerpt: title.to_string(),
            tags: vec!["wikimedia".into(), "photo".into()],
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn query_pexels_videos(query: &str, api_key: &str, limit: usize) -> Vec<VirtualMediaItem> {
    let url = format!("https://api.pexels.com/videos/search?query={}&per_page={limit}", percent_encode(query));
    let Ok(v) = curl_json(&url, &[("Authorization", api_key)]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(vids) = v.get("videos").and_then(|x| x.as_array()) else {
        return out;
    };
    for vd in vids {
        let Some(files) = vd.get("video_files").and_then(|f| f.as_array()) else { continue };
        let picked = files.iter().find(|f| f.get("width").and_then(|w| w.as_u64()).unwrap_or(0) >= 720).or_else(|| files.first());
        let Some(pf) = picked else { continue };
        let Some(link) = pf.get("link").and_then(|l| l.as_str()) else { continue };
        out.push(VirtualMediaItem {
            virtual_id: safe_id("pxv", link),
            channel: "pexels_video".into(),
            kind: "video".into(),
            title: format!("{query} stock b-roll"),
            virtual_url: link.to_string(),
            thumb_url: vd.get("image").and_then(|i| i.as_str()).unwrap_or("").to_string(),
            duration_s: vd.get("duration").and_then(|d| d.as_f64()).unwrap_or(10.0),
            transcript_excerpt: String::new(),
            tags: vec!["pexels".into(), "stock".into()],
        });
    }
    out
}

fn query_youtube_metadata(query: &str, limit: usize) -> Vec<VirtualMediaItem> {
    // 0-MB metadata search only; NEVER uses expired cookies.txt and gracefully returns empty if rate-limited
    let yt_exe = if Path::new(r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe").is_file() {
        r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let Ok(out) = Command::new(yt_exe)
        .args(["--no-warnings", "--skip-download", "--flat-playlist", "--dump-json", &format!("ytsearch{limit}:{query}")])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut items = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            let vid_id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
            if vid_id.is_empty() {
                continue;
            }
            let url = format!("https://www.youtube.com/watch?v={vid_id}");
            let title = v.get("title").and_then(|x| x.as_str()).unwrap_or(vid_id);
            let dur = v.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let desc = v.get("description").and_then(|x| x.as_str()).unwrap_or("");
            items.push(VirtualMediaItem {
                virtual_id: safe_id("yt", &url),
                channel: "youtube_meta".into(),
                kind: "video".into(),
                title: title.chars().take(100).collect(),
                virtual_url: url,
                thumb_url: v.get("thumbnail").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                duration_s: dur,
                transcript_excerpt: desc.chars().take(300).collect(),
                tags: vec!["youtube".into(), "virtual".into()],
            });
        }
    }
    items
}

/// 0-MB Virtual Web Media Indexer in Pure Rust (searches metadata & transcripts without downloading videos).
pub fn virtual_search(query: &str, out_path: &Path, limit: usize) -> Result<VirtualMediaIndex> {
    let env_map = load_dotenv_map();
    let mut items = Vec::new();
    items.extend(query_archive_org(query, limit.clamp(1, 6)));
    items.extend(query_wikimedia(query, limit.clamp(1, 6)));
    if let Some(pkey) = env_map.get("PEXELS_API_KEY") {
        items.extend(query_pexels_videos(query, pkey, limit.clamp(1, 4)));
    }
    items.extend(query_youtube_metadata(query, limit.clamp(1, 5)));

    let idx = VirtualMediaIndex {
        query: query.to_string(),
        items,
    };
    idx.save(out_path)?;
    Ok(idx)
}

/// Lazily download ONLY the chosen slices from VirtualMediaIndex into Global Cache + Manifest.
pub fn virtual_materialize(
    index_path: &Path,
    picks_path: &Path,
    manifest_path: &Path,
    media_dir: &Path,
) -> Result<usize> {
    let index = VirtualMediaIndex::load(index_path)?;
    let raw_picks = fs::read_to_string(picks_path)
        .with_context(|| format!("Failed to read materialize picks: {}", picks_path.display()))?;
    let picks: Vec<MaterializePick> = serde_json::from_str(raw_picks.trim_start_matches('\u{feff}'))?;

    let by_id: HashMap<&str, &VirtualMediaItem> = index.items.iter().map(|it| (it.virtual_id.as_str(), it)).collect();
    let mut mf = if manifest_path.is_file() {
        SourceManifest::load(manifest_path)?
    } else {
        SourceManifest { topic: index.query.clone(), sources: Vec::new() }
    };
    let mut existing_ids: HashSet<String> = mf.sources.iter().map(|s| s.id.clone()).collect();

    let cache_dir = PathBuf::from(r"C:\Users\Admin\.gemini\antigravity\scratch\cinecore\global_cache\clips");
    fs::create_dir_all(&cache_dir)?;
    fs::create_dir_all(media_dir.join("videos"))?;
    fs::create_dir_all(media_dir.join("photos"))?;

    let mut added = 0usize;
    for pk in picks {
        let Some(item) = by_id.get(pk.virtual_id.as_str()) else {
            continue;
        };
        let sid = safe_id("vm", &format!("{}_{:.1}_{:.1}", item.virtual_url, pk.start_s, pk.duration_s));
        if existing_ids.contains(&sid) {
            continue;
        }

        if item.kind == "photo" {
            let dest = media_dir.join("photos").join(format!("{sid}.jpg"));
            let st = Command::new("curl.exe")
                .args(["-sSL", "--max-time", "20", "-A", "CineCore/2.0", "-o"])
                .arg(&dest)
                .arg(&item.virtual_url)
                .status()?;
            if !st.success() || !dest.is_file() || fs::metadata(&dest)?.len() < 4096 {
                continue;
            }
            let mut tags = item.tags.clone();
            if !pk.scope.is_empty() && !tags.contains(&pk.scope) {
                tags.insert(0, pk.scope.clone());
            }
            mf.sources.push(SourceEntry {
                id: sid.clone(),
                title: item.title.clone(),
                path: dest.to_string_lossy().to_string(),
                phase: pk.phase.clone(),
                tags,
                ..Default::default()
            });
            existing_ids.insert(sid);
            added += 1;
            continue;
        }

        // Video lazy byte-range slice with global cache reuse
        let cache_file = cache_dir.join(format!("{sid}.mp4"));
        let dest = media_dir.join("videos").join(format!("{sid}.mp4"));
        if !cache_file.is_file() || fs::metadata(&cache_file)?.len() < 50_000 {
            let stream_url = if item.virtual_url.contains("youtube.com") || item.virtual_url.contains("youtu.be") {
                let yt_exe = if Path::new(r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe").is_file() {
                    r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe"
                } else {
                    "yt-dlp"
                };
                let out = Command::new(yt_exe)
                    .args(["--no-warnings", "-f", "best[height<=720][ext=mp4]/bestvideo[height<=720][vcodec^=avc1][ext=mp4]/best/bestvideo", "-g", &item.virtual_url])
                    .output()?;
                let s = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string();
                if s.is_empty() { continue; }
                s
            } else {
                item.virtual_url.clone()
            };

            let st = Command::new("ffmpeg")
                .args([
                    "-hide_banner", "-loglevel", "error", "-y",
                    "-user_agent", "CineCore/2.0", "-rw_timeout", "10000000",
                    "-ss", &format!("{:.2}", pk.start_s.max(0.0)),
                    "-t", &format!("{:.2}", pk.duration_s.clamp(4.0, 20.0)),
                    "-i", &stream_url,
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "22",
                    "-c:a", "aac", "-movflags", "+faststart",
                ])
                .arg(&cache_file)
                .status()?;
            if !st.success() || !cache_file.is_file() || fs::metadata(&cache_file)?.len() < 50_000 {
                let _ = fs::remove_file(&cache_file);
                continue;
            }
        }
        fs::copy(&cache_file, &dest)?;
        let mut tags = item.tags.clone();
        if !pk.scope.is_empty() && !tags.contains(&pk.scope) {
            tags.insert(0, pk.scope.clone());
        }
        mf.sources.push(SourceEntry {
            id: sid.clone(),
            title: if pk.cue.is_empty() { item.title.clone() } else { pk.cue.chars().take(80).collect() },
            path: dest.to_string_lossy().to_string(),
            phase: pk.phase.clone(),
            tags,
            ..Default::default()
        });
        existing_ids.insert(sid);
        added += 1;
    }

    mf.save(manifest_path)?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_and_html_strip_work() {
        assert_eq!(percent_encode("cambodia scam"), "cambodia+scam");
        assert_eq!(strip_html("<p>Hello <b>World</b></p>"), "Hello World");
        assert_ne!(safe_id("ia", "https://a.com/1.mp4"), safe_id("ia", "https://a.com/2.mp4"));
    }
}

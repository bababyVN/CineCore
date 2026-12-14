use crate::net::{extract_domain, run_command_with_timeout};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const WATERMARK_DOMAINS: &[&str] = &[
    "gettyimages",
    "shutterstock",
    "alamy",
    "istockphoto",
    "dreamstime",
    "123rf",
    "depositphotos",
    "vecteezy",
    "stock.adobe",
    "bigstockphoto",
    "canstockphoto",
    "pond5",
    "agefotostock",
    "bridgemanimages",
    "rexfeatures",
    "splashnews",
    "mega-agency",
    "superstock",
    "corbis",
    "fotolia",
    "envato",
    "storyblocks",
    "dissolve.com",
    "masterfile",
    "zoonar",
];

const JUNK_MEDIA_TOKENS: &[&str] = &[
    "favicon",
    "sprite",
    "avatar",
    "emoji",
    "spacer",
    "1x1",
    "pixel.gif",
    "watermark",
    "doubleclick",
    "googlesyndication",
    "gravatar",
    "scorecardresearch",
    "badge",
    "logo-small",
    "/ads/",
    "data:image",
    "toiimg.com/photo/47529300",
    "yimg.com/cv/apiv2",
    "social_default",
    "default-og",
    "brand-logo",
    "site-logo",
    "news-logo",
];

const SLOP_TITLE_TOKENS: &[&str] = &[
    "gameplay",
    "walkthrough",
    "lets play",
    "let's play",
    "speedrun",
    "original soundtrack",
    "nintendo",
    "kirby",
    "roblox",
    "minecraft",
    "fortnite",
    "pokemon",
    "clair obscur",
    "horror stock",
    "ribeyes",
    "heritage pork",
    "shepherding a child",
    "podcast full episode",
    "reaction video",
    "lyric video",
    "karaoke",
];

const BLOCKED_PAGE_DOMAINS: &[&str] = &[
    "instagram.com",
    "facebook.com",
    "fb.com",
    "tiktok.com",
    "x.com",
    "twitter.com",
    "linkedin.com",
    "pinterest.com",
    "wsj.com",
    "ft.com",
    "bloomberg.com",
    "gettyimages.com",
    "shutterstock.com",
    "alamy.com",
    "istockphoto.com",
    "dreamstime.com",
    "123rf.com",
    "depositphotos.com",
];

pub fn is_clean_media_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    if !(low.starts_with("https://") || low.starts_with("http://")) {
        return false;
    }
    let path_only = low.split(['?', '#']).next().unwrap_or(&low);
    if path_only.ends_with(".svg") || path_only.ends_with(".ico") || path_only.ends_with(".gif") {
        return false;
    }
    if WATERMARK_DOMAINS.iter().any(|d| low.contains(d)) {
        return false;
    }
    if JUNK_MEDIA_TOKENS.iter().any(|t| low.contains(t)) {
        return false;
    }
    true
}

pub fn is_clean_candidate_text(title: &str, snippet: &str) -> bool {
    let hay = format!("{title} {snippet}").to_ascii_lowercase();
    !SLOP_TITLE_TOKENS.iter().any(|t| hay.contains(t))
}

pub fn is_blocked_page_domain(url: &str) -> bool {
    let dom = extract_domain(url);
    if dom.is_empty() {
        return true;
    }
    BLOCKED_PAGE_DOMAINS
        .iter()
        .any(|b| dom == *b || dom.ends_with(&format!(".{b}")))
        || WATERMARK_DOMAINS.iter().any(|w| dom.contains(w))
}

pub fn is_direct_video_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    let path_only = low.split(['?', '#']).next().unwrap_or(&low);
    path_only.ends_with(".mp4")
        || path_only.ends_with(".webm")
        || path_only.ends_with(".mov")
        || path_only.ends_with(".m3u8")
        || low.contains("youtube.com/watch")
        || low.contains("youtu.be/")
}

fn parse_png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    None
}

fn parse_jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && i + 7 < bytes.len() {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let chunk = &bytes[12..16];
    if chunk == b"VP8X" && bytes.len() >= 30 {
        let w = 1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
        let h = 1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
        return Some((w, h));
    }
    if chunk == b"VP8 " && bytes.len() >= 30 && bytes[23] == 0x9d && bytes[24] == 0x01 && bytes[25] == 0x2a {
        let w = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3fff;
        let h = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3fff;
        return Some((w, h));
    }
    if chunk == b"VP8L" && bytes.len() >= 25 && bytes[20] == 0x2f {
        let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
        let w = (bits & 0x3fff) + 1;
        let h = ((bits >> 14) & 0x3fff) + 1;
        return Some((w, h));
    }
    None
}

pub fn probe_media_with_ffprobe(path: &Path) -> Result<(u32, u32, f64)> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "stream=codec_type,width,height:format=duration",
        "-of",
        "json",
    ])
    .arg(path);
    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(8))
        .with_context(|| format!("ffprobe timeout/failure on {}", path.display()))?;
    if !out.status.success() {
        bail!("ffprobe failed for {}", path.display());
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let mut width = 0u32;
    let mut height = 0u32;
    if let Some(streams) = v.get("streams").and_then(|s| s.as_array()) {
        for st in streams {
            if st.get("codec_type").and_then(|c| c.as_str()) == Some("video") && width == 0 {
                width = st.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                height = st.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
    }
    let dur = v
        .pointer("/format/duration")
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    Ok((width, height, dur))
}

/// Validates downloaded media magic bytes, size, dimensions, and aspect ratio.
/// Returns `(width, height, duration_s)` on success.
pub fn verify_downloaded_media(
    path: &Path,
    expected_kind: &str,
    min_short_side: u32,
) -> Result<(u32, u32, f64)> {
    if !path.is_file() {
        bail!("Media file missing: {}", path.display());
    }
    let sz = fs::metadata(path)?.len();
    let min_bytes = if expected_kind == "photo" { 6_144 } else { 50_000 };
    if sz < min_bytes {
        bail!("Media too small ({sz} bytes < {min_bytes}): {}", path.display());
    }

    let (w, h, dur) = if expected_kind == "photo" {
        let head = fs::read(path)?;
        let quick = parse_jpeg_dims(&head)
            .or_else(|| parse_png_dims(&head))
            .or_else(|| parse_webp_dims(&head));
        if let Some((pw, ph)) = quick {
            (pw, ph, 0.0)
        } else {
            probe_media_with_ffprobe(path)?
        }
    } else {
        let (vw, vh, d) = probe_media_with_ffprobe(path)?;
        if d < 1.0 {
            bail!("Video duration too short ({d:.2}s): {}", path.display());
        }
        (vw, vh, d)
    };

    if w == 0 || h == 0 {
        bail!("Zero resolution ({w}x{h}) for {}", path.display());
    }
    if w.min(h) < min_short_side {
        bail!(
            "Resolution {}x{} below min_short_side={min_short_side}: {}",
            w,
            h,
            path.display()
        );
    }
    let aspect = (w as f64) / (h as f64);
    if !(0.35..=3.80).contains(&aspect) {
        bail!("Extreme aspect ratio {aspect:.2} ({w}x{h}): {}", path.display());
    }
    Ok((w, h, dur))
}

pub fn tokenize_terms(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for raw in text.split_whitespace() {
        if raw.starts_with('-') {
            continue;
        }
        let low = raw.to_lowercase();
        for piece in low.split(|c: char| !c.is_alphanumeric()) {
            if piece.chars().count() < 2 {
                continue;
            }
            if matches!(
                piece,
                "the" | "and" | "for" | "with" | "from" | "that" | "this" | "into" | "about" | "in" | "of" | "on" | "to"
            ) {
                continue;
            }
            out.insert(piece.to_string());
        }
    }
    out
}

pub fn score_candidate(
    query: &str,
    title: &str,
    snippet: &str,
    media_url: &str,
    provider: &str,
    width: u32,
    height: u32,
    phase: &str,
) -> f64 {
    let q_terms = tokenize_terms(query);
    let hay = format!("{title} {snippet} {media_url}").to_ascii_lowercase();
    let h_terms = tokenize_terms(&hay);

    let overlap_ratio = if q_terms.is_empty() {
        0.4
    } else {
        let hits = q_terms.iter().filter(|t| h_terms.contains(*t) || hay.contains(t.as_str())).count();
        hits as f64 / q_terms.len() as f64
    };

    let authority = match provider {
        "tmdb" => 26.0,
        "wikipedia" => 24.0,
        "mixkit_video" => 22.0,
        "tvmaze" => 22.0,
        "pexels_video" | "pixabay_video" => 21.0,
        "wikimedia" => 20.0,
        "pexels" => 19.0,
        "nasa_media" | "brave_images" => 18.0,
        "searxng" => 17.0,
        "openverse" | "wikimedia_video" => 16.0,
        "bing_news_rss" | "web_sniffer" => 15.0,
        "archive_org" => 14.0,
        "youtube_api" | "youtube_meta" => 12.0,
        _ => 10.0,
    };

    let mut score = overlap_ratio * 58.0 + authority;

    let short_side = width.min(height);
    if short_side >= 1080 {
        score += 10.0;
    } else if short_side >= 720 {
        score += 7.0;
    } else if short_side >= 480 {
        score += 4.0;
    } else if short_side >= 360 {
        score += 1.0;
    }
    if width > height && width > 0 {
        score += 4.0;
    }

    let phase_low = phase.to_ascii_lowercase();
    if phase_low == "now" && (hay.contains("2024") || hay.contains("2025") || hay.contains("2026") || hay.contains("recent") || hay.contains("premiere")) {
        score += 5.0;
    } else if phase_low == "then" && (hay.contains("198") || hay.contains("199") || hay.contains("200") || hay.contains("still") || hay.contains("film")) {
        score += 4.0;
    }

    score.clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_terms_ignores_negative_operators_and_keeps_unicode() {
        let terms = tokenize_terms("Sihanoukville raid lừa đảo 孤注一掷 -watermark -gameplay");
        assert!(terms.contains("sihanoukville"));
        assert!(terms.contains("raid"));
        assert!(terms.contains("lừa"));
        assert!(terms.contains("đảo"));
        assert!(terms.contains("孤注一掷"));
        assert!(!terms.contains("watermark"));
        assert!(!terms.contains("gameplay"));
    }
}

use crate::{BeatTier, CartridgeSpec, DirectorBlueprint, MediaMode, Mood, StoryNode};
use anyhow::{bail, Context, Result};
use regex::Regex;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct SrtCue {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

fn parse_srt_ts(ts: &str) -> Result<u64> {
    let norm = ts.trim().replace(',', ".");
    let parts: Vec<&str> = norm.split(':').collect();
    if parts.len() != 3 {
        bail!("Invalid SRT timestamp: {ts}");
    }
    let h: u64 = parts[0].parse()?;
    let m: u64 = parts[1].parse()?;
    let sec_parts: Vec<&str> = parts[2].split('.').collect();
    let s: u64 = sec_parts[0].parse()?;
    let ms: u64 = if sec_parts.len() > 1 {
        let mut frac = sec_parts[1].to_string();
        while frac.len() < 3 {
            frac.push('0');
        }
        frac[..3].parse().unwrap_or(0)
    } else {
        0
    };
    Ok(((h * 3600 + m * 60 + s) * 1000) + ms)
}

pub fn parse_srt(raw: &str) -> Result<Vec<SrtCue>> {
    let clean = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let tag_re = Regex::new(r"<[^>]+>").unwrap();
    let ts_re = Regex::new(r"(\d{2}:\d{2}:\d{2}[,\.]\d{1,3})\s*-->\s*(\d{2}:\d{2}:\d{2}[,\.]\d{1,3})").unwrap();

    let mut cues = Vec::new();
    for block in clean.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let mut ts_line_idx = None;
        for (i, line) in lines.iter().enumerate() {
            if ts_re.is_match(line) {
                ts_line_idx = Some(i);
                break;
            }
        }
        let Some(ti) = ts_line_idx else { continue };
        let caps = ts_re.captures(lines[ti]).unwrap();
        let start_ms = parse_srt_ts(&caps[1])?;
        let end_ms = parse_srt_ts(&caps[2])?;
        if end_ms <= start_ms {
            continue;
        }
        let idx = if ti > 0 {
            lines[0].parse::<usize>().unwrap_or(cues.len() + 1)
        } else {
            cues.len() + 1
        };
        let raw_text = lines[ti + 1..].join(" ");
        let plain = tag_re.replace_all(&raw_text, "").split_whitespace().collect::<Vec<_>>().join(" ");
        if !plain.is_empty() {
            cues.push(SrtCue { index: idx, start_ms, end_ms, text: plain });
        }
    }
    Ok(cues)
}

fn strip_inline_tags(text: &str) -> (String, Option<String>, Option<String>) {
    let vis_re = Regex::new(r"(?i)\[VISUAL:\s*([^\]]+)\]").unwrap();
    let hero_re = Regex::new(r"(?i)\[HERO:\s*([^\]]+)\]").unwrap();

    let visual_override = vis_re.captures(text).map(|c| c[1].trim().to_string());
    let hero_override = hero_re.captures(text).map(|c| c[1].trim().to_string());

    let cleaned = vis_re.replace_all(text, "");
    let cleaned = hero_re.replace_all(&cleaned, "");
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    (cleaned, visual_override, hero_override)
}

fn infer_mood(text: &str) -> Mood {
    let low = text.to_ascii_lowercase();
    if ["scream", "chaos", "rushing", "panic", "crash", "chase", "run", "shout", "explosion", "fight"]
        .iter()
        .any(|k| low.contains(k))
    {
        Mood::Action
    } else if ["worried", "danger", "risk", "threat", "storm", "nervous", "fear", "shocked", "froze"]
        .iter()
        .any(|k| low.contains(k))
    {
        Mood::Tense
    } else if ["remember", "classic", "nineties", "1990", "childhood", "decades", "nostalgia", "legendary", "memory"]
        .iter()
        .any(|k| low.contains(k))
    {
        Mood::Nostalgic
    } else if ["today", "years later", "still", "reunion", "quiet", "tribute", "legacy", "journey"]
        .iter()
        .any(|k| low.contains(k))
    {
        Mood::Reflective
    } else if ["warm", "bond", "family", "smile", "christmas", "heart", "love", "hug"]
        .iter()
        .any(|k| low.contains(k))
    {
        Mood::Warm
    } else {
        Mood::Neutral
    }
}

fn detect_section(text: &str) -> Option<(u32, String)> {
    let re = Regex::new(r"(?i)^(?:number|part|chapter|#)\s*(\d{1,2})\b[:.\-\s]*(.*)$").unwrap();
    let caps = re.captures(text.trim())?;
    let num: u32 = caps[1].parse().ok()?;
    let rest = caps[2].trim();
    let title = rest
        .split(['.', '!', '?'])
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(48)
        .collect::<String>();
    Some((num, title))
}

fn is_now_segment(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    ["today", "nowadays", "years later", "reunion", "walk of fame", "recently", "2024", "2025", "2026", "in present", "currently"]
        .iter()
        .any(|k| low.contains(k))
}

fn is_quote_segment(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    text.contains('"')
        || text.contains('“')
        || ["said", "screamed", "improvised", "famous line", "quoted", "shouted", "told"]
            .iter()
            .any(|k| low.contains(k))
}

fn extract_quote_keywords(text: &str) -> Vec<String> {
    let q_re = Regex::new(r#"[A-Za-z0-9']{4,}"#).unwrap();
    let stop = ["that", "this", "with", "from", "they", "were", "have", "been", "when", "into", "about", "there", "their", "what", "which"];
    let mut kws = Vec::new();
    for m in q_re.find_iter(text) {
        let w = m.as_str().trim_matches('\'').to_ascii_lowercase();
        if !stop.contains(&w.as_str()) && !kws.contains(&w) {
            kws.push(w);
        }
        if kws.len() >= 6 {
            break;
        }
    }
    kws
}

fn split_sentences(text: &str, max_chunks: usize) -> Vec<String> {
    if max_chunks <= 1 {
        return vec![text.to_string()];
    }
    let parts: Vec<String> = text
        .split_inclusive(['.', '!', '?', ';', ','])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let total_parts = parts.len().max(1);
    if total_parts >= max_chunks {
        let mut grouped = vec![String::new(); max_chunks];
        for (i, p) in parts.into_iter().enumerate() {
            let slot = (i * max_chunks / total_parts).min(max_chunks - 1);
            if !grouped[slot].is_empty() {
                grouped[slot].push(' ');
            }
            grouped[slot].push_str(&p);
        }
        return grouped.into_iter().filter(|g| !g.is_empty()).collect();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < max_chunks * 2 {
        return vec![text.to_string()];
    }
    let chunk_words = (words.len() + max_chunks - 1) / max_chunks;
    words
        .chunks(chunk_words.max(1))
        .map(|c| c.join(" "))
        .collect()
}

pub fn compile_blueprint_from_srt(
    project_name: &str,
    video_title: &str,
    srt_path: &Path,
    voice_path: &str,
    bgm_path: &str,
    cartridge: &CartridgeSpec,
) -> Result<DirectorBlueprint> {
    let raw = fs::read_to_string(srt_path)
        .with_context(|| format!("Failed to read SRT: {}", srt_path.display()))?;
    let cues = parse_srt(&raw)?;
    if cues.is_empty() {
        bail!("SRT file contains 0 subtitle cues: {}", srt_path.display());
    }

    // Group overly short cues up to cartridge min/max pacing while keeping section starts separate
    let target_clip_ms = ((cartridge.min_clip_ms + cartridge.max_clip_ms) / 2).max(2200);
    let mut grouped: Vec<(u64, u64, String)> = Vec::new();
    for cue in cues {
        let (clean_txt, _, _) = strip_inline_tags(&cue.text);
        let starts_section = detect_section(&clean_txt).is_some() || is_now_segment(&clean_txt);
        if let Some(last) = grouped.last_mut() {
            let cur_span = last.1.saturating_sub(last.0);
            let combined_span = cue.end_ms.saturating_sub(last.0);
            let has_override = cue.text.to_ascii_uppercase().contains("[VISUAL:") || cue.text.to_ascii_uppercase().contains("[HERO:");
            if !starts_section && !has_override && (cur_span < cartridge.min_clip_ms || combined_span <= target_clip_ms) {
                last.1 = cue.end_ms;
                if !last.2.is_empty() {
                    last.2.push(' ');
                }
                last.2.push_str(&cue.text);
                continue;
            }
        }
        grouped.push((cue.start_ms, cue.end_ms, cue.text));
    }

    // Split overly long blocks (> hero_max_clip_ms / max_clip_ms)
    let mut raw_nodes: Vec<(u64, u64, String)> = Vec::new();
    let split_threshold = cartridge.max_clip_ms.max(3600);
    for (s_ms, e_ms, text) in grouped {
        let dur = e_ms.saturating_sub(s_ms);
        let (clean_txt, vis_ov, hero_ov) = strip_inline_tags(&text);
        let cap = if hero_ov.is_some() || detect_section(&clean_txt).is_some() {
            cartridge.hero_max_clip_ms.max(split_threshold)
        } else {
            split_threshold
        };
        if dur > cap + 900 && vis_ov.is_none() && hero_ov.is_none() {
            let pieces = ((dur as f64 / target_clip_ms as f64).round() as usize).clamp(2, 4);
            let sub_texts = split_sentences(&clean_txt, pieces);
            let actual_n = sub_texts.len().max(1) as u64;
            let step = dur / actual_n;
            for (k, st) in sub_texts.into_iter().enumerate() {
                let ns = s_ms + (k as u64) * step;
                let ne = if k as u64 + 1 == actual_n { e_ms } else { s_ms + ((k as u64 + 1) * step) };
                raw_nodes.push((ns, ne, st));
            }
        } else {
            raw_nodes.push((s_ms, e_ms, text));
        }
    }

    // Force contiguous 0ms-gap timeline starting at 0
    if let Some(first) = raw_nodes.first_mut() {
        first.0 = 0;
    }
    for i in 1..raw_nodes.len() {
        let prev_end = raw_nodes[i - 1].1;
        let cur_start = raw_nodes[i].0;
        if cur_start != prev_end {
            raw_nodes[i - 1].1 = cur_start.max(raw_nodes[i - 1].0 + 500);
            raw_nodes[i].0 = raw_nodes[i - 1].1;
        }
    }

    let mut seen_section = false;
    let mut nodes = Vec::with_capacity(raw_nodes.len());
    for (i, (s_ms, e_ms, orig_text)) in raw_nodes.into_iter().enumerate() {
        let (clean_txt, vis_ov, hero_ov) = strip_inline_tags(&orig_text);
        let sec = detect_section(&clean_txt);
        if sec.is_some() {
            seen_section = true;
        }
        let is_now = is_now_segment(&clean_txt);
        let is_quote = !is_now && hero_ov.is_none() && sec.is_none() && is_quote_segment(&clean_txt);

        let tier = if hero_ov.is_some() || i == 0 || sec.is_some() || is_now {
            BeatTier::Hero
        } else if is_quote {
            BeatTier::Quote
        } else {
            BeatTier::Broll
        };

        let media_mode = if is_now {
            MediaMode::Photo
        } else {
            MediaMode::Film
        };

        let (section_number, section_title, is_section_start, lower_third_label) = match sec {
            Some((n, t)) => {
                let lbl = if t.is_empty() { format!("Number {n}") } else { format!("{n}. {t}") };
                (Some(n), t, true, lbl)
            }
            None => (None, String::new(), false, String::new()),
        };

        let is_hook = !seen_section && s_ms < 25_000;
        let is_title_card = i == 0;
        let mood = infer_mood(&clean_txt);
        let visual_cue = vis_ov.unwrap_or_else(|| {
            if is_now {
                format!("Present day candid portrait or event photo of subject, editorial style: {clean_txt}")
            } else {
                clean_txt.clone()
            }
        });
        let quote_keywords = if tier == BeatTier::Quote {
            extract_quote_keywords(&clean_txt)
        } else {
            Vec::new()
        };

        nodes.push(StoryNode {
            id: i + 1,
            start_ms: s_ms,
            end_ms: e_ms.max(s_ms + 500),
            narration: clean_txt,
            visual_cue,
            tier,
            media_mode,
            mood,
            section_number,
            section_title,
            is_hook,
            is_title_card,
            is_section_start,
            lower_third_label,
            required_source_id: hero_ov,
            required_scope: None,
            required_phase: None,
            quote_keywords,
            required_scene_id: None,
            preferred_scene_ids: Vec::new(),
            required_characters: Vec::new(),
            dense_2fps_action: false,
            narrative_arc: None,
        });
    }

    Ok(DirectorBlueprint {
        project_name: project_name.to_string(),
        video_title: video_title.to_string(),
        watermark_label: "CINECORE".to_string(),
        voice_path: voice_path.to_string(),
        srt_path: srt_path.to_string_lossy().to_string(),
        bgm_path: bgm_path.to_string(),
        nodes,
    })
}

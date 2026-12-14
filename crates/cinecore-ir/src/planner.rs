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

fn detect_script_language_hint(text: &str) -> String {
    let mut ja = 0usize;
    let mut ko = 0usize;
    let mut zh = 0usize;
    let mut vi = 0usize;
    let mut cyr = 0usize;
    let mut th = 0usize;
    let mut ar = 0usize;
    let mut latin = 0usize;
    let vi_chars = "ăâđêôơưĂÂĐÊÔƠƯáàảãạấầẩẫậắằẳẵặéèẻẽẹếềểễệíìỉĩịóòỏõọốồổỗộớờởỡợúùủũụứừửữựýỳỷỹỵ";
    for ch in text.chars() {
        let u = ch as u32;
        if (0x3040..=0x30FF).contains(&u) {
            ja += 1;
        } else if (0xAC00..=0xD7AF).contains(&u) {
            ko += 1;
        } else if (0x4E00..=0x9FFF).contains(&u) {
            zh += 1;
        } else if (0x0400..=0x04FF).contains(&u) {
            cyr += 1;
        } else if (0x0E00..=0x0E7F).contains(&u) {
            th += 1;
        } else if (0x0600..=0x06FF).contains(&u) {
            ar += 1;
        } else if vi_chars.contains(ch) {
            vi += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    if ja >= 3 {
        "ja".to_string()
    } else if ko >= 3 {
        "ko".to_string()
    } else if zh >= 4 {
        "zh".to_string()
    } else if cyr >= 4 {
        "ru".to_string()
    } else if th >= 4 {
        "th".to_string()
    } else if ar >= 4 {
        "ar".to_string()
    } else if vi >= 2 {
        "vi".to_string()
    } else if latin >= 6 {
        "en".to_string()
    } else {
        "auto".to_string()
    }
}

fn infer_mood(text: &str) -> Mood {
    let low = text.to_lowercase();
    if [
        // EN
        "scream", "chaos", "rushing", "panic", "crash", "chase", "run", "shout", "explosion", "fight",
        // VI
        "hét", "hoảng loạn", "bỏ chạy", "truy đuổi", "va chạm", "nổ", "đánh nhau", "hỗn loạn", "tấn công", "đột kích",
        // ES / FR / CJK / RU
        "gritó", "caos", "fuite", "explosion", "尖叫", "混乱", "追逐", "逃跑", "悲鳴", "パニック", "паника", "погоня",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Action
    } else if [
        "worried", "danger", "risk", "threat", "storm", "nervous", "fear", "shocked", "froze",
        "nguy hiểm", "đe dọa", "rủi ro", "lo lắng", "sợ hãi", "bàng hoàng", "đáng sợ", "căng thẳng", "lừa đảo", "cạm bẫy",
        "peligro", "menace", "peut", "危险", "恐惧", "恐怖", "詐欺", "危険", "угроза", "страх",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Tense
    } else if [
        "tragic", "cry", "tears", "died", "victim", "grief", "lonely", "heartbreak", "suicide",
        "nạn nhân", "khóc", "nước mắt", "bi kịch", "đau đớn", "tuyệt vọng", "tự tử", "mất tích", "cô độc",
        "悲剧", "受害者", "眼泪", "被害者", "涙", "víctima", "tragedia", "жертва", "трагедия",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Sad
    } else if [
        "laugh", "funny", "joke", "hilarious", "ridiculous", "comedy", "meme", "absurd",
        "hài hước", "buồn cười", "bật cười", "trò đùa", "lố bịch", "搞笑", "笑死", "爆笑", "笑い", "смешно",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Funny
    } else if [
        "why ", "how ", "secret", "mystery", "hidden", "truth", "question", "discover",
        "bí mật", "bí ẩn", "sự thật", "tại sao", "làm sao", "điều tra", "bật mí", "ẩn số",
        "秘密", "真相", "为什么", "謎", "真相", "секрет", "тайна",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Curious
    } else if [
        "remember", "classic", "nineties", "1990", "childhood", "decades", "nostalgia", "legendary", "memory",
        "ký ức", "hồi ức", "thập niên", "tuổi thơ", "kinh điển", "huyền thoại", "ngày xưa", "hoài niệm",
        "回忆", "童年", "经典", "懐かしい", "思い出", "recuerdo", "souvenir", "воспоминания",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Nostalgic
    } else if [
        "today", "years later", "still", "reunion", "quiet", "tribute", "legacy", "journey",
        "hiện tại", "sau nhiều năm", "hành trình", "di sản", "tĩnh lặng", "suy ngẫm", "bài học",
        "如今", "后来", "人生", "その後", "振り返る", "legado", "сегодня",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Reflective
    } else if [
        "warm", "bond", "family", "smile", "christmas", "heart", "love", "hug",
        "gia đình", "nụ cười", "ấm áp", "yêu thương", "ôm", "tình thân", "hy vọng",
        "温暖", "家人", "微笑", "愛", "温もり", "familia", "amour", "семья",
    ]
    .iter()
    .any(|k| low.contains(k))
    {
        Mood::Warm
    } else {
        Mood::Neutral
    }
}

fn detect_section(text: &str) -> Option<(u32, String)> {
    let trimmed = text.trim();
    let re = Regex::new(
        r"(?i)^(?:number|part|chapter|section|top|phần|chương|mục|bước|capítulo|partie|teil|часть|глава|#)\s*(\d{1,2})\b[:.\-\s]*(.*)$",
    )
    .unwrap();
    if let Some(caps) = re.captures(trimmed) {
        let num: u32 = caps[1].parse().ok()?;
        let rest = caps[2].trim();
        let title = rest
            .split(['.', '!', '?', '。', '！', '？'])
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(48)
            .collect::<String>();
        return Some((num, title));
    }
    let cjk_re = Regex::new(r"^第\s*(\d{1,2})\s*[章回部分集幕节][:：.\-\s]*(.*)$").unwrap();
    if let Some(caps) = cjk_re.captures(trimmed) {
        let num: u32 = caps[1].parse().ok()?;
        let rest = caps[2].trim();
        let title = rest
            .split(['.', '!', '?', '。', '！', '？'])
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(48)
            .collect::<String>();
        return Some((num, title));
    }
    None
}

fn is_now_segment(text: &str) -> bool {
    let low = text.to_lowercase();
    [
        "today", "nowadays", "years later", "reunion", "walk of fame", "recently", "in present", "currently",
        "hiện tại", "ngày nay", "hôm nay", "sau nhiều năm", "gần đây", "bây giờ",
        "hoy", "actualmente", "aujourd'hui", "heute", "сегодня", "сейчас",
        "今天", "如今", "现在", "现在", "最近", "現在", "今日", "오늘",
        "2024", "2025", "2026", "2027", "2028",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn is_quote_segment(text: &str) -> bool {
    let low = text.to_lowercase();
    ['"', '“', '”', '«', '»', '「', '」', '『', '』']
        .iter()
        .any(|q| text.contains(*q))
        || [
            "said", "screamed", "improvised", "famous line", "quoted", "shouted", "told",
            "nói", "hét lên", "tuyên bố", "trích dẫn", "kể lại", "thú nhận",
            "dijo", "gritó", "dit", "说", "喊", "表示", "言った", "語った", "말했다", "сказал",
        ]
        .iter()
        .any(|k| low.contains(k))
}

fn extract_quote_keywords(text: &str) -> Vec<String> {
    let stop = [
        "that", "this", "with", "from", "they", "were", "have", "been", "when", "into", "about", "there", "their", "what", "which",
        "của", "những", "trong", "được", "không", "rằng", "người", "này", "đó", "như", "với", "cho",
    ];
    let mut kws = Vec::new();
    for raw in text.split(|c: char| !c.is_alphanumeric() && c != '\'') {
        let w = raw.trim_matches('\'').to_lowercase();
        let min_len = if w.is_ascii() { 4 } else { 2 };
        if w.chars().count() >= min_len && !stop.contains(&w.as_str()) && !kws.contains(&w) {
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
        .split_inclusive(['.', '!', '?', ';', ',', '。', '！', '？', '；', '，', '、'])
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
    if words.len() >= max_chunks * 2 {
        let chunk_words = (words.len() + max_chunks - 1) / max_chunks;
        return words
            .chunks(chunk_words.max(1))
            .map(|c| c.join(" "))
            .collect();
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() >= max_chunks * 4 {
        let chunk_chars = (chars.len() + max_chunks - 1) / max_chunks;
        return chars
            .chunks(chunk_chars.max(1))
            .map(|c| c.iter().collect::<String>())
            .collect();
    }
    vec![text.to_string()]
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
    let mut blk_idx = 0usize;
    let mut blk_start_ms = 0u64;
    let mut blk_count = 0usize;
    let mut prev_was_now = false;
    let mut all_narration = String::new();

    let mut nodes = Vec::with_capacity(raw_nodes.len());
    for (i, (s_ms, e_ms, orig_text)) in raw_nodes.into_iter().enumerate() {
        let (clean_txt, vis_ov, hero_ov) = strip_inline_tags(&orig_text);
        if !all_narration.is_empty() {
            all_narration.push(' ');
        }
        all_narration.push_str(&clean_txt);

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

        let new_block = i == 0
            || sec.is_some()
            || hero_ov.is_some()
            || is_now != prev_was_now
            || tier == BeatTier::Quote
            || blk_count >= 4
            || s_ms.saturating_sub(blk_start_ms) >= 15_000;
        if new_block {
            blk_idx += 1;
            blk_start_ms = s_ms;
            blk_count = 1;
        } else {
            blk_count += 1;
        }
        prev_was_now = is_now;
        let visual_block_id = Some(format!("blk_{blk_idx:03}"));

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
            visual_block_id,
            ..Default::default()
        });
    }

    let language = detect_script_language_hint(&all_narration);

    Ok(DirectorBlueprint {
        project_name: project_name.to_string(),
        video_title: video_title.to_string(),
        watermark_label: "CINECORE".to_string(),
        voice_path: voice_path.to_string(),
        srt_path: srt_path.to_string_lossy().to_string(),
        bgm_path: bgm_path.to_string(),
        language,
        nodes,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn multilingual_srt_planner_handles_vi_cjk_and_visual_blocks() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let vi_srt = std::env::temp_dir().join(format!("cinecore_vi_{uniq}.srt"));
        fs::write(
            &vi_srt,
            "\
1
00:00:00,000 --> 00:00:04,000
Phần 1: Đường dây lừa đảo xuyên quốc gia.

2
00:00:04,200 --> 00:00:08,500
Nạn nhân hoảng loạn bỏ chạy trong hỗn loạn.

3
00:00:08,700 --> 00:00:13,000
Họ nói: \"Chúng tôi bị giam giữ sau hàng rào dây thép gai\".

4
00:00:13,200 --> 00:00:17,000
Hôm nay trong năm 2026 nhiều khu phức hợp vẫn bị phong tỏa.
",
        )
        .unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"docu\"\n").unwrap();
        let bp_vi = compile_blueprint_from_srt("ViDemo", "ViTitle", &vi_srt, "", "", &spec).unwrap();
        let _ = fs::remove_file(&vi_srt);
        assert_eq!(bp_vi.language, "vi");
        assert_eq!(bp_vi.nodes.len(), 4);
        assert_eq!(bp_vi.nodes[0].section_number, Some(1));
        assert_eq!(bp_vi.nodes[1].mood, Mood::Action);
        assert_eq!(bp_vi.nodes[2].tier, BeatTier::Quote);
        assert!(bp_vi.nodes[2].quote_keywords.contains(&"chúng".to_string()));
        assert_eq!(bp_vi.nodes[3].media_mode, MediaMode::Photo);
        assert!(bp_vi.nodes.iter().all(|n| n.visual_block_id.is_some()));

        let ja_srt = std::env::temp_dir().join(format!("cinecore_ja_{uniq}.srt"));
        fs::write(
            &ja_srt,
            "\
1
00:00:00,000 --> 00:00:04,000
第1章 詐欺拠点の秘密。

2
00:00:04,200 --> 00:00:08,500
被害者は「危険な場所だ」と語った。
",
        )
        .unwrap();
        let bp_ja = compile_blueprint_from_srt("JaDemo", "JaTitle", &ja_srt, "", "", &spec).unwrap();
        let _ = fs::remove_file(&ja_srt);
        assert_eq!(bp_ja.language, "ja");
        assert_eq!(bp_ja.nodes[0].section_number, Some(1));
        assert_eq!(bp_ja.nodes[1].tier, BeatTier::Quote);
    }
}

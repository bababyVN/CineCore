use crate::{BeatTier, CartridgeSpec, DirectorBlueprint, MediaMode, Mood, StoryNode};
use anyhow::{bail, Context, Result};
use regex::Regex;
use std::fs;
use std::path::Path;

// Editorial beat bounds. These cap automatic planning only. When a recorded
// voice clock exists, its approved SRT boundaries remain authoritative.
const MIN_AUTO_BEAT_MS: u64 = 300;
const MAX_AUTO_BEAT_MS: u64 = 8_000;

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
    let ts_re = Regex::new(r"^([0-9]{2}:[0-5][0-9]:[0-5][0-9][,.][0-9]{1,3})\s*-->\s*([0-9]{2}:[0-5][0-9]:[0-5][0-9][,.][0-9]{1,3})(?:\s|$)").unwrap();
    let separator = Regex::new(r"\n[ \t]*\n").unwrap();

    let mut cues = Vec::new();
    for (num, block) in separator.split(&clean).enumerate() {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(ti) = lines.iter().position(|line| line.contains("-->")) else {
            if lines[0].parse::<usize>().is_ok() {
                bail!("Missing SRT time range in block {}", num + 1);
            }
            continue;
        };
        let caps = ts_re.captures(lines[ti])
            .with_context(|| format!("Invalid SRT timestamp in block {}: {}", num + 1, lines[ti]))?;
        if lines[ti + 1..].iter().any(|line| ts_re.is_match(line)) {
            bail!("Missing blank line between cues in SRT block {}", num + 1);
        }
        let start_ms = parse_srt_ts(&caps[1])?;
        let end_ms = parse_srt_ts(&caps[2])?;
        if end_ms <= start_ms {
            bail!("Non-positive SRT duration in block {}: {}", num + 1, lines[ti]);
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

fn direction_tags()->&'static Regex {
    static PATTERN: std::sync::OnceLock<Regex>=std::sync::OnceLock::new();
    PATTERN.get_or_init(||Regex::new(r"(?i)\[(SHOW|AVOID|SYNC|ROLE|CAUSE):\s*([^\]]*)\]").unwrap())
}

fn parse_direction(text:&str)->Result<crate::ShotDirection>{
    let mut d=crate::ShotDirection::default();
    let mut role_set=false;
    for tag in direction_tags().captures_iter(text) {
        let value=tag[2].trim();
        if value.is_empty(){bail!("Empty [{}] direction",&tag[1]);}
        match tag[1].to_ascii_uppercase().as_str(){
            "CAUSE"=>{
                if d.cause_beat.is_some(){bail!("Only one CAUSE per beat");}
                d.cause_beat=Some(value.parse().context("CAUSE requires a preceding beat ID")?);
            },
            "SHOW"=>d.must_show.push(value.into()),
            "AVOID"=>d.avoid.push(value.into()),
            "ROLE"=>{
                if role_set {bail!("Use one ROLE per beat");}
                d.role=serde_json::from_value(serde_json::Value::String(value.to_ascii_lowercase()))
                    .with_context(||format!("Unknown shot role {value}"))?;
                role_set=true;
            },
            "SYNC"=>{
                if d.sync.is_some(){bail!("Use one SYNC per beat");}
                let (phrase,event)=value.split_once("=>").context("Use [SYNC: spoken words => visible event]")?;
                if phrase.trim().is_empty() || event.trim().is_empty(){bail!("Empty SYNC phrase or event");}
                d.sync=Some(crate::ActionSync{phrase:phrase.trim().into(),event:event.trim().into(),..Default::default()});
            },
            _=>unreachable!(),
        }
    }
    Ok(d)
}

fn authored(text:&str)->bool{
    let upper=text.to_ascii_uppercase();
    upper.contains("[VISUAL:") || upper.contains("[HERO:") || direction_tags().is_match(text)
}

fn strip_inline_tags(text: &str) -> (String, Option<String>, Option<String>) {
    let vis_re = Regex::new(r"(?i)\[VISUAL:\s*([^\]]+)\]").unwrap();
    let hero_re = Regex::new(r"(?i)\[HERO:\s*([^\]]+)\]").unwrap();

    let visual_override = vis_re.captures(text).map(|c| c[1].trim().to_string());
    let hero_override = hero_re.captures(text).map(|c| c[1].trim().to_string());

    let cleaned = vis_re.replace_all(text, "");
    let cleaned = hero_re.replace_all(&cleaned, "");
    let cleaned = direction_tags().replace_all(&cleaned, "");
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
    // A year or a present tense adverb says nothing about shot type.
    let low = text.to_lowercase();
    [
        "then vs now", "then and now", "then & now", "before and after portrait",
        "chân dung hiện tại", "ảnh ngày ấy và bây giờ", "ảnh trước và sau",
        "portrait aujourd'hui", "昔と今の写真", "今昔对比照",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn is_quote_segment(text: &str) -> bool {
    let low = text.to_lowercase();
    let quoted=[('"','"'),('“','”'),('«','»'),('「','」'),('『','』')].iter()
        .any(|&(l,r)|text.split_once(l).is_some_and(|(_,after)|after.split_once(r).is_some_and(|(s,_)|!s.trim().is_empty())));
    quoted && [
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

fn normalize_caption_spans(mut spans: Vec<(u64, u64, String)>, voice_path: &str) -> Result<Vec<(u64, u64, String)>> {
    // Rolling captions often overlap by a few milliseconds. Keep the later
    // cue's clock and trim the previous cue instead of shifting narration.
    spans.sort_by_key(|(start, _, _)| *start);
    let mut repaired = Vec::with_capacity(spans.len());
    for (start, end, text) in spans {
        if end <= start || text.trim().is_empty() {
            continue;
        }
        if let Some((prev_start, prev_end, _)) = repaired.last().cloned() {
            if start <= prev_start {
                // Same-start rolling captions have no stable first beat.
                // Keep newest cue rather than emitting a zero-length span.
                repaired.pop();
            } else if start < prev_end {
                if let Some((_, end, _)) = repaired.last_mut() {
                    *end = start;
                }
            }
        }
        if end > start {
            repaired.push((start, end, text));
        }
    }
    if repaired.is_empty() {
        bail!("SRT contains no usable caption spans after overlap repair");
    }

    // Never invent boundaries against a real recording. The verified voice
    // clock is handled later by prosody alignment.
    if !voice_path.trim().is_empty() {
        return Ok(repaired);
    }

    let mut out = Vec::with_capacity(repaired.len());
    for (start, end, text) in repaired {
        let duration = end.saturating_sub(start);
        if duration > MAX_AUTO_BEAT_MS && !authored(&text) {
            let pieces = ((duration + MAX_AUTO_BEAT_MS - 1) / MAX_AUTO_BEAT_MS) as usize;
            let parts = split_sentences(&text, pieces.max(2));
            let count = parts.len().max(1) as u64;
            let step = duration / count;
            for (i, part) in parts.into_iter().enumerate() {
                let s = start + i as u64 * step;
                let e = if i as u64 + 1 == count { end } else { start + (i as u64 + 1) * step };
                if e > s {
                    out.push((s, e, part));
                }
            }
        } else {
            out.push((start, end, text));
        }
    }

    // Tiny caption fragments carry little editorial meaning. Merge them with
    // the following cue when possible, otherwise with the preceding cue.
    let mut merged: Vec<(u64, u64, String)> = Vec::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        let span = &out[i];
        if span.1.saturating_sub(span.0) < MIN_AUTO_BEAT_MS && i + 1 < out.len() {
            let next = &out[i + 1];
            let text = if span.2.trim().is_empty() {
                next.2.clone()
            } else if next.2.trim().is_empty() {
                span.2.clone()
            } else {
                format!("{} {}", span.2, next.2)
            };
            merged.push((span.0, next.1, text));
            i += 2;
            continue;
        }
        merged.push(span.clone());
        i += 1;
    }
    if merged.len() > 1 && merged.last().is_some_and(|x| x.1.saturating_sub(x.0) < MIN_AUTO_BEAT_MS) {
        let last = merged.pop().unwrap();
        let prev = merged.last_mut().unwrap();
        prev.1 = last.1;
        if !prev.2.is_empty() { prev.2.push(' '); }
        prev.2.push_str(&last.2);
    }
    Ok(merged)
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
            let has_override = authored(&cue.text) || authored(&last.2);
            let natural_break=cue.start_ms.saturating_sub(last.1)>=500 ||
                (cur_span>=cartridge.min_clip_ms && last.2.trim_end().ends_with(['.','!','?','。','！','？']));
            if !starts_section && !has_override && !natural_break && combined_span<=cartridge.max_clip_ms.max(target_clip_ms)
                && (cur_span < cartridge.min_clip_ms || combined_span <= target_clip_ms) {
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
        // Splitting a recording into equal time bins invents word boundaries.
        if voice_path.trim().is_empty() && dur > cap + 900 && vis_ov.is_none() && hero_ov.is_none() && !authored(&text) {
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

    raw_nodes = normalize_caption_spans(raw_nodes, voice_path)?;

    // Keep the authored recording gaps as a boundary hint before the picture
    // clock is normalized. They are never copied into the final timeline.
    let original_gaps: Vec<u64> = raw_nodes
        .iter()
        .enumerate()
        .map(|(i, (start, _, _))| {
            if i == 0 { 0 } else { start.saturating_sub(raw_nodes[i - 1].1) }
        })
        .collect();

    // Force contiguous 0ms-gap timeline starting at 0
    if let Some(first) = raw_nodes.first_mut() {
        first.0 = 0;
    }
    for i in 1..raw_nodes.len() {
        let prev_end = raw_nodes[i - 1].1;
        let cur_start = raw_nodes[i].0;
        if cur_start<=raw_nodes[i-1].0 {
            bail!("Subtitle beats must advance in time at {cur_start}ms. Resolve overlapping or simultaneous cues.");
        }
        if cur_start != prev_end {
            raw_nodes[i-1].1=cur_start;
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
        let direction=parse_direction(&orig_text).with_context(||format!("Invalid direction at {s_ms}ms"))?;
        if !all_narration.is_empty() {
            all_narration.push(' ');
        }
        all_narration.push_str(&clean_txt);

        let sec = detect_section(&clean_txt);
        if sec.is_some() {
            seen_section = true;
        }
        let is_now = is_now_segment(&clean_txt);
        // Reporting speech in a voiceover ("he said", "nói", quotation
        // marks) must never unmute an unrelated source over the narrator.
        let is_quote = voice_path.trim().is_empty() && !is_now && hero_ov.is_none()
            && sec.is_none() && is_quote_segment(&clean_txt);

        let tier = if direction.role==crate::ShotRole::Dialogue {
            BeatTier::Quote
        } else if hero_ov.is_some() || i == 0 || sec.is_some() || is_now {
            BeatTier::Hero
        } else if is_quote {
            BeatTier::Quote
        } else {
            BeatTier::Broll
        };

        let media_mode = if tier==BeatTier::Quote || direction.sync.is_some() {
            MediaMode::Film
        } else if is_now {
            MediaMode::Photo
        } else if matches!(direction.role,crate::ShotRole::Evidence|crate::ShotRole::Detail)
        {
            MediaMode::Auto
        } else {
            cartridge.narration_media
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
            channel: if direction.role==crate::ShotRole::Graphic { "gfx".into() } else {String::new()},
            direction,
            id: i + 1,
            start_ms: s_ms,
            end_ms: e_ms,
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

    // Give a long-form project a stable chapter map for research and handoff.
    // Authored headings win. Inferred boundaries are metadata only.
    crate::chapters::assign_chapters(&mut nodes, &original_gaps);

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
    fn never_silently_truncate_an_edit_at_a_bad_subtitle() {
        let first = "1\n00:00:00,000 --> 00:00:40,000\nOpening\n \n2\n";
        for clock in ["00:40:000 --> 00:46,000", "00:00:40,000 --> 00:00:60,000",
                      "00:00:40,000 --> 00:00:40,000", "missing"] {
            assert!(parse_srt(&format!("{first}{clock}\nClosing")).is_err());
        }
        let cues = parse_srt(&format!("{first}00:00:40,000 --> 00:01:00,000\nClosing")).unwrap();
        assert_eq!(cues[1].end_ms, 60_000);
    }

    #[test]
    fn editorial_srt_directions_keep_beat_boundaries_and_never_become_narration() {
        let path=std::env::temp_dir().join(format!("cinecore_tags_{}.srt",std::process::id()));
        fs::write(&path,"1\n00:00:00,000 --> 00:00:01,200\nHọ vào phòng.\n\n2\n00:00:01,200 --> 00:00:02,500\n[ROLE: detail] [SHOW: passport] [AVOID: logo] [SYNC: thu => handover] Họ thu hộ chiếu.\n\n3\n00:00:02,500 --> 00:00:04,500\nCửa đóng.\n").unwrap();
        let spec:CartridgeSpec=toml::from_str("name = \"docu\"\n").unwrap();
        let bp=compile_blueprint_from_srt("project","title",&path,"voice","",&spec).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(bp.nodes.len(),3);
        let n=&bp.nodes[1];
        assert_eq!(n.narration,"Họ thu hộ chiếu.");
        assert_eq!(n.shot_role(),crate::ShotRole::Detail);
        assert_eq!(n.effective_cue(),"passport, handover");
        assert_eq!(n.direction.avoid,["logo"]);
        assert!(parse_direction("[SYNC: thu]").is_err());
        assert_eq!(parse_direction("[ROLE: reaction] [CAUSE: 3]").unwrap().cause_beat,Some(3));
        assert!(parse_direction("[CAUSE: 3] [CAUSE: 4]").is_err());
    }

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
        assert_eq!(bp_vi.nodes[3].media_mode, MediaMode::Film);
        assert!(!bp_vi.nodes[3].visual_cue.contains("portrait"));
        assert!(is_now_segment("Ảnh ngày ấy và bây giờ"));
        assert!(!is_quote_segment("Tôi nghe nói đoàn tàu đã chạy."));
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

    #[test]
    fn long_plain_srt_gets_inferred_chapter_anchors() {
        let path = std::env::temp_dir().join(format!("cinecore_chapters_{}.srt", std::process::id()));
        let mut raw = String::new();
        for i in 0..24 {
            raw.push_str(&format!(
                "{}\n00:{:02}:00,000 --> 00:{:02}:59,000\nA meaningful narration beat number {}.\n\n",
                i + 1, i, i, i + 1
            ));
        }
        fs::write(&path, raw).unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"docu\"\n").unwrap();
        let bp = compile_blueprint_from_srt("project", "title", &path, "voice", "", &spec).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(bp.nodes.iter().all(|n| n.section_number.is_some()));
        assert_eq!(bp.nodes.first().unwrap().section_number, Some(1));
        assert!(bp.nodes.iter().any(|n| n.section_number == Some(2)));
        assert!(bp.nodes.iter().skip(1).all(|n| !n.is_section_start));
    }

    #[test]
    fn rolling_caption_overlap_is_removed_before_query_planning() {
        let spans = normalize_caption_spans(
            vec![
                (0, 1_200, "first clause".into()),
                (1_000, 2_000, "second clause".into()),
            ],
            "",
        )
        .unwrap();
        assert_eq!(spans[0].1, 1_000);
        assert_eq!(spans[1].0, 1_000);

        let same_start = normalize_caption_spans(
            vec![(0, 500, "old".into()), (0, 900, "new".into())],
            "",
        )
        .unwrap();
        assert_eq!(same_start.len(), 1);
        assert_eq!(same_start[0].2, "new");
    }

    #[test]
    fn automatic_beats_keep_eight_second_ceiling() {
        let spans = normalize_caption_spans(
            vec![(0, 20_000, "One. Two. Three. Four.".into())],
            "",
        )
        .unwrap();
        assert!(spans.iter().all(|(_, e, _)| *e <= 20_000));
        assert!(spans.iter().all(|(s, e, _)| e - s <= MAX_AUTO_BEAT_MS));
        assert!(spans.len() >= 3);
    }

    #[test]
    fn tiny_caption_fragment_merges_into_following_picture_clock() {
        let spans = normalize_caption_spans(
            vec![
                (0, 120, "A".into()),
                (120, 1_000, "complete thought".into()),
            ],
            "",
        )
        .unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, 0);
        assert_eq!(spans[0].1, 1_000);
        assert!(spans[0].2.contains("A"));
    }
}

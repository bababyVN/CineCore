use crate::firewall::tokenize_terms;
use crate::EntityQuery;
use cinecore_ir::{DirectorBlueprint, DirectorIntent, MediaMode, Mood, SolvedTimeline, StoryNode, VisualStrategy};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

pub fn norm_query_key(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn sanitize_query_tokens(text: &str) -> String {
    let mut cleaned = text.trim().to_string();
    for phrase in [
        "tuy nhiên",
        "bởi vì",
        "mặc dù",
        "ngoài ra",
        "thực tế là",
        "close-up",
        "b-roll",
    ] {
        // Case-insensitive phrase strip on word boundaries via simple token scan for multi-word fillers
        if cleaned.to_lowercase().contains(phrase) {
            let re_pat = format!(r"(?i)\b{}\b", regex::escape(phrase));
            if let Ok(re) = Regex::new(&re_pat) {
                cleaned = re.replace_all(&cleaned, " ").to_string();
            }
        }
    }

    let kept: Vec<String> = cleaned
        .split_whitespace()
        .filter_map(|raw| {
            let trimmed = raw.trim_matches(|c: char| {
                matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '(' | ')' | '[' | ']')
            });
            if trimmed.is_empty() {
                return None;
            }
            let low = trimmed.to_lowercase();
            if matches!(
                low.as_str(),
                "closeup"
                    | "wide"
                    | "medium"
                    | "shot"
                    | "pan"
                    | "tilt"
                    | "dolly"
                    | "zoom"
                    | "metaphor"
                    | "kinetic"
                    | "broll"
                    | "cutaway"
                    | "overlay"
                    | "fade"
                    | "transition"
                    | "montage"
                    | "however"
                    | "meanwhile"
                    | "therefore"
                    | "actually"
                    | "basically"
            ) {
                return None;
            }
            Some(trimmed.to_string())
        })
        .collect();

    kept.join(" ")
}

pub fn append_safe_negatives(base: &str, for_youtube: bool) -> String {
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut out_parts: Vec<String> = trimmed.split_whitespace().map(|s| s.to_string()).collect();
    let mut existing_neg: HashSet<String> = out_parts
        .iter()
        .filter(|t| t.starts_with('-'))
        .map(|t| t.to_ascii_lowercase())
        .collect();

    let low = trimmed.to_lowercase();
    let is_gaming_topic = [
        "game",
        "gaming",
        "gameplay",
        "minecraft",
        "gta",
        "roblox",
        "fifa",
        "esports",
        "valorant",
        "league of legends",
    ]
    .iter()
    .any(|kw| low.contains(kw));

    let mut add_neg = |flag: &str| {
        if existing_neg.insert(flag.to_ascii_lowercase()) {
            out_parts.push(flag.to_string());
        }
    };

    if !for_youtube {
        add_neg("-watermark");
        add_neg("-shutterstock");
        add_neg("-getty");
    }
    if !is_gaming_topic {
        add_neg("-gameplay");
        add_neg("-minecraft");
        add_neg("-roblox");
        add_neg(if for_youtube { "-shorts" } else { "-tiktok" });
    }

    out_parts.join(" ")
}

fn extract_quoted_or_proper_entity(text: &str) -> String {
    static QUOTE_RE: OnceLock<Regex> = OnceLock::new();
    static CAP_SPAN_RE: OnceLock<Regex> = OnceLock::new();
    let quote_re = QUOTE_RE.get_or_init(|| {
        Regex::new(r#"[“"«「『]([^”"»」』\r\n]{2,45})[”"»」』]"#).unwrap()
    });
    if let Some(cap) = quote_re.captures(text) {
        if let Some(m) = cap.get(1) {
            let s = m.as_str().trim();
            if s.chars().count() >= 2 {
                return s.to_string();
            }
        }
    }

    let cap_re = CAP_SPAN_RE.get_or_init(|| {
        Regex::new(r"\b(\p{Lu}[\p{L}\p{N}'&-]+(?:\s+[\p{Lu}\p{N}][\p{L}\p{N}'&-]+){0,3})\b")
            .unwrap()
    });
    let mut best = String::new();
    for cap in cap_re.captures_iter(text) {
        let cand = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let low = cand.to_lowercase();
        if matches!(
            low.as_str(),
            "today" | "now" | "then" | "number" | "when" | "after" | "before" | "while" | "during" | "however" | "later"
                | "hôm" | "nay" | "phần" | "chương" | "hiện" | "khi" | "sau"
        ) {
            continue;
        }
        if cand.split_whitespace().count() > best.split_whitespace().count()
            || (best.is_empty() && cand.chars().count() >= 3)
        {
            best = cand.to_string();
        }
    }
    if !best.is_empty() {
        return best;
    }
    // Non-Latin / CJK / caseless script fallback: keep first clean phrase up to 36 chars
    text.trim().chars().take(36).collect()
}

fn clean_section_title(section_title: &str) -> String {
    let section_raw = section_title
        .split(|c: char| c == '—' || c == '|' || c == '(')
        .next()
        .unwrap_or("")
        .trim();
    let low = section_raw.to_ascii_lowercase();
    let is_act_banner = section_raw.contains(':')
        || low.starts_with("act ")
        || low.starts_with("chapter ")
        || low.starts_with("part ");
    if is_act_banner {
        String::new()
    } else {
        sanitize_query_tokens(section_raw)
    }
}

fn extract_canonical_entity(node: &StoryNode) -> String {
    if !node.required_characters.is_empty() {
        let joined = node
            .required_characters
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let short: Vec<&str> = joined.split_whitespace().take(4).collect();
        if !short.is_empty() {
            return short.join(" ");
        }
    }

    let sec = clean_section_title(&node.section_title);
    if !sec.is_empty() && sec.split_whitespace().count() <= 5 {
        return sec.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
    }

    let proper = extract_quoted_or_proper_entity(&node.narration);
    if proper.split_whitespace().count() > 4 {
        proper.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
    } else {
        proper
    }
}

fn build_atmosphere_query(node: &StoryNode, entity: &str, visual: &str) -> String {
    let entity_words: HashSet<String> = entity
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    let clean_vis = sanitize_query_tokens(visual);
    let filtered: Vec<String> = clean_vis
        .split_whitespace()
        .filter(|w| {
            let low = w.to_lowercase();
            let is_year = w.len() == 4 && w.chars().all(|c| c.is_ascii_digit());
            !entity_words.contains(&low) && !is_year
        })
        .map(|s| s.to_string())
        .collect();

    if filtered.len() >= 2 {
        return filtered.into_iter().take(6).collect::<Vec<_>>().join(" ");
    }

    let mood_phrase = match node.mood {
        Mood::Tense => "dark tense shadows",
        Mood::Action => "dynamic urban motion",
        Mood::Nostalgic => "warm archival light",
        Mood::Sad => "rainy moody atmosphere",
        Mood::Curious => "investigation evidence desk",
        Mood::Funny | Mood::Upbeat => "bright candid energy",
        Mood::Warm => "warm cinematic glow",
        Mood::Reflective => "quiet atmospheric scene",
        Mood::Neutral => "documentary scene",
    };

    let scope_clean = node
        .required_scope
        .as_deref()
        .unwrap_or("")
        .split('_')
        .filter(|seg| {
            !seg.is_empty()
                && !seg.eq_ignore_ascii_case("char")
                && !seg.eq_ignore_ascii_case("blk")
                && !seg.chars().all(|c| c.is_ascii_digit())
        })
        .collect::<Vec<_>>()
        .join(" ");

    if scope_clean.is_empty() {
        mood_phrase.to_string()
    } else {
        format!("{scope_clean} {mood_phrase}").trim().to_string()
    }
}

fn extract_native_query(node: &StoryNode, primary_query: &str) -> String {
    for q in &node.search_queries {
        let qt = q.trim();
        if !qt.is_empty() && !qt.is_ascii() && query_has_substance(qt) {
            return qt.to_string();
        }
    }

    if primary_query.is_ascii() && !node.narration.is_ascii() {
        let quoted = extract_quoted_or_proper_entity(&node.narration);
        if !quoted.is_ascii() && query_has_substance(&quoted) && quoted.split_whitespace().count() >= 2 {
            return quoted;
        }
        let clause = node
            .narration
            .split(|c: char| matches!(c, ',' | '.' | ';' | '—' | ':' | '!' | '?'))
            .map(sanitize_query_tokens)
            .find(|c| !c.is_empty() && query_has_substance(c));
        if let Some(c) = clause {
            let short = c.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
            if query_has_substance(&short) {
                return short;
            }
        }
    }

    String::new()
}

fn build_query_for_node(node: &StoryNode) -> String {
    let phase = node
        .required_phase
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if node.explicit_evidence(){
        let mut phrases=node.required_characters.clone();
        if let Some(sync)=&node.direction.sync{phrases.push(sync.event.clone());}
        let cue=sanitize_query_tokens(&node.visual_cue);
        let words:HashSet<_>=cue.split_whitespace().map(str::to_lowercase).collect();
        let use_cue=!cue.is_empty() && node.visual_cue.trim()!=node.narration.trim();
        for label in &node.direction.must_show{
            if !use_cue || !label.split_whitespace().all(|w|words.contains(&w.to_lowercase())){
                phrases.push(label.clone());
            }
        }
        if use_cue{phrases.push(cue);}
        let text=sanitize_query_tokens(&phrases.join(" "));
        let request=text.split_whitespace().take(16).collect::<Vec<_>>().join(" ");
        if !request.is_empty(){return request;}
    }
    if !node.required_characters.is_empty() && !node.effective_cue().trim().is_empty() {
        let chars = node.required_characters.join(" ");
        let cue_short: String = sanitize_query_tokens(&node.effective_cue())
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ");
        if !cue_short.is_empty() {
            return format!("{chars} {cue_short}").trim().to_string();
        }
        return chars.trim().to_string();
    }

    let section_raw = node
        .section_title
        .split(|c: char| c == '—' || c == '|' || c == '(')
        .next()
        .unwrap_or("")
        .trim();
    let section_clean = clean_section_title(&node.section_title);

    let proper = extract_quoted_or_proper_entity(&node.narration);
    let cue_clean: String = sanitize_query_tokens(&node.effective_cue())
        .split_whitespace()
        .take(7)
        .collect::<Vec<_>>()
        .join(" ");

    let cue_words = cue_clean.split_whitespace().count();
    let mut base = if !cue_clean.is_empty() && cue_words >= 3 {
        if !section_clean.is_empty()
            && !cue_clean.to_ascii_lowercase().contains(&section_clean.to_ascii_lowercase())
        {
            format!("{section_clean} {cue_clean}")
        } else {
            cue_clean
        }
    } else if !section_clean.is_empty() && !proper.is_empty() && !proper.eq_ignore_ascii_case(&section_clean) {
        format!("{section_clean} {proper}")
    } else if !proper.is_empty() {
        proper
    } else if !cue_clean.is_empty() {
        let subj = node
            .required_scope
            .as_deref()
            .unwrap_or("")
            .replace('_', " ")
            .trim()
            .to_string();
        if !subj.is_empty() && cue_words < 3 {
            format!("{subj} {cue_clean}")
        } else {
            cue_clean
        }
    } else if !section_raw.is_empty() {
        section_raw.to_string()
    } else {
        sanitize_query_tokens(&node.narration)
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ")
    };

    let base_low = base.to_lowercase();
    if base.is_ascii()
        && phase == "now"
        && base.split_whitespace().count() <= 2
        && !base_low.contains("202")
        && !base_low.contains("recent")
    {
        base.push_str(" recent portrait");
    } else if base.is_ascii()
        && phase == "then"
        && node.media_mode == MediaMode::Film
        && !base_low.contains("movie")
        && !base_low.contains("film")
    {
        base.push_str(" movie scene");
    }

    base.trim().to_string()
}

fn node_scope_phase_kind(node: &StoryNode) -> (String, String, String) {
    let scope = node.required_scope.clone().unwrap_or_default();
    let phase = node
        .required_phase
        .clone()
        .unwrap_or_else(|| if node.media_mode == MediaMode::Photo { "now".into() } else { "then".into() });
    let desired_kind = if node.media_mode == MediaMode::Photo {
        "photo".to_string()
    } else {
        // Moving footage is the default. Photos require an explicit Photo
        // media mode so a weak search cannot silently become a slideshow.
        "video".to_string()
    };
    (scope, phase, desired_kind)
}

/// Narration alone cannot identify a shot. Only hunt a beat after the agent
/// supplies a picture proposition or explicit shot direction.
fn has_authored_visual_plan(node: &StoryNode) -> bool {
    (!node.visual_cue.trim().is_empty() && node.visual_cue.trim() != node.narration.trim())
        || !node.search_queries.is_empty()
        || node.explicit_evidence()
        || !node.required_characters.is_empty()
        || node.required_scope.is_some()
        || node.required_phase.is_some()
        || node.required_source_id.is_some()
        || node.required_scene_id.is_some()
        || node.pinned_atom_id.is_some()
        || node.direction.role != cinecore_ir::ShotRole::Auto
        || node.visual_strategy != VisualStrategy::Literal
        || !node.visual_subtext.trim().is_empty()
}

fn looks_like_entity_phrase(q: &str) -> bool {
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() || words.len() > 4 {
        return false;
    }
    q.contains('"')
        || q.contains('“')
        || words
            .iter()
            .any(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
}

pub fn build_query_bundle_for_node(node: &StoryNode, tried: &HashSet<String>) -> EntityQuery {
    let (scope, phase, desired_kind) = node_scope_phase_kind(node);
    let primary_base = build_query_for_node(node);

    let mut entity_q = extract_canonical_entity(node);
    let mut visual_q = sanitize_query_tokens(&node.effective_cue())
        .split_whitespace()
        .take(7)
        .collect::<Vec<_>>()
        .join(" ");
    if visual_q.is_empty() {
        visual_q = primary_base.clone();
    }
    if node.explicit_evidence() && !primary_base.is_empty(){
        visual_q=primary_base.clone();
        if node.required_characters.is_empty() && node.section_title.trim().is_empty(){
            entity_q=node.direction.must_show.join(" ");
        }
    }
    let mut atmos_q = build_atmosphere_query(node, &entity_q, &visual_q);
    let mut native_q = extract_native_query(node, &primary_base);

    let mut custom_candidates: Vec<(String, &'static str)> = Vec::new();
    if !node.search_queries.is_empty() {
        let mut custom_visual_assigned = false;
        let mut custom_atmos_assigned = false;
        for raw in &node.search_queries {
            let trimmed = sanitize_query_tokens(raw);
            if !query_has_substance(&trimmed) {
                continue;
            }
            if !trimmed.is_ascii() {
                if native_q.is_empty() {
                    native_q = trimmed.clone();
                }
                custom_candidates.push((trimmed, "bilingual"));
            } else if looks_like_entity_phrase(&trimmed) && custom_candidates.is_empty() {
                entity_q = trimmed.clone();
                custom_candidates.push((trimmed, "director_custom"));
            } else if !custom_visual_assigned {
                visual_q = trimmed.clone();
                custom_visual_assigned = true;
                custom_candidates.push((trimmed, "director_custom"));
            } else if !custom_atmos_assigned {
                atmos_q = trimmed.clone();
                custom_atmos_assigned = true;
                custom_candidates.push((trimmed, "atmosphere"));
            } else {
                custom_candidates.push((trimmed, "director_custom"));
            }
        }
    }

    if entity_q.is_empty() {
        entity_q = primary_base.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
    }

    let primary_angle = if node.media_mode == MediaMode::Photo || phase == "now" {
        "entity"
    } else {
        "documentary"
    };

    let mut ladder: Vec<(String, &'static str)> = Vec::new();
    for item in custom_candidates {
        ladder.push(item);
    }
    ladder.push((primary_base.clone(), primary_angle));
    ladder.push((visual_q.clone(), "documentary"));
    ladder.push((atmos_q.clone(), "atmosphere"));
    if !native_q.is_empty() {
        ladder.push((native_q.clone(), "bilingual"));
    }
    ladder.push((entity_q.clone(), "entity"));

    let mut picked_query = String::new();
    let mut picked_angle = primary_angle.to_string();
    for (cand, ang) in ladder {
        if !query_has_substance(&cand) {
            continue;
        }
        let key = norm_query_key(&cand);
        if !tried.contains(&key) {
            picked_query = cand;
            picked_angle = ang.to_string();
            break;
        }
    }

    let news_base = if picked_query.is_empty() {
        primary_base.as_str()
    } else if picked_angle == "entity" || entity_q.is_empty() {
        picked_query.as_str()
    } else if picked_query.to_lowercase().contains(&entity_q.to_lowercase()) {
        picked_query.as_str()
    } else {
        // Keep news grounded on canonical entity + first 3 context tokens if available
        &picked_query
    };
    let news_query = if !entity_q.is_empty()
        && !news_base.to_lowercase().contains(&entity_q.to_lowercase())
        && !picked_query.is_empty()
        && picked_angle == "documentary"
    {
        let tail: String = news_base.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        append_safe_negatives(&format!("{entity_q} {tail}"), false)
    } else {
        append_safe_negatives(news_base, false)
    };

    let allow_memes = matches!(
        node.intent,
        DirectorIntent::ComedyPunchline | DirectorIntent::UpbeatFun
    );

    EntityQuery {
        selection:crate::smart_seek::Selection::from_node(node),
        query: picked_query,
        scope,
        phase,
        desired_kind,
        beat_ids: vec![node.id],
        entity_query: entity_q,
        visual_query: visual_q,
        atmosphere_query: atmos_q,
        news_query,
        native_query: native_q,
        angle: picked_angle,
        allow_memes,
    }
}

pub fn build_query_bundle_from_raw(query: &str, scope: &str, phase: &str) -> EntityQuery {
    let clean = sanitize_query_tokens(query);
    let effective = if clean.is_empty() {
        query.trim().to_string()
    } else {
        clean
    };
    let entity_q = {
        let quoted = extract_quoted_or_proper_entity(&effective);
        if !quoted.is_empty() && quoted.split_whitespace().count() <= 4 {
            quoted
        } else {
            effective
                .split_whitespace()
                .take(4)
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    EntityQuery {
        selection:Default::default(),
        query: effective.clone(),
        scope: scope.to_string(),
        phase: phase.to_string(),
        desired_kind: "any".to_string(),
        beat_ids: Vec::new(),
        entity_query: entity_q,
        visual_query: effective.clone(),
        atmosphere_query: effective.clone(),
        news_query: append_safe_negatives(&effective, false),
        native_query: String::new(),
        angle: "manual".to_string(),
        allow_memes: false,
    }
}

/// Check minimum query quality across both spaced (Latin/Vietnamese) and unspaced (CJK/Thai) scripts.
fn query_has_substance(q: &str) -> bool {
    let trimmed = q.trim();
    if trimmed.chars().count() < 3 {
        return false;
    }
    if trimmed.is_ascii() {
        trimmed.split_whitespace().count() >= 2 && trimmed.len() >= 4
    } else {
        true
    }
}

fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    let union = a.union(b).count();
    if union == 0 {
        0.0
    } else {
        inter as f64 / union as f64
    }
}

fn find_diverse_pivot(
    node: &StoryNode,
    bundle: &EntityQuery,
    block_terms: &[(usize, HashSet<String>)],
    tried: &HashSet<String>,
) -> Option<(String, String)> {
    let mut alt_pool: Vec<(String, String)> = Vec::new();
    for raw in &node.search_queries {
        let s = sanitize_query_tokens(raw);
        if query_has_substance(&s) {
            alt_pool.push((s, "director_custom".to_string()));
        }
    }
    if query_has_substance(&bundle.atmosphere_query) {
        alt_pool.push((bundle.atmosphere_query.clone(), "atmosphere".to_string()));
    }
    if query_has_substance(&bundle.native_query) {
        alt_pool.push((bundle.native_query.clone(), "bilingual".to_string()));
    }
    if query_has_substance(&bundle.entity_query) {
        alt_pool.push((bundle.entity_query.clone(), "entity".to_string()));
    }

    for (cand, ang) in alt_pool {
        if norm_query_key(&cand) == norm_query_key(&bundle.query) {
            continue;
        }
        if tried.contains(&norm_query_key(&cand)) {
            continue;
        }
        let cand_terms = tokenize_terms(&cand);
        let too_close = block_terms
            .iter()
            .any(|(_, prev_terms)| jaccard_similarity(&cand_terms, prev_terms) >= 0.65);
        if !too_close {
            return Some((cand, ang));
        }
    }
    None
}

/// Extract prioritized, deduplicated, shot-diverse entity search queries from a DirectorBlueprint.
pub fn plan_queries_from_blueprint(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_queries: usize,
) -> Vec<EntityQuery> {
    plan_queries_from_blueprint_with_history(
        blueprint,
        solved,
        siglip_threshold,
        max_queries,
        &HashSet::new(),
    )
}

/// History-aware query planner with 4-angle bundles, Shot Diversity Quota, and Adaptive Refill Escalation.
pub fn plan_queries_from_blueprint_with_history(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_queries: usize,
    tried: &HashSet<String>,
) -> Vec<EntityQuery> {
    let mut candidate_nodes: Vec<(&StoryNode, f64)> = Vec::new();

    if let Some(st) = solved {
        for sn in &st.nodes {
            if sn.needs_search(siglip_threshold) {
                candidate_nodes.push((&sn.node,sn.chosen_similarity().unwrap_or(-1.0)));
            }
        }
        // Weakest beats first
        candidate_nodes.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    } else {
        for n in &blueprint.nodes {
            candidate_nodes.push((n, 0.0));
        }
    }

    // Round-robin across scopes so weak/initial runs spread evenly across ALL acts
    let mut ordered_nodes: Vec<&StoryNode> = Vec::with_capacity(candidate_nodes.len());
    let mut buckets: BTreeMap<String, VecDeque<&StoryNode>> = BTreeMap::new();
    for (node, _) in candidate_nodes {
        let sc = node.required_scope.clone().unwrap_or_default();
        buckets.entry(sc).or_default().push_back(node);
    }
    loop {
        let mut pushed = false;
        for q in buckets.values_mut() {
            if let Some(n) = q.pop_front() {
                ordered_nodes.push(n);
                pushed = true;
            }
        }
        if !pushed {
            break;
        }
    }

    let mut out: Vec<EntityQuery> = Vec::new();
    let mut seen_idx: HashMap<String, usize> = HashMap::new();
    let mut seen_keys = HashSet::new();
    let mut block_queries: HashMap<String, Vec<(usize, HashSet<String>)>> = HashMap::new();

    for node in ordered_nodes {
        if !has_authored_visual_plan(node) {
            continue;
        }
        let mut bundle = build_query_bundle_for_node(node, tried);
        if bundle.query.is_empty() || !query_has_substance(&bundle.query) {
            continue;
        }

        let request=serde_json::json!([bundle.selection,node.effective_cue(),node.direction,node.required_characters,bundle.desired_kind,
            if node.tier==cinecore_ir::BeatTier::Quote {&node.narration} else {""}]).to_string();
        let scope = bundle.scope.clone();
        let phase = bundle.phase.clone();
        let dedup_key = format!(
            "{request}|{}|{}|{}",
            norm_query_key(&bundle.query),
            scope.to_ascii_lowercase(),
            phase.to_ascii_lowercase()
        );
        if seen_keys.contains(&dedup_key) {
            if let Some(&idx) = seen_idx.get(&dedup_key) {
                if !out[idx].beat_ids.contains(&node.id) {
                    out[idx].beat_ids.push(node.id);
                }
            }
            continue;
        }

        let block_key = node
            .visual_block_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| scope.clone());
        let q_terms = tokenize_terms(&bundle.query);

        if let Some(prev_in_block) = block_queries.get(&block_key) {
            if let Some((_dup_out_idx, _)) = prev_in_block
                .iter()
                .find(|(_, prev_terms)| jaccard_similarity(&q_terms, prev_terms) >= 0.65)
            {
                if let Some((pivot_q, pivot_ang)) =
                    find_diverse_pivot(node, &bundle, prev_in_block, tried)
                {
                    bundle.query = pivot_q;
                    bundle.angle = pivot_ang;
                }
            }
        }

        if out.len() >= max_queries {
            break;
        }

        let final_key = format!(
            "{request}|{}|{}|{}",
            norm_query_key(&bundle.query),
            scope.to_ascii_lowercase(),
            phase.to_ascii_lowercase()
        );
        if seen_keys.contains(&final_key) {
            if let Some(&idx) = seen_idx.get(&final_key) {
                if !out[idx].beat_ids.contains(&node.id) {
                    out[idx].beat_ids.push(node.id);
                }
            }
            continue;
        }

        let out_idx = out.len();
        seen_keys.insert(final_key.clone());
        seen_idx.insert(final_key, out_idx);
        block_queries
            .entry(block_key)
            .or_default()
            .push((out_idx, tokenize_terms(&bundle.query)));
        out.push(bundle);
    }

    out
}

/// Merge only matching shot directions and subjects.
pub fn plan_concept_packs_from_blueprint(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_packs: usize,
) -> Vec<EntityQuery> {
    let mut candidate_nodes: Vec<&StoryNode> = Vec::new();
    if let Some(st) = solved {
        for sn in &st.nodes {
            if sn.node.channel.eq_ignore_ascii_case("gfx") {
                continue;
            }
            if sn.needs_search(siglip_threshold) {
                candidate_nodes.push(&sn.node);
            }
        }
    } else {
        for n in &blueprint.nodes {
            if !n.channel.eq_ignore_ascii_case("gfx") {
                candidate_nodes.push(n);
            }
        }
    }

    let mut packs:Vec<EntityQuery>=Vec::new();
    let mut by_request=std::collections::HashMap::<String,usize>::new();
    let empty_tried = HashSet::new();
    for node in candidate_nodes {
        if !has_authored_visual_plan(node) {
            continue;
        }
        let bundle=build_query_bundle_for_node(node,&empty_tried);
        if bundle.query.is_empty() && bundle.entity_query.is_empty(){continue;}
        let key=serde_json::json!([bundle.selection,bundle.scope,bundle.phase,bundle.desired_kind,
            node.effective_cue(),node.direction,node.required_characters,bundle.entity_query,
            bundle.visual_query,bundle.allow_memes,
            if node.tier==cinecore_ir::BeatTier::Quote {&node.narration} else {""}]).to_string();
        if let Some(&idx)=by_request.get(&key){
            if !packs[idx].beat_ids.contains(&node.id){packs[idx].beat_ids.push(node.id);}
        }else{
            by_request.insert(key,packs.len());
            packs.push(bundle);
        }
    }

    let cap = if max_packs == 0 { usize::MAX } else { max_packs };
    packs.into_iter().take(cap).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_entity_queries_preserve_vietnamese_and_cjk() {
        let n_vi = StoryNode {
            id: 1,
            narration: "Pan Sheng bị lừa sang Myanmar làm việc".into(),
            visual_cue: String::new(),
            media_mode: MediaMode::Film,
            ..Default::default()
        };
        let q_vi = build_query_for_node(&n_vi);
        assert!(q_vi.contains("Pan Sheng") || q_vi.contains("Myanmar"));

        let n_ja = StoryNode {
            id: 2,
            narration: "「孤注一掷」の詐欺拠点".into(),
            visual_cue: String::new(),
            media_mode: MediaMode::Film,
            ..Default::default()
        };
        let q_ja = build_query_for_node(&n_ja);
        assert_eq!(q_ja, "孤注一掷");
        assert!(query_has_substance(&q_ja));
    }

    #[test]
    fn safe_negatives_and_4_angle_bundle_respect_topic() {
        let node = StoryNode {
            id: 10,
            narration: "Cảnh sát đột kích khu lừa đảo Sihanoukville năm 2024".into(),
            visual_cue: "Wide shot Sihanoukville cyber scam compound night police raid".into(),
            mood: Mood::Tense,
            intent: DirectorIntent::DramaticAction,
            required_characters: vec!["Sihanoukville".into()],
            search_queries: vec![
                "Sihanoukville".into(),
                "Cambodia cyber scam compound police raid".into(),
                "barbed wire compound night security camera".into(),
                "đường dây lừa đảo Campuchia".into(),
            ],
            ..Default::default()
        };

        let bundle = build_query_bundle_for_node(&node, &HashSet::new());
        assert_eq!(bundle.entity_query, "Sihanoukville");
        assert_eq!(bundle.visual_query, "Cambodia cyber scam compound police raid");
        assert_eq!(bundle.atmosphere_query, "barbed wire compound night security camera");
        assert_eq!(bundle.native_query, "đường dây lừa đảo Campuchia");
        assert!(bundle.news_query.contains("-watermark"));
        assert!(bundle.news_query.contains("-gameplay"));
        assert!(!bundle.allow_memes);

        let game_neg = append_safe_negatives("Minecraft speedrun world record", false);
        assert!(game_neg.contains("-watermark"));
        assert!(!game_neg.contains("-gameplay"));
        assert!(!game_neg.contains("-minecraft"));
    }

    #[test]
    fn adaptive_escalation_and_shot_diversity_work() {
        let bp = DirectorBlueprint {
            nodes: vec![
                StoryNode {
                    id: 1,
                    narration: "Họ bị giam trong tòa nhà có dây thép gai".into(),
                    visual_cue: "Cambodia scam compound barbed wire fence night".into(),
                    visual_block_id: Some("blk_001".into()),
                    mood: Mood::Tense,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    narration: "Ánh đèn neon hắt xuống hành lang khu lừa đảo".into(),
                    visual_cue: "Cambodia scam compound barbed wire night fence".into(),
                    visual_block_id: Some("blk_001".into()),
                    mood: Mood::Tense,
                    search_queries: vec![
                        "Cambodia scam compound barbed wire night fence".into(),
                        "dark concrete corridor flickering neon shadows".into(),
                    ],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // Pass 1: Beat 2 would collide (>0.65 Jaccard) inside blk_001, so it pivots to diverse shot angle
        let pass1 = plan_queries_from_blueprint_with_history(&bp, None, 0.088, 10, &HashSet::new());
        assert_eq!(pass1.len(), 2);
        assert_eq!(pass1[1].query, "dark concrete corridor flickering neon shadows");

        // Adaptive escalation: when Pass 1 queries are marked tried, Pass 2 switches Beat 1 to native/atmosphere
        let mut tried = HashSet::new();
        tried.insert(norm_query_key(&pass1[0].query));
        let single_bp = DirectorBlueprint {
            nodes: vec![bp.nodes[0].clone()],
            ..Default::default()
        };
        let pass2 = plan_queries_from_blueprint_with_history(&single_bp, None, 0.088, 10, &tried);
        assert_eq!(pass2.len(), 1);
        assert_ne!(norm_query_key(&pass2[0].query), norm_query_key(&pass1[0].query));
    }

    #[test]
    fn editorial_action_wins_over_sentence_capitalization(){
        let mut n=StoryNode{narration:"Chìa khóa vẫn ở ngoài.".into(),visual_cue:"close up of key left outside closed door".into(),..Default::default()};
        n.direction.must_show.push("key outside door".into());
        let q=build_query_bundle_for_node(&n,&HashSet::new());
        assert_eq!(q.entity_query,"key outside door");
        assert!(q.visual_query.contains("closed"));
    }

    #[test]
    fn editorial_same_person_different_action(){
        let mut bp=DirectorBlueprint::default();
        for (id,cue) in ["Lan opens door","Lan closes door","Lan opens door"].iter().enumerate(){
            bp.nodes.push(StoryNode{id,visual_cue:cue.to_string(),required_scope:Some("Lan".into()),visual_block_id:Some("room".into()),..Default::default()});
        }
        let packs=plan_concept_packs_from_blueprint(&bp,None,0.085,0);
        assert_eq!(packs.len(),2);
        assert_eq!(packs[0].beat_ids,[0,2]);
        assert_eq!(plan_queries_from_blueprint_with_history(&bp,None,0.085,9,&HashSet::new()).len(),2);
    }

    #[test]
    fn narration_only_beat_never_becomes_a_search_query() {
        let bp = DirectorBlueprint {
            nodes: vec![StoryNode {
                id: 1,
                narration: "The economy entered a long recession".into(),
                visual_cue: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(plan_queries_from_blueprint(&bp, None, 0.088, 10).is_empty());
    }

    #[test]
    fn auto_picture_search_requests_video_by_default() {
        let node = StoryNode {
            id: 1,
            narration: "Traders react".into(),
            visual_cue: "stock exchange traders reacting".into(),
            media_mode: MediaMode::Auto,
            ..Default::default()
        };
        let bundle = build_query_bundle_for_node(&node, &HashSet::new());
        assert_eq!(bundle.desired_kind, "video");
    }

    #[test]
    fn editorial_concept_clustering_collapses_repetitive_beats_into_few_packs() {
        let mut nodes = Vec::new();
        let topics = [
            ("Age of Empires 1997", "Ensemble Studios Age of Empires 1997 gameplay"),
            ("StarCraft 1998", "Blizzard StarCraft 1998 terran base gameplay"),
            ("Command Conquer 1995", "Westwood Command Conquer 1995 Tiberium harvest"),
        ];
        let mut id = 1usize;
        for (ti, (ent, cue)) in topics.iter().enumerate() {
            for _ in 0..6 {
                nodes.push(StoryNode {
                    id,
                    narration: format!("{ent} classic strategy mechanics"),
                    visual_cue: cue.to_string(),
                    required_scope: Some(format!("topic_{ti}")),
                    ..Default::default()
                });
                id += 1;
            }
        }
        // Add 2 GFX beats that should be skipped
        nodes.push(StoryNode {
            id: 99,
            narration: "Sales chart".into(),
            channel: "gfx".into(),
            ..Default::default()
        });
        let bp = DirectorBlueprint {
            nodes,
            ..Default::default()
        };
        let packs = plan_concept_packs_from_blueprint(&bp, None, 0.088, 25);
        assert_eq!(packs.len(), 3);
        assert_eq!(packs[0].beat_ids.len(), 6);
        assert_eq!(packs[1].beat_ids.len(), 6);
        assert_eq!(packs[2].beat_ids.len(), 6);
    }
}

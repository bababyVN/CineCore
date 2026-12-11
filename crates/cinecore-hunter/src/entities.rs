use crate::EntityQuery;
use cinecore_ir::{DirectorBlueprint, MediaMode, SolvedTimeline, StoryNode};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

fn extract_siglip_score(reason: &str) -> f64 {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"SigLIP=([-0-9.]+)").unwrap());
    re.captures(reason)
        .and_then(|c| c[1].parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn extract_quoted_or_proper_entity(text: &str) -> String {
    static QUOTE_RE: OnceLock<Regex> = OnceLock::new();
    static CAP_SPAN_RE: OnceLock<Regex> = OnceLock::new();
    let quote_re = QUOTE_RE.get_or_init(|| Regex::new(r#"[“"']([A-Za-z0-9][A-Za-z0-9 '&:-]{2,45})[”"']"#).unwrap());
    if let Some(cap) = quote_re.captures(text) {
        if let Some(m) = cap.get(1) {
            let s = m.as_str().trim();
            if s.len() >= 3 {
                return s.to_string();
            }
        }
    }

    let cap_re = CAP_SPAN_RE.get_or_init(|| Regex::new(r"\b([A-Z][a-zA-Z0-9'&-]+(?:\s+[A-Z0-9][a-zA-Z0-9'&-]+){0,3})\b").unwrap());
    let mut best = String::new();
    for cap in cap_re.captures_iter(text) {
        let cand = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let low = cand.to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "today" | "now" | "then" | "number" | "when" | "after" | "before" | "while" | "during" | "however" | "later"
        ) {
            continue;
        }
        if cand.split_whitespace().count() > best.split_whitespace().count() || (best.is_empty() && cand.len() >= 4) {
            best = cand.to_string();
        }
    }
    best
}

fn build_query_for_node(node: &StoryNode) -> String {
    let phase = node
        .required_phase
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if !node.required_characters.is_empty() && !node.visual_cue.trim().is_empty() {
        let chars = node.required_characters.join(" ");
        let cue_short: String = node.visual_cue.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
        return format!("{chars} {cue_short}").trim().to_string();
    }

    let section_raw = node
        .section_title
        .split(|c: char| c == '—' || c == '|' || c == '(')
        .next()
        .unwrap_or("")
        .trim();
    let section_is_act_banner = section_raw.contains(':')
        || section_raw.to_ascii_lowercase().starts_with("act ")
        || section_raw.to_ascii_lowercase().starts_with("chapter ")
        || section_raw.to_ascii_lowercase().starts_with("part ");
    let section_clean = if section_is_act_banner { "" } else { section_raw };

    let proper = extract_quoted_or_proper_entity(&node.narration);
    let cue_clean: String = node
        .visual_cue
        .split_whitespace()
        .filter(|w| !matches!(w.to_ascii_lowercase().as_str(), "closeup" | "wide" | "shot" | "close" | "up"))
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
    } else if !section_clean.is_empty() && !proper.is_empty() && !proper.eq_ignore_ascii_case(section_clean) {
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
        node.narration.split_whitespace().take(6).collect::<Vec<_>>().join(" ")
    };

    if phase == "now"
        && base.split_whitespace().count() <= 2
        && !base.to_ascii_lowercase().contains("202")
        && !base.to_ascii_lowercase().contains("recent")
    {
        base.push_str(" recent portrait");
    } else if phase == "then"
        && node.media_mode == MediaMode::Film
        && !base.to_ascii_lowercase().contains("movie")
        && !base.to_ascii_lowercase().contains("film")
    {
        base.push_str(" movie scene");
    }

    base.trim().to_string()
}

/// Extract prioritized, deduplicated entity search queries from a DirectorBlueprint
/// (optionally focusing ONLY on missing or low-SigLIP beats from SolvedTimeline).
pub fn plan_queries_from_blueprint(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_queries: usize,
) -> Vec<EntityQuery> {
    let mut candidate_nodes: Vec<(&StoryNode, f64)> = Vec::new();

    if let Some(st) = solved {
        for sn in &st.nodes {
            let sc = sn
                .top_candidates
                .first()
                .map(|c| extract_siglip_score(&c.reason))
                .unwrap_or(0.0);
            if sn.chosen_atom_id.is_none() || sc < siglip_threshold {
                candidate_nodes.push((&sn.node, sc));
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
    let mut buckets: std::collections::BTreeMap<String, std::collections::VecDeque<&StoryNode>> =
        std::collections::BTreeMap::new();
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
    let mut seen_idx: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut seen_keys = HashSet::new();

    for node in ordered_nodes {
        let q = build_query_for_node(node);
        if q.split_whitespace().count() < 2 || q.len() < 4 {
            continue;
        }
        let scope = node.required_scope.clone().unwrap_or_default();
        let phase = node
            .required_phase
            .clone()
            .unwrap_or_else(|| if node.media_mode == MediaMode::Photo { "now".into() } else { "then".into() });
        let desired_kind = if node.media_mode == MediaMode::Photo || phase == "now" {
            "photo".to_string()
        } else {
            "any".to_string()
        };

        let dedup_key = format!("{}|{}|{}", q.to_ascii_lowercase(), scope.to_ascii_lowercase(), phase.to_ascii_lowercase());
        if seen_keys.contains(&dedup_key) {
            if let Some(&idx) = seen_idx.get(&dedup_key) {
                out[idx].beat_ids.push(node.id);
            }
            continue;
        }

        if out.len() >= max_queries {
            break;
        }
        seen_keys.insert(dedup_key.clone());
        seen_idx.insert(dedup_key, out.len());
        out.push(EntityQuery {
            query: q,
            scope,
            phase,
            desired_kind,
            beat_ids: vec![node.id],
        });
    }

    out
}

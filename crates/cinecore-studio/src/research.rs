//! Factual evidence is independent of the picture and of rights to reproduce an excerpt.
use crate::model::*;
use cinecore_hunter::{smart_seek::Selection, EntityQuery};
use cinecore_ir::StoryNode;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

fn canonical(m: &Measurement) -> (String, f64) {
    // Keep binary/decimal and bit/byte distinctions. Never case-fold SI units.
    let unit = m.unit.trim();
    let (kind, factor) = match unit {
        "B" | "byte" | "bytes" => ("B", 1.),
        "KB" | "kB" => ("B", 1e3),
        "MB" => ("B", 1e6),
        "GB" => ("B", 1e9),
        "KiB" => ("B", 1024.),
        "MiB" => ("B", 1048576.),
        "GiB" => ("B", 1073741824.),
        "b" | "bit" | "bits" => ("B", 0.125),
        "kb" | "Kb" => ("B", 125.),
        "Mb" => ("B", 125000.),
        "Gb" => ("B", 125000000.),
        "t" | "tấn" => ("g", 1e6),
        "mg" => ("g", 0.001),
        "µg" => ("g", 1e-6),
        "mL" | "ml" => ("L", 0.001),
        "l" | "lít" => ("L", 1.),
        "giây" => ("s", 1.),
        "phút" => ("s", 60.),
        "giờ" => ("s", 3600.),
        "km/h" => ("m/s", 1. / 3.6),
        "kW" => ("W", 1000.),
        "MW" => ("W", 1e6),
        "m" => ("m", 1.),
        "km" => ("m", 1000.),
        "cm" => ("m", 0.01),
        "mm" => ("m", 0.001),
        "g" => ("g", 1.),
        "kg" => ("g", 1000.),
        "ms" => ("s", 0.001),
        "min" => ("s", 60.),
        "h" => ("s", 3600.),
        other => (other, 1.),
    };
    (kind.into(), factor * m.value)
}
fn agrees(a: &Measurement, b: &Measurement) -> bool {
    let (u, x) = canonical(a);
    let (v, y) = canonical(b);
    !u.is_empty()
        && u == v
        && x.is_finite()
        && y.is_finite()
        && (x - y).abs() <= 1e-8 * x.abs().max(y.abs()).max(1.)
}

fn numeric_text(text: &str) -> Vec<Measurement> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?u)([-+]?[0-9]+(?:[.,][0-9]+)?)\s*(KiB|MiB|GiB|kB|KB|MB|GB|Kb|Mb|Gb|kb|B|b|bits?|bytes?|km/h|m/s|km|cm|mm|m|kg|mg|µg|g|tấn|t|ms|min|s|h|giây|phút|giờ|mL|ml|L|lít|l|MW|kW|W|°C|°F|%)(?:[^\p{L}\p{N}_]|$)").unwrap()
    });
    NUMBER
        .captures_iter(text)
        .filter_map(|c| {
            Some(Measurement {
                value: c[1].replace(',', ".").parse().ok()?,
                unit: c[2].into(),
            })
        })
        .collect()
}

fn origin(c: &Citation) -> Option<(String, String)> {
    let url = c.url.trim();
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || url.contains('\\') {
        return None;
    }
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?
        .split(['/', '?', '#'])
        .next()?
        .trim_end_matches('.')
        .trim_start_matches("www.")
        .to_lowercase();
    if host.is_empty()
        || !host.contains('.')
        || host.split('.').any(|label| {
            label.is_empty()
                || label.starts_with('-')
                || label.ends_with('-')
                || !label.chars().all(|x| x.is_alphanumeric() || x == '-')
        })
        || c.publisher.trim().is_empty()
        || c.locator.trim().is_empty()
        || c.excerpt.trim().is_empty()
    {
        return None;
    }
    let publisher = if c.original_publisher.trim().is_empty() {
        &c.publisher
    } else {
        &c.original_publisher
    };
    Some((host, publisher.trim().to_lowercase()))
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct ClaimReview {
    pub independent: usize,
    pub primary: bool,
    pub citations: Vec<String>,
    pub causes: Vec<String>,
    pub issues: Vec<String>,
}

pub fn inspect_claims(brief: &StudioBrief) -> BTreeMap<String, ClaimReview> {
    let mut out = BTreeMap::new();
    for (key, c) in &brief.claims {
        let mut row = ClaimReview {
            causes: c.causes.clone(),
            ..Default::default()
        };
        let mut hosts = HashSet::new();
        let mut publishers = HashSet::new();
        if key.trim().is_empty() || c.text.trim().is_empty() {
            row.issues.push("empty_claim".into());
        }
        let mut supported_causes = BTreeSet::new();
        let quantities = numeric_text(&c.text);
        if !quantities.is_empty() && c.measurement.is_none() {
            row.issues.push("declare_measurement".into());
        }
        if let Some(m) = &c.measurement {
            if m.unit.trim().is_empty()
                || !m.value.is_finite()
                || (!quantities.is_empty() && !quantities.iter().all(|x| agrees(x, m)))
            {
                row.issues.push("claim_value_conflict".into());
            }
        }
        for proof in &c.citations {
            if proof.verdict == Verdict::Contradicts {
                row.issues.push("contradictory_source".into());
                continue;
            }
            if proof.verdict != Verdict::Supports {
                continue;
            }
            let Some((host, publisher)) = origin(proof) else {
                row.issues.push("incomplete_citation".into());
                continue;
            };
            if let Some(m) = &c.measurement {
                let values = numeric_text(&proof.excerpt);
                if !proof.measurement.as_ref().is_some_and(|v| agrees(m, v))
                    || (!values.is_empty() && !values.iter().any(|q| agrees(m, q)))
                {
                    row.issues.push("source_value_or_unit_conflict".into());
                    continue;
                }
            }
            supported_causes.extend(proof.supports_causes.iter().cloned());
            row.primary |= proof.primary;
            if !hosts.contains(&host) && !publishers.contains(&publisher) {
                hosts.insert(host);
                publishers.insert(publisher);
                row.citations.push(proof.url.clone());
            }
        }
        for parent in &c.causes {
            if !supported_causes.contains(parent) {
                row.issues.push(format!("causal_link_not_cited:{parent}"));
            }
        }
        row.independent = row.citations.len();
        if row.independent == 0 {
            row.issues.push("unsupported_claim".into());
        }
        row.issues.sort();
        row.issues.dedup();
        out.insert(key.clone(), row);
    }
    // Traverse only declared links. Chronology, semantic similarity or shared entities
    // alone never turn one fact into evidence of another.
    let direct = out.clone();
    for (key, row) in &mut out {
        let mut todo = row.causes.clone();
        let mut visited = BTreeSet::new();
        while let Some(parent) = todo.pop() {
            if parent == *key {
                row.issues.push("cyclic_cause".into());
                break;
            }
            if !visited.insert(parent.clone()) {
                continue;
            }
            if let Some(prev) = direct.get(&parent) {
                if !prev.issues.is_empty() {
                    row.issues.push(format!("unsupported_cause:{parent}"));
                }
                todo.extend(prev.causes.iter().cloned());
            } else {
                row.issues.push(format!("missing_cause:{parent}"));
            }
        }
    }
    out
}

pub(crate) fn factual_issues(
    brief: &StudioBrief,
    c: &EvidenceContract,
    p: &GenreProfile,
    graph: &BTreeMap<String, ClaimReview>,
) -> Vec<String> {
    let mut issues = Vec::new();
    let sentence = c.sentence.trim();
    if p.sources_per_claim > 0 && !sentence.is_empty() && c.claims.is_empty() {
        issues.push("missing_claim".into());
    }
    for key in &c.claims {
        if let Some(claim) = brief.claims.get(key) {
            let literal = !sentence.is_empty() && sentence == claim.text.trim();
            let reviewed = c.claim_bindings.get(key).is_some_and(|link| {
                link.sentence == c.sentence
                    && link.claim_text == claim.text
                    && !link.reason.trim().is_empty()
            });
            if !literal && !reviewed {
                issues.push(format!("confirm_claim_in_sentence:{key}"));
            }
        }
    }
    let mut stack = c.claims.clone();
    let mut visited = BTreeSet::new();
    while let Some(key) = stack.pop() {
        if !visited.insert(key.clone()) {
            continue;
        }
        match graph.get(&key) {
            None => issues.push(format!("unknown_claim:{key}")),
            Some(row) => {
                issues.extend(row.issues.iter().map(|v| format!("{v}:{key}")));
                if row.independent < p.sources_per_claim.max(1) {
                    issues.push(format!("independent_sources_needed:{key}"));
                }
                stack.extend(row.causes.iter().cloned());
            }
        }
    }
    if !c.claims.is_empty() {
        for m in numeric_text(sentence) {
            if !c
                .claims
                .iter()
                .filter_map(|id| brief.claims.get(id)?.measurement.as_ref())
                .any(|v| agrees(v, &m))
            {
                issues.push(format!("uncited_script_value:{}{}", m.value, m.unit));
            }
        }
    }
    issues
}

/// Maps are drawn only from editor-provided points. Quoted text needs its own reproduction decision.
pub(crate) fn graphic(brief: &StudioBrief, c: &EvidenceContract, n: &StoryNode) -> Option<Value> {
    if brief.no_graphics
        || !(400..=30000).contains(&n.duration_ms())
        || n.direction.needs_observations()
        || n.tier == cinecore_ir::BeatTier::Quote
        || n.pinned_atom_id.is_some()
        || !matches!(
            n.direction.role,
            cinecore_ir::ShotRole::Auto
                | cinecore_ir::ShotRole::Graphic
                | cinecore_ir::ShotRole::Evidence
        )
        || matches!(
            n.media_mode,
            cinecore_ir::MediaMode::Film
                | cinecore_ir::MediaMode::Interview
                | cinecore_ir::MediaMode::Photo
        )
        || n.required_phase.is_some()
        || n.required_scope.is_some()
        || n.required_source_id.is_some()
        || n.required_scene_id.is_some()
        || !n.required_characters.is_empty()
        || !c.action.is_empty()
        || !c.required_performance.is_empty()
        || !c.objects.is_empty()
        || n.direction.cause_beat.is_some()
    {
        return None;
    }
    let fallback;
    let g = if let Some(g) = &c.graphic {
        g
    } else if c.allow_cited_card && c.claims.len() == 1 {
        let id = c.claims.first()?;
        let claim = brief.claims.get(id)?;
        let i = claim.citations.iter().position(|p| {
            p.verdict == Verdict::Supports
                && origin(p).is_some()
                && p.reproduction.as_ref().is_some_and(Rights::cleared)
        })?;
        fallback = Graphic::Quote {
            claim: id.clone(),
            citation: i,
        };
        &fallback
    } else {
        return None;
    };
    let (key, i) = match g {
        Graphic::Quote { claim, citation }
        | Graphic::Map {
            claim, citation, ..
        }
        | Graphic::Statistic { claim, citation } => (claim, *citation),
    };
    if !c.claims.contains(key) {
        return None;
    }
    let claim = brief.claims.get(key)?;
    let cite = claim.citations.get(i)?;
    if cite.verdict != Verdict::Supports || origin(cite).is_none() {
        return None;
    }
    let credit = format!("{} · {}", cite.publisher, cite.locator);
    let (template, data) = match g {
        Graphic::Quote { .. } => {
            if !cite.reproduction.as_ref().is_some_and(Rights::cleared)
                || cite.excerpt.chars().count() > 280
                || cite.excerpt.split_whitespace().count() as u64 * 240 > n.duration_ms()
            {
                return None;
            }
            (
                "quote_card",
                json!({"quote":cite.excerpt,"author":credit,"outlet":cite.url}),
            )
        }
        Graphic::Statistic { .. } => {
            let m = claim.measurement.as_ref()?;
            if m.value < 0. || n.duration_ms() < 1500 {
                return None;
            }
            (
                "stat_bar",
                json!({"title":claim.text,"source":credit,"unit":m.unit,"subtitle":claim.date,
                "bars":[{"label":claim.entities.first().unwrap_or(&claim.text),"value":m.value,"accent":true}]}),
            )
        }
        Graphic::Map { stops, .. } => {
            if !(2..=6).contains(&stops.len())
                || n.duration_ms() < stops.len() as u64 * 700
                || stops.iter().any(|s| {
                    s.name.trim().is_empty()
                        || !(0.0..=100.).contains(&s.x)
                        || !(0.0..=100.).contains(&s.y)
                        || !cite.excerpt.to_lowercase().contains(&s.name.to_lowercase())
                })
            {
                return None;
            }
            (
                "map_route",
                json!({"title":claim.text,"subtitle":claim.date,"eyebrow":"Sơ đồ minh họa","source":credit,
                "stops":stops.iter().map(|s|json!({"label":s.name,"x":s.x,"y":s.y,"sub":""})).collect::<Vec<_>>()}),
            )
        }
    };
    Some(
        json!({"beat_id":n.id,"start_ms":n.start_ms,"duration_ms":n.duration_ms(),"template":template,"data":data,"transparent":false,"fps":30}),
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct Query {
    pub beat: usize,
    pub min_comparisons: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    /// Original chapter label and unique position in narration order.
    pub chapter: Option<u32>,
    pub chapter_index: usize,
    pub kind: &'static str,
    pub text: String,
    pub entities: Vec<String>,
    pub scope: String,
    pub phase: String,
    pub selection: Selection,
}

/// A window changes the research handoff only, never the edit or its revision.
#[derive(Debug, Serialize)]
pub struct SearchWindow {
    pub offset: usize,
    pub max_queries: usize,
    pub query_budget: usize,
    pub total_jobs: usize,
    pub total_video_jobs: usize,
    pub next_offset: Option<usize>,
    pub searchable_video_beats: BTreeSet<usize>,
    pub constrained_beats: BTreeSet<usize>,
}

/// Visit endpoints first, then bisect the remaining timeline. A short prefix
/// represents the whole film. Subsequent pages never repeat an earlier index.
fn spread(len: usize) -> Vec<usize> {
    let mut order = Vec::with_capacity(len);
    if len > 0 {
        order.push(0);
    }
    if len > 1 {
        order.push(len - 1);
        let mut intervals = std::collections::VecDeque::from([(0, len - 1)]);
        while let Some((a, b)) = intervals.pop_front() {
            if b > a + 1 {
                let mid = a + (b - a) / 2;
                order.push(mid);
                intervals.push_back((a, mid));
                intervals.push_back((mid, b));
            }
        }
    }
    order
}

fn chapter_order(chapters: BTreeMap<usize, Vec<usize>>) -> Vec<usize> {
    let mut batches: Vec<_> = chapters.into_values().collect();
    if batches.len() > 1 {
        batches.last_mut().unwrap().reverse();
    }
    let mut pending: std::collections::VecDeque<_> = spread(batches.len())
        .into_iter()
        .map(|i| {
            let beats = &batches[i];
            spread(beats.len()).into_iter().map(|j| beats[j])
        })
        .collect();
    let mut order = vec![];
    while let Some(mut chapter) = pending.pop_front() {
        if let Some(i) = chapter.next() {
            order.push(i);
            pending.push_back(chapter);
        }
    }
    order
}

/// Narrow the first search phrase when the only input is a long sentence.
/// Preserve the full proposition locally. An agent must still review public
/// terms, supply missing names/aliases and check the event in the actual trim.
fn terms(cue: &str) -> String {
    let mut seen = BTreeSet::new();
    cue.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '’'))
        .filter(|word| {
            let lower = word.to_lowercase();
            !word.is_empty()
                && !matches!(
                    lower.as_str(),
                    "và" | "là"
                        | "đã"
                        | "của"
                        | "những"
                        | "chúng"
                        | "tôi"
                        | "ta"
                        | "này"
                        | "được"
                        | "một"
                        | "các"
                        | "đó"
                        | "đang"
                        | "với"
                        | "vì"
                        | "the"
                        | "is"
                        | "are"
                        | "an"
                        | "a"
                        | "and"
                        | "with"
                        | "of"
                        | "that"
                        | "this"
                        | "we"
                        | "i"
                        | "to"
                        | "was"
                        | "were"
                        | "you"
                )
                && seen.insert(lower)
        })
        .take(9)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn discovery(
    brief: &StudioBrief,
    nodes: &[StoryNode],
    premixed: bool,
    decisions: &[crate::StudioDecision],
    missing: &BTreeSet<usize>,
    offset: usize,
) -> anyhow::Result<(Vec<Query>, SearchWindow)> {
    let mut groups = vec![];
    let mut videos = BTreeMap::<usize, Vec<usize>>::new();
    let mut other = BTreeMap::<usize, Vec<usize>>::new();
    let mut searchable_video_beats = BTreeSet::new();
    let mut constrained_beats = BTreeSet::new();
    let contracts: BTreeMap<_, _> = brief.beats.iter().map(|c| (c.beat, c)).collect();
    for (n, decision) in nodes.iter().zip(decisions) {
        let c = contracts.get(&n.id).copied();
        let facts: Vec<_> = c
            .into_iter()
            .flat_map(|v| v.claims.iter())
            .filter_map(|k| brief.claims.get(k))
            .collect();
        let mut entities = n.required_characters.clone();
        for fact in &facts {
            entities.extend(fact.entities.clone());
            entities.extend([fact.place.clone(), fact.date.clone()]);
        }
        entities.retain(|s| !s.trim().is_empty());
        let mut unique = HashSet::new();
        entities.retain(|item| unique.insert(item.to_lowercase()));
        let context = entities.join(" ");
        let mut rows = vec![];
        let mut seen = BTreeSet::new();
        let mut add = |kind, text: String| {
            let text: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(500)
                .collect();
            if text.is_empty() || !seen.insert((kind, text.to_lowercase())) {
                return;
            }
            rows.push(Query {
                beat: n.id,
                min_comparisons: super::comparison_floor(n, brief.mode),
                start_ms: decision.start_ms,
                end_ms: decision.end_ms,
                chapter: n.section_number,
                chapter_index: decision.chapter_index,
                kind,
                text,
                entities: entities.clone(),
                scope: n.required_scope.clone().unwrap_or_default(),
                phase: n.required_phase.clone().unwrap_or_default(),
                selection: Selection::from_node(n),
            });
        };
        if missing.contains(&n.id) {
            if c.is_none_or(|v| !super::authored_visual_plan(n, v)) {
                constrained_beats.insert(n.id);
            }
            if (n.pinned_atom_id.is_none()
                || (!brief.user_lock(n) && decision.issues.iter().any(|issue|
                    issue.contains("video_search") || issue.contains("video_comparison")
                    || issue.contains("beat_search_receipt"))))
                && c.is_none_or(|v| v.graphic.is_none())
                && !n.channel.eq_ignore_ascii_case("gfx")
                && n.required_source_id.is_none()
                && n.required_scene_id.is_none()
            {
                // A plain narration sentence is not an approved shot plan. It
                // can still seed bounded research leads for the agent. These
                // leads remain constrained and cannot satisfy the evidence gate
                // until the agent writes an observed proposition and trim.
                if let Some(c) = c.filter(|v| super::authored_visual_plan(n, v)) {
                    let cue = c.proposition.clone();
                    for q in &c.queries {
                        add("video", q.clone())
                    }
                    if !c.objects.is_empty() || !c.action.is_empty() {
                        add(
                            "video",
                            format!("{context} {} {}", c.objects.join(" "), c.action),
                        );
                    }
                    let keywords = terms(&cue);
                    if !keywords.is_empty() {
                        add("video", format!("{context} {keywords}"));
                    }
                    if let Some(line) = n.requested_line() {
                        add("video", format!("{context} \"{line}\""));
                    }
                    if !cue.trim().is_empty() {
                        add("video", format!("{context} {cue}"));
                    }
                    if !context.is_empty() && !keywords.is_empty() {
                        add("video", format!("{context} archive footage"));
                    }
                } else {
                    let keywords = terms(&n.narration);
                    if !keywords.is_empty() {
                        constrained_beats.insert(n.id);
                        add("video", format!("{keywords} visual research lead"));
                        add("video", format!("{keywords} scene footage lead"));
                    }
                }
            } else {
                constrained_beats.insert(n.id);
            }
            // Keep a bounded research handoff for a script-only project. This
            // does not author a shot or clear the release gate. It gives the
            // agent concrete leads to inspect and replace with a witnessed
            // proposition before any trim can be selected.
            if c.is_none_or(|v| !super::authored_visual_plan(n, v))
                && n.pinned_atom_id.is_none()
                && !brief
                    .feedback
                    .iter()
                    .any(|f| f.beat == n.id && f.decision == Decision::Lock)
                && c.is_none_or(|v| v.graphic.is_none())
                && !n.channel.eq_ignore_ascii_case("gfx")
                && n.required_source_id.is_none()
                && n.required_scene_id.is_none()
            {
                let keywords = terms(&n.narration);
                if !keywords.is_empty() {
                    add("video", format!("{keywords} visual research lead"));
                    add("video", format!("{keywords} scene footage lead"));
                }
            }
            for fact in facts {
                add("article", format!("{context} {}", fact.text));
            }
            if let Some(c) = c.filter(|v| v.claims.is_empty()) {
                add("article", c.sentence.clone());
            }
        }
        if let Some(c) = c.filter(|v| !v.silence && !premixed) {
            if !brief.no_music {
                for s in &c.music_moods {
                    add("music", format!("{s} instrumental"));
                }
            }
            if !brief.no_effects {
                for s in &c.sound_events {
                    add("sfx", format!("{s} field recording"));
                }
            }
        }
        if rows.first().is_some_and(|q| q.kind == "video") {
            searchable_video_beats.insert(n.id);
            videos
                .entry(decision.chapter_index)
                .or_default()
                .push(groups.len());
        } else if !rows.is_empty() {
            other
                .entry(decision.chapter_index)
                .or_default()
                .push(groups.len());
        }
        groups.push(rows);
    }
    // First cover each chapter and the entire timeline, then alternate
    // additional angles, documents and sound jobs. Pages slice a single
    // deterministic schedule, independent of the configured page size.
    let total_jobs: usize = groups.iter().map(Vec::len).sum();
    let total_video_jobs = groups
        .iter()
        .flatten()
        .filter(|q| q.kind == "video")
        .count();
    anyhow::ensure!(
        offset <= total_jobs,
        "Query offset exceeds the current schedule. Replan from offset 0."
    );
    // Preserve chapter order within each pass, but give every minute a turn
    // before a dense passage spends another slot on the same page.
    let mut rounds = vec![0usize; decisions.len()];
    let mut visits = BTreeMap::new();
    let mut order = chapter_order(videos);
    for &i in &order {
        let count = visits.entry(decisions[i].start_ms / 60_000).or_insert(0);
        rounds[i] = *count;
        *count += 1;
    }
    order.sort_by_key(|&i| rounds[i]);
    order.extend(chapter_order(other));
    let mut pending: std::collections::VecDeque<_> = order
        .into_iter()
        .map(|i| std::mem::take(&mut groups[i]).into_iter())
        .collect();
    let mut out = vec![];
    let mut cursor = 0;
    // Mode defaults scale with the whole film. Preserve a smaller explicit cap,
    // including zero, and page at the metadata worker's input limit.
    let minutes = decisions.last().map_or(1, |d| d.end_ms.div_ceil(60_000).max(1) as usize);
    let query_budget = if brief.max_queries == brief.mode.policy().max_web_queries {
        brief.max_queries.saturating_mul(minutes)
    } else {
        brief.max_queries
    };
    let max_queries = query_budget.min(4096);
    while out.len() < max_queries {
        let Some(mut rows) = pending.pop_front() else {
            break;
        };
        if let Some(query) = rows.next() {
            if cursor >= offset {
                out.push(query);
            }
            cursor += 1;
            if rows.len() > 0 {
                pending.push_back(rows);
            }
        }
    }
    let end = offset + out.len();
    let next_offset = (end < total_jobs && end > offset).then_some(end);
    let window = SearchWindow {
        offset,
        max_queries,
        query_budget,
        total_jobs,
        total_video_jobs,
        next_offset,
        searchable_video_beats,
        constrained_beats,
    };
    Ok((out, window))
}

pub fn hunt_queries(jobs: &[Query]) -> Vec<EntityQuery> {
    jobs.iter()
        .filter(|q| q.kind == "video")
        .map(|q| EntityQuery {
            query: q.text.clone(),
            visual_query: q.text.clone(),
            native_query: q.text.clone(),
            entity_query: q.entities.join(" "),
            scope: q.scope.clone(),
            phase: q.phase.clone(),
            desired_kind: "video".into(),
            beat_ids: vec![q.beat],
            selection: q.selection.clone(),
            ..Default::default()
        })
        .collect()
}

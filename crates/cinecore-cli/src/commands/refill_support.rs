use super::*;

#[derive(Debug, Clone)]
pub(super) struct RefillBeatItem {
    pub(super) beat_id: usize,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) siglip: f64,
    pub(super) reason: String,
    pub(super) narration: String,
    pub(super) suggested_gfx: &'static str,
}

pub(super) fn parse_siglip_value(text: &str) -> Option<f64> {
    let (_, rest) = text.split_once("SigLIP=")?;
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    num.parse::<f64>().ok()
}

pub(super) fn suggest_fallback_gfx_template(narration: &str, visual_cue: &str) -> &'static str {
    let combined = format!("{narration} {visual_cue}").to_lowercase();
    let has_digit = combined.chars().any(|c| c.is_ascii_digit());
    if [
        "map",
        "route",
        "border",
        "cross-border",
        "city",
        "country",
        "corridor",
        "bản đồ",
        "tuyến đường",
        "biên giới",
        "cửa khẩu",
        "tỉnh",
        "địa điểm",
        "地图",
        "路線",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        return "map_route";
    }
    if [
        "report",
        "news",
        "headline",
        "court",
        "study",
        "document",
        "police",
        "investigation",
        "báo cáo",
        "tin tức",
        "tòa án",
        "điều tra",
        "cáo buộc",
        "tờ báo",
        "tài liệu",
        "报道",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        return "headline_card";
    }
    if has_digit
        && [
            "%",
            "percent",
            "million",
            "billion",
            "thousand",
            "triệu",
            "tỷ",
            "ngàn",
            "phần trăm",
            "tăng",
            "giảm",
            "usd",
            "đô la",
        ]
        .iter()
        .any(|kw| combined.contains(kw))
    {
        return "stat_bar";
    }
    "kinetic_metaphor"
}

pub(super) fn collect_refill_beats(
    solved: &SolvedTimeline,
    bp: &DirectorBlueprint,
    siglip_threshold: f64,
) -> (DirectorBlueprint, Vec<RefillBeatItem>) {
    let mut focused_bp = bp.clone();
    focused_bp.nodes.clear();
    let mut items = Vec::new();

    for sn in &solved.nodes {
        if sn.node.channel.eq_ignore_ascii_case("gfx") {
            continue;
        }
        let siglip_opt = parse_siglip_value(&sn.refill_reason).or_else(|| {
            sn.top_candidates
                .first()
                .and_then(|c| parse_siglip_value(&c.reason))
        });
        let siglip = siglip_opt.unwrap_or(0.0);
        let below_floor = sn.chosen_atom_id.is_none()
            || siglip_opt.map(|s| s < siglip_threshold).unwrap_or(false);
        if !(sn.needs_refill || below_floor) {
            continue;
        }

        let reason = if !sn.refill_reason.trim().is_empty() {
            sn.refill_reason.clone()
        } else if sn.chosen_atom_id.is_none() {
            "no_clean_candidate".to_string()
        } else {
            format!("below_match_floor (SigLIP={siglip:.3} < {siglip_threshold:.3})")
        };

        focused_bp.nodes.push(sn.node.clone());
        items.push(RefillBeatItem {
            beat_id: sn.node.id,
            start_ms: sn.node.start_ms,
            end_ms: sn.node.end_ms,
            siglip,
            reason,
            narration: sn.node.narration.clone(),
            suggested_gfx: suggest_fallback_gfx_template(&sn.node.narration, &sn.node.visual_cue),
        });
    }

    (focused_bp, items)
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct TriedQueriesLog {
    #[serde(default)]
    pub(super) pass_count: usize,
    #[serde(default)]
    pub(super) tried_queries: Vec<String>,
    #[serde(default)]
    pub(super) history: Vec<TriedQueryRecord>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct TriedQueryRecord {
    pub pass: usize,
    pub angle: String,
    pub query: String,
    #[serde(default)]
    pub entity_query: String,
    #[serde(default)]
    pub visual_query: String,
    #[serde(default)]
    pub native_query: String,
    #[serde(default)]
    pub beat_ids: Vec<usize>,
}

impl TriedQueriesLog {
    pub(super) fn load_or_default(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(raw.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    pub(super) fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub(super) fn tried_set(&self) -> std::collections::HashSet<String> {
        self.tried_queries
            .iter()
            .map(|q| norm_query_key(q))
            .filter(|q| !q.is_empty())
            .collect()
    }
}

pub(super) fn render_refill_report_md(
    total_beats: usize,
    items: &[RefillBeatItem],
    queries_run: &[String],
    added_clean_atoms: usize,
    promoted_sources: usize,
) -> String {
    let mut md = String::from("# CineCore 5.5 Closed-Loop Auto-Refill Report\n\n");
    md.push_str(&format!("- Total timeline beats: **{total_beats}**\n"));
    md.push_str(&format!(
        "- Weak / missing non-GFX beats targeted: **{}**\n",
        items.len()
    ));
    md.push_str(&format!(
        "- Hunt queries executed: **{}**\n",
        queries_run.len()
    ));
    md.push_str(&format!(
        "- Newly ingested clean atoms: **{added_clean_atoms}**\n"
    ));
    md.push_str(&format!(
        "- Filter-1 Internet sources promoted (`scdet`): **{promoted_sources}**\n\n"
    ));

    if !queries_run.is_empty() {
        md.push_str("## Executed Targeted Queries\n");
        for q in queries_run {
            md.push_str(&format!("- `{q}`\n"));
        }
        md.push('\n');
    } else if !items.is_empty() {
        md.push_str("> All automated search angles were exhausted on prior refill passes (`tried_queries.json`). Convert the remaining beats below to the recommended `GFX` template or supply 1 direct URL via `ingest-urls`.\n\n");
    }

    if items.is_empty() {
        md.push_str("All non-GFX beats meet quality thresholds. No refill required.\n");
        return md;
    }

    md.push_str("## Refill Beats & Fallback Guidance\n");
    md.push_str("If a beat remains weak after re-solving with `cut`, switch `channel` to `gfx` using the suggested HTML5/SVG template or drop 1 custom link via `ingest-urls`:\n\n");
    for it in items {
        let short_narr: String = it
            .narration
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(90)
            .collect();
        md.push_str(&format!(
            "- **Beat #{}** ({:.1}s–{:.1}s | SigLIP `{:.3}` | `{}`): \"{}\" → Fallback GFX: `{}`\n",
            it.beat_id,
            it.start_ms as f64 / 1000.0,
            it.end_ms as f64 / 1000.0,
            it.siglip,
            it.reason,
            short_narr,
            it.suggested_gfx
        ));
    }
    md
}

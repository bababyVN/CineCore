//! Local Studio decisions. No decoders, web searches, uploads or model inference here.
//! A saved report is explanatory only. Export always recomputes from the project.
mod emotional_timing;
mod footage;
mod model;
mod project;
mod research;
mod selection;
mod sound;
use anyhow::{ensure, Result};
use cinecore_critic::editorial::EditorialPlan;
use cinecore_ir::{
    BeatTier, CartridgeSpec, DirectorBlueprint, EditDecision, MediaAtom, SolvedNode,
    SolvedTimeline, StoryNode, StudioBinding, VaultStore,
};
pub use emotional_timing::{TimingAdjustment, TimingReport};
pub use footage::{MediaMixReport, Minute};
pub use model::*;
pub use project::*;
pub use research::{hunt_queries, inspect_claims, ClaimReview, Query, SearchWindow};
pub use selection::{Approach, Candidate, Comparison};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
pub use sound::{Cue, Score};
use std::collections::{BTreeMap, BTreeSet};

const MIN_DIRECTOR_BEAT_MS: u64 = 300;
const MAX_DIRECTOR_BEAT_MS: u64 = 8_000;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "UPPERCASE")]
pub enum Status {
    Pass,
    Review,
    Block,
}

#[derive(Debug, Serialize)]
pub struct StudioDecision {
    pub beat: usize,
    pub chapter: Option<u32>,
    pub chapter_title: String,
    pub chapter_index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub genre: String,
    pub role: String,
    pub narration: String,
    pub proposition: String,
    pub status: Status,
    pub issues: Vec<String>,
    pub review: Vec<String>,
    pub selected: Option<Candidate>,
    pub comparison: Option<Comparison>,
    pub graphic: Option<Value>,
    pub alternatives: Vec<Candidate>,
    pub pending: Vec<Candidate>,
    pub rejected: BTreeMap<String, usize>,
    pub next_step: String,
}
#[derive(Debug, Serialize)]
pub struct Alternative {
    pub approach: Approach,
    pub count: usize,
    pub changes: Vec<usize>,
    pub choices: Vec<Option<String>>,
    pub merit: f64,
}
#[derive(Debug, Serialize)]
pub struct StudioReport {
    pub schema: u8,
    pub project_id: String,
    pub intent: String,
    pub mode: ProductionMode,
    pub mode_policy: ModePolicy,
    pub status: Status,
    pub revision: String,
    pub scope: &'static str,
    pub global_issues: Vec<String>,
    pub blocked: Vec<usize>,
    pub review: Vec<usize>,
    pub decisions: Vec<StudioDecision>,
    pub alternatives: Vec<Alternative>,
    pub claims: BTreeMap<String, ClaimReview>,
    pub edits: Vec<EditDecision>,
    pub score: Score,
    pub timing: TimingReport,
    pub media_mix: MediaMixReport,
    pub minutes: Vec<Minute>,
    pub final_review_cut: Option<String>,
    pub discovery: Vec<Query>,
    pub search_window: SearchWindow,
    pub credits: BTreeMap<String, String>,
    pub questions: Vec<String>,
}

impl StudioReport {
    /// One local editing pass. Keep the adjacent lines even across a chapter
    /// boundary so a subtitle fragment is never the entire briefing.
    pub fn minute_brief(&self, minute: usize) -> Result<Value> {
        let Some(window) = self.minutes.iter().find(|m| m.minute == minute) else {
            anyhow::bail!("Unknown minute {minute}")
        };
        let rows = &self.decisions;
        let start = rows.partition_point(|d| d.end_ms <= window.start_ms);
        let end = rows.partition_point(|d| d.start_ms < window.end_ms);
        let lines = |part: &[StudioDecision]| {
            part.iter()
                .map(|d| d.narration.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let beats: Vec<_> = rows[start..end]
            .iter()
            .map(|d| {
                let mut item = json!({"beat":d.beat,"start_ms":d.start_ms,"end_ms":d.end_ms,
                "line":d.narration,"status":d.status});
                if !d.proposition.is_empty() {
                    item["show"] = json!(d.proposition);
                }
                if let Some(pick) = &d.selected {
                    item["scene"] = json!(pick.scene_key);
                }
                if d.status != Status::Pass {
                    item["reason"] = json!(d.issues.first().or(d.review.first()));
                    if let Some(c) = &d.comparison {
                        item["inspected"] = json!(c.inspected.len());
                        item["required"] = json!(c.required);
                        item["declined"] = json!(c.declined);
                    }
                }
                item
            })
            .collect();
        Ok(
            json!({"status":self.status,"revision":self.revision,"local_only":true,"intent":self.intent,
            "minute":minute,"minute_status":window.status,"cut":window.cut,"review_issue":window.review_issue,
            "before":lines(&rows[start.saturating_sub(2)..start]), "beats":beats,
            "after":lines(&rows[end..(end+2).min(rows.len())]),
            "next":"Read the thought across subtitle breaks. Decide what changes, what we see and hear, and what the next shot answers. Keep timing and locks. Compare real actions. Only separately written public terms may go online. Recheck this minute and its joins."}),
        )
    }

    pub fn summary(&self) -> Value {
        let video_jobs: BTreeSet<_> = self
            .discovery
            .iter()
            .filter(|q| q.kind == "video")
            .map(|q| q.beat)
            .collect();
        let window = &self.search_window;
        let chapters = self.decisions.last().map_or(0, |d| d.chapter_index);
        let focus = self
            .minutes
            .iter()
            .filter(|m| m.status != Status::Pass)
            .max_by_key(|m| {
                let duration = (m.end_ms - m.start_ms).max(1);
                (
                    m.status,
                    m.unresolved_ms * 1000 / duration,
                    m.video_shortfall_ms * 1000 / duration,
                    std::cmp::Reverse(m.minute),
                )
            });
        json!({"project_id":self.project_id,"status":self.status,"revision":self.revision,
            "mode":self.mode,"mode_policy":self.mode_policy,
            "total":self.decisions.len(),"global_issues":self.global_issues.iter().take(5).collect::<Vec<_>>(),
            "blocked":self.blocked.len(),"review":self.review.len(),"queries":self.discovery.len(),
            "media_mix":self.media_mix,
            "video_queries":self.discovery.iter().filter(|q| q.kind == "video").count(),
            "beats_with_video_queries":video_jobs.len(),
            "chapter_count":chapters,
            "minute_count":self.minutes.len(),
            "focus_minute":focus.map(|m|m.minute),
            "final_review_cut":self.final_review_cut,
            "minutes_to_review":self.minutes.iter().filter(|m|m.status != Status::Pass).map(|m|m.minute).collect::<Vec<_>>(),
            "minutes_short_of_footage":self.minutes.iter().filter(|m|m.video_shortfall_ms > 0).map(|m|m.minute).collect::<Vec<_>>(),
            "minutes_needing_search":self.minutes.iter().filter(|m|m.beats.iter().any(|id|
                window.searchable_video_beats.contains(id))).map(|m|m.minute).collect::<Vec<_>>(),
            "query_offset":window.offset,
            "next_query_offset":window.next_offset,
            "query_limit":window.max_queries,
            "query_budget":window.query_budget,
            "mode_queries_per_minute":self.mode_policy.max_web_queries,
            "total_query_jobs":window.total_jobs,
            "total_video_jobs":window.total_video_jobs,
            "searchable_video_beats":window.searchable_video_beats.len(),
            "constrained_beats":window.constrained_beats.len(),
            "research_rounds":self.mode_policy.research_passes,
            "critique_rounds":self.mode_policy.critique_passes,
            "web_requests_executed_by_planner":0,
            "searches_executed_by_planner":0,
            "next":if self.decisions.iter().any(|d| d.issues.iter().any(|x| x == "missing_director_plan")) {
                "Read studio-check --minute N for focus_minute and every unresolved minute. Direct the action in context and replan. Studio query drafts are local only."
            } else if window.max_queries == 0 && window.total_jobs > 0 {
                "Search is disabled by max_queries. Preserve that limit, use authorized local material or ask the agent to review the budget."
            } else if !video_jobs.is_empty() {
                "Read minute-plan.json. Sweep reviewed timed video queries. Resume or replace weak terms in minutes_needing_search. Page with next_query_offset. Acquire and inspect each trim."
            } else if window.next_offset.is_some() {
                "Review research.json and continue the same revision with studio-plan --query-offset using next_query_offset."
            } else if self.minutes.iter().any(|m| m.review_issue.is_some()) {
                "Watch and listen to the flagged minutes and joins. Record minute_reviews in studio.json against the current cut in minute-plan.json. Replan and check."
            } else if self.status == Status::Pass {
                "Check solved.json and verify local assets before Studio export."
            } else if self.final_review_cut.is_some() && self.status == Status::Review && self.review.is_empty() {
                "Watch and listen to the complete current cut. Only if approved, record final_review in studio.json with cut=final_review_cut, by, picture and sound. Replan and check."
            } else {
                "Read queue.json and global_issues. Preserve locks. Do not render a substitute."
            },
            "timing":{"adjusted":self.timing.adjusted_beats.len(),
                "emotional_holds":self.timing.emotional_holds,
                "reaction_tails":self.timing.reaction_tails,
                "hard_sync_preserved":self.timing.hard_sync_preserved},
            "first":self.blocked.iter().chain(&self.review).take(5).filter_map(|id|self.decisions.iter().find(|b|b.beat==*id))
                .map(|d|json!({"beat":d.beat,"next":d.next_step,"reason":d.issues.first().or(d.review.first())})).collect::<Vec<_>>(),
            "scope":self.scope})
    }
}

pub struct Plan {
    pub timeline: SolvedTimeline,
    pub report: StudioReport,
    pub editorial: EditorialPlan,
}

fn fingerprint<T: Serialize>(value: &T) -> Result<String> {
    // Canonicalize HashMap fields, whose iteration order changes across processes.
    let sorted = serde_json::to_value(value)?;
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&sorted)?)
    ))
}

/// Atoms contain deterministic structs and vectors. Stream the large arrays,
/// sorting the much smaller per-source map to remove process-dependent order.
fn vault_hash(v: &VaultStore) -> Result<String> {
    let digests: BTreeMap<_, _> = v.video_digests.iter().collect();
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, &(&v.topic, &v.model_id, &v.atoms, digests))?;
    Ok(format!("{:x}", hash.finalize()))
}

fn comparison_floor(n: &StoryNode, mode: ProductionMode) -> usize {
    if (n.tier == BeatTier::Hero || n.is_hook)
        && matches!(
            mode,
            ProductionMode::High | ProductionMode::XHigh | ProductionMode::Max
        )
    {
        5
    } else {
        3
    }
}

fn project_issues(b: &StudioBrief, bp: &DirectorBlueprint) -> Vec<String> {
    let mut issues = vec![];
    if (!bp.bgm_by_mood.is_empty()
        || bp.music_structure.is_some()
        || !bp.bgm_path.trim().is_empty())
        && (b.no_music
            || bp.premixed
            || !bp.bgm_by_mood.is_empty()
            || b.music.iter().all(|m| m.source.uri != bp.bgm_path))
    {
        issues.push("unreviewed_or_conflicting_music_lock".into());
    }
    if let Some(map) = &bp.music_structure {
        if bp.bgm_path != map.path
            || !b
                .music
                .iter()
                .any(|t| serde_json::to_value(&t.map).ok() == serde_json::to_value(map).ok())
        {
            issues.push("stale_or_unreviewed_music_map".into());
        }
    }
    if bp.premixed
        && (bp.voice_path.trim().is_empty() || bp.nodes.iter().any(|n| n.tier == BeatTier::Quote))
    {
        issues.push("invalid_premix".into());
    }
    issues
}

/// Return true only when an agent/editor supplied an actual picture intent.
/// Narration text alone is content, not a visual direction. Treating it as a
/// search query is the root cause of generic stock shots and slideshow-like
/// cuts on long-form projects.
pub(crate) fn authored_visual_plan(n: &StoryNode, c: &EvidenceContract) -> bool {
    let proposition = c.proposition.trim();
    (!proposition.is_empty() && proposition != c.sentence.trim())
        || (!n.visual_cue.trim().is_empty() && n.visual_cue.trim() != n.narration.trim())
        || !n.direction.must_show.is_empty()
        || n.direction.sync.is_some()
        || !n.search_queries.is_empty()
        || !n.required_characters.is_empty()
        || n.required_scope.is_some()
        || n.required_phase.is_some()
        || n.required_source_id.is_some()
        || n.required_scene_id.is_some()
        || n.pinned_atom_id.is_some()
        || n.direction.role != cinecore_ir::ShotRole::Auto
        || n.visual_strategy != cinecore_ir::VisualStrategy::Literal
        || !n.visual_subtext.trim().is_empty()
}

fn prepare(n: &mut StoryNode, b: &StudioBrief, c: &EvidenceContract, issues: &mut Vec<String>) {
    if c.sentence != n.narration {
        issues.push("sentence_changed_reconfirm_direction".into());
    }
    if c.proposition.trim().is_empty() {
        issues.push("missing_visual_proposition".into());
    }
    if !n.overlay_elements.is_empty()
        || !n.gfx_html_path.is_empty()
        || n.overlay_track_target.is_some()
        || n.text_behind_subject.is_some()
    {
        issues.push("unreviewed_external_layer".into());
    }
    for f in b
        .feedback
        .iter()
        .filter(|f| f.beat == n.id && f.decision == Decision::Lock)
    {
        if n.pinned_atom_id.as_ref().is_some_and(|id| id != &f.atom) {
            issues.push("conflicting_pins".into());
        } else {
            n.pinned_atom_id = Some(f.atom.clone());
        }
    }
    for label in c
        .objects
        .iter()
        .chain(std::iter::once(&c.action).filter(|a| !a.is_empty()))
    {
        if !n
            .direction
            .must_show
            .iter()
            .any(|s| cinecore_ir::same_label(s, label))
        {
            n.direction.must_show.push(label.clone());
        }
    }
    if n.direction
        .sync
        .as_ref()
        .is_some_and(|x| !c.action.is_empty() && !cinecore_ir::same_label(&x.event, &c.action))
    {
        issues.push("conflicting_action_anchors".into());
    }
    if n.direction.sync.is_some() && !n.word_clock_current() {
        issues.push("missing_action_word_clock".into());
    }
    if n.tier == BeatTier::Quote
        && (n
            .quote_duration_ms
            .is_some_and(|len| len == 0 || len > n.duration_ms().saturating_add(n.j_cut_ms))
            || n.speed > 0.05 && (n.speed - 1.0).abs() > 0.00001)
    {
        issues.push("quote_exceeds_reviewed_playback".into());
    }
    if n.tier != BeatTier::Quote && n.j_cut_ms > 0 {
        issues.push("unverified_audio_preroll".into());
    }
    if let Err(e) = n.validate_direction() {
        issues.push(format!("direction:{e}"));
    }
}

fn recommendation(row: &StudioDecision) -> String {
    let all = row
        .issues
        .iter()
        .chain(&row.review)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let s = if all.contains("missing_director_plan") {
        "Write the beat's visual proposition and SHOW/ACTION/PLACE/ERA/MOOD plan. Replan before hunting."
    } else if all.contains("beat_duration_outside_300ms_8s") {
        "Use verified local word alignment or an approved SRT split. Do not invent a timing to clear the gate."
    } else if all.contains("find_footage_to_replace_static_picture") {
        "Search for matching footage. Revisit an explicit photo or graphic lock with the agent before changing it."
    } else if all.contains("review_still_after_video_search") {
        "Search for footage. If none fits, document the query, rejection and exact still in still_review."
    } else if all.contains("confirm_footage_in_trim") {
        "Inspect the exact trim. Set picture on its witness or homogeneous source only after checking its content."
    } else if all.contains("missing_scene_key") {
        "Observe the action on the actual trim and bind its scene_key. Check the whole cut for the same performance under another name."
    } else if all.contains("beat_search_receipt") || all.contains("specific_video_search") {
        "Run a distinct timed search for this action. Bind the results with studio-acquire --discovery --picks, inspect their trims and compare. Reuse cleared local copies when available."
    } else if all.contains("inspect_public_trim_and_action") {
        "Watch this window in context. Record an editor observation and a scene_key for the actual action, or replace it."
    } else if all.contains("insufficient_distinct_video_comparison_candidates") {
        "Compare more witnessed actions from independent sources. Reuploads, extra in-points and repeated scene keys count only once."
    } else if all.contains("sequence_or_reuse_conflict") {
        "Find a different observed action or reaction for this beat. Check earlier scenes and future locks across chapters. Keep the gap open if no new shot fits."
    } else if all.contains("claim")
        || all.contains("citation")
        || all.contains("source_value")
        || all.contains("sources_needed")
        || all.contains("script_value")
    {
        "Check the statement against independent cited passages. Revise only with agent approval."
    } else if all.contains("rights") || all.contains("permission") {
        "Review this asset's rights and basis, or replace it with cleared material."
    } else if all.contains("voice")
        || all.contains("word")
        || all.contains("narrator")
        || all.contains("pronunciation")
    {
        "Re-align the authorized take. Verify every word, accent and speaker before editing."
    } else if all.contains("cause") || all.contains("reaction") || all.contains("performance") {
        "Check the preceding event, reaction and hold in the same scene."
    } else if all.contains("pacing") || all.contains("reading") {
        "Split or shorten the sentence, or explain the intentional rhythm in motivation."
    } else if !row.pending.is_empty() {
        "Inspect the candidate's actual trim and source, then resolve the listed issues."
    } else if row.status == Status::Block {
        "Find and inspect matching footage. Check video-queries.json, local files, source rights and trim observations."
    } else if row.status == Status::Review {
        "Resolve the editorial concern with the agent before final export."
    } else {
        "Ready for the next production stage."
    };
    s.to_owned()
}

pub fn plan(
    b: &StudioBrief,
    bp: &DirectorBlueprint,
    v: &VaultStore,
    style: &CartridgeSpec,
) -> Result<Plan> {
    plan_at(b, bp, v, style, 0)
}

pub fn plan_at(
    b: &StudioBrief,
    bp: &DirectorBlueprint,
    v: &VaultStore,
    style: &CartridgeSpec,
    query_offset: usize,
) -> Result<Plan> {
    ensure!(
        bp.project_name == b.project_name && !bp.project_name.trim().is_empty(),
        "Brief belongs to another project"
    );
    ensure!(
        bp.nodes
            .iter()
            .all(|n| n.end_ms <= 14_400_000 && n.start_ms <= 14_400_000 && n.j_cut_ms <= 2500),
        "Unsupported edit or pre-roll duration"
    );
    // Older projects can store an authored marker only on a heading. Fill
    // chapter membership on a planning copy without rewriting the blueprint.
    let mut nodes = bp.nodes.clone();
    cinecore_ir::chapters::assign_chapters(&mut nodes, &[]);
    let genres = b.resolve(&nodes)?;
    let graph = inspect_claims(b);
    let index = selection::Index::build(b, v)?;
    let local_takes = !b.sources.is_empty()
        && b.sources.values().all(|s| {
            (!s.origin.contains("://") || s.origin.starts_with("file:///"))
                && !s.uri.contains("://")
                && (s.rights.status == RightsStatus::Owned
                    || (s.rights.status == RightsStatus::Approved && s.rights.reviewer == "user"))
        });
    let mut global = project_issues(b, bp);
    let mut tl = SolvedTimeline {
        project_name: bp.project_name.clone(),
        video_title: bp.video_title.clone(),
        timeline_mode: bp.timeline_mode,
        voice_path: bp.voice_path.clone(),
        srt_path: bp.srt_path.clone(),
        aspect_ratio: bp.aspect_ratio.clone(),
        watermark_label: bp.watermark_label.clone(),
        premixed: bp.premixed,
        cartridge_name: style.name.clone(),
        breather_blocks: bp.breather_blocks.clone(),
        ..Default::default()
    };
    let mut pools = vec![];
    let mut checks = vec![];
    let mut prior = 0;
    for (n, (_, p)) in nodes.iter_mut().zip(&genres) {
        let mut errs = vec![];
        if n.start_ms != prior || n.end_ms <= n.start_ms {
            errs.push(format!("picture_clock:expected_{prior}"));
        }
        prior = n.end_ms;
        let mut pool = selection::Pool::default();
        if !n.is_breather
            && (n.duration_ms() < MIN_DIRECTOR_BEAT_MS || n.duration_ms() > MAX_DIRECTOR_BEAT_MS)
        {
            errs.push(format!(
                "beat_duration_outside_300ms_8s:{}ms",
                n.duration_ms()
            ));
        }
        if let Some(c) = b.beats.iter().find(|c| c.beat == n.id) {
            prepare(n, b, c, &mut errs);
            if !authored_visual_plan(n, c)
                && c.graphic.is_none()
                && !n.channel.eq_ignore_ascii_case("gfx")
                && n.tier != BeatTier::Quote
                && !n.is_breather
            {
                errs.push("missing_director_plan".into());
            }
            errs.extend(research::factual_issues(b, c, p, &graph));
            errs.extend(sound::check_sentence(n, c, &tl, b));
            if n.direction.sync.is_some() && tl.voice_path.is_empty() {
                errs.push("action_needs_recorded_voice".into());
            }
            if n.direction.cause_beat.is_some_and(|id| {
                !bp.nodes
                    .iter()
                    .any(|other| other.id == id && other.end_ms <= n.start_ms)
            }) {
                errs.push("missing_or_reversed_cause".into());
            }
            if n.tier == BeatTier::Quote
                && n.j_cut_ms > 0
                && (tl.timeline_mode != cinecore_ir::TimelineMode::DialogueMontage
                    || n.quote_source_ms.is_none()
                    || n.quote_duration_ms.is_none()
                    || n.j_cut_ms > n.start_ms)
            {
                errs.push("quote_needs_verified_preroll".into());
            }
            if c.graphic.is_none()
                && !n.channel.eq_ignore_ascii_case("gfx")
                && n.validate_direction().is_ok()
            {
                pool = index.candidates(n, c, p, style);
                // An agent pin constrains the final choice, not the research.
                let public = pool.ready.iter().chain(&pool.pending).any(|r| {
                    r.kind == "video" && b.sources.get(&r.source).is_some_and(Source::online)
                });
                let requested = n.tier == BeatTier::Quote || b.user_lock(n);
                if !requested
                    && (public
                        || (n.pinned_atom_id.is_none()
                            && b.footage.min_video_percent > 0
                            && !local_takes))
                {
                    let unpinned;
                    let options = if n.pinned_atom_id.is_some() {
                        let mut open = n.clone();
                        open.pinned_atom_id = None;
                        unpinned = index.candidates(&open, c, p, style);
                        &unpinned
                    } else {
                        &pool
                    };
                    let required = comparison_floor(n, b.mode);
                    let comparison = index.compare(n.id, options, required);
                    if public && !comparison.specific_search {
                        errs.push("missing_specific_video_search".into());
                    }
                    let origins = comparison.inspected.len();
                    pool.comparison = Some(comparison);
                    if origins < required {
                        errs.push(format!(
                            "insufficient_distinct_video_comparison_candidates:have_{origins}_need_{required}"
                        ));
                    }
                }
            }
        } else {
            errs.push("missing_beat_contract".into());
        }
        if !errs.is_empty() {
            pool.ready.clear();
        }
        checks.push(errs);
        pools.push(pool);
    }
    let variants = [
        Approach::Direct,
        Approach::Emotional,
        Approach::Contrast,
        Approach::Minimal,
    ];
    let policy = b.mode.policy();
    let paths: Vec<_> = variants
        .iter()
        .map(|&kind| selection::compose(kind, &nodes, &pools, &genres, v, policy))
        .collect();
    // Compare all alternatives with the same criteria. No click estimates or invented audience data.
    let merits: Vec<f64> = paths
        .iter()
        .map(|path| {
            let mut merit = 0.;
            let mut last: Option<&Candidate> = None;
            for (i, &pick) in path.picks.iter().enumerate() {
                let Some(row) = pick.map(|k| &pools[i].ready[k]) else {
                    last = None;
                    continue;
                };
                merit += row.score + row.emotion.min(1.) * 0.4 + row.confidence;
                if last
                    .is_some_and(|p| p.source == row.source && p.source_out_us != row.source_in_us)
                {
                    merit -= 0.7;
                }
                if nodes[i].pinned_atom_id.is_some() {
                    merit += 500.;
                }
                last = Some(row);
            }
            merit
        })
        .collect();
    let mut best = 0;
    for i in 1..paths.len() {
        if paths[i].count > paths[best].count
            || (paths[i].count == paths[best].count && merits[i] > merits[best])
        {
            best = i;
        }
    }
    let chosen = &paths[best];
    let alternatives = paths
        .iter()
        .enumerate()
        .map(|(i, path)| Alternative {
            approach: variants[i],
            count: path.count,
            merit: merits[i],
            changes: path
                .picks
                .iter()
                .zip(&chosen.picks)
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some(nodes[i].id))
                .collect(),
            choices: path
                .picks
                .iter()
                .enumerate()
                .map(|(i, k)| k.map(|j| pools[i].ready[j].atom.clone()))
                .collect(),
        })
        .collect();
    let mut decisions = vec![];
    let mut credits = BTreeMap::new();
    let mut virtual_cards = vec![];
    let mut chapter_index = 0;
    for (i, n) in nodes.iter().enumerate() {
        if i == 0 || n.is_section_start || n.section_number != nodes[i - 1].section_number {
            chapter_index += 1;
        }
        let (genre, p) = &genres[i];
        let c = b.beats.iter().find(|c| c.beat == n.id);
        let pool = &pools[i];
        let selected = chosen.picks[i].map(|j| pool.ready[j].clone());
        let mut issues = checks[i].clone();
        let mut review = vec![];
        let mut graphic = None;
        let mut sn = SolvedNode {
            node: n.clone(),
            ..Default::default()
        };
        if let Some(row) = &selected {
            if row.picture == Some(Picture::Footage)
                && row.scene_key.is_none()
                && (!local_takes || nodes.last().is_some_and(|n| n.end_ms >= 60_000))
            {
                review.push("missing_scene_key".into());
            }
            sn.chosen_atom_id = Some(row.atom.clone());
            sn.best_in_offset_ms = row.offset_ms;
            if let Some(src) = b.sources.get(&row.source) {
                credits.insert(src.origin.clone(), src.rights.attribution.clone());
            }
        } else if issues.is_empty() && p.allow_graphics && pool.ready.is_empty() {
            if let Some(c) = c {
                graphic = research::graphic(b, c, n);
                if graphic.is_some() {
                    let atom = card_atom(n, "");
                    ensure!(
                        !v.atoms.iter().any(|a| a.atom_id == atom.atom_id),
                        "Reserved graphic atom id"
                    );
                    sn.chosen_atom_id = Some(atom.atom_id.clone());
                    sn.node.channel = "gfx".into();
                    sn.node.direction.role = cinecore_ir::ShotRole::Graphic;
                    sn.node.media_mode = cinecore_ir::MediaMode::Auto;
                    virtual_cards.push(atom);
                    for key in &c.claims {
                        for item in &b.claims[key].citations {
                            if let Some(r) = &item.reproduction {
                                credits.insert(item.url.clone(), r.attribution.clone());
                            }
                        }
                    }
                }
            }
        }
        if sn.chosen_atom_id.is_none() {
            if n.pinned_atom_id.is_some() {
                issues.push("unresolved_director_lock".into());
            }
            if n.direction.cause_beat.is_some() {
                issues.push("unresolved_cause_or_reaction".into());
            }
            if !pool.ready.is_empty() {
                issues.push("sequence_or_reuse_conflict".into());
            } else if let Some(candidate) = pool.pending.first() {
                issues.extend(candidate.issues.iter().cloned());
            } else if c.is_some_and(|x| x.graphic.is_some()) {
                issues.push("unverified_or_disallowed_graphic".into());
            } else {
                issues.push("missing_observed_window".into());
            }
            sn.needs_refill = true;
            sn.refill_reason = issues.join(", ");
        }
        if let Some(c) = c {
            let [lo, hi] = p.pacing_ms;
            if (n.duration_ms() < lo || n.duration_ms() > hi)
                && n.tier != BeatTier::Quote
                && !n.is_breather
                && c.motivation.trim().is_empty()
            {
                review.push("pacing_outside_genre".into());
            }
            if c.on_screen_text
                && n.narration.split_whitespace().count() as u64 * 215 > n.duration_ms()
            {
                review.push("reading_time_too_short".into());
            }
        }
        let alternatives = pool
            .ready
            .iter()
            .enumerate()
            .filter(|(j, _)| Some(*j) != chosen.picks[i])
            .take(policy.alternatives_per_beat)
            .map(|(_, r)| r.clone())
            .collect();
        decisions.push(StudioDecision {
            beat: n.id,
            chapter: n.section_number,
            chapter_title: n.section_title.clone(),
            chapter_index,
            start_ms: n.start_ms,
            end_ms: n.end_ms,
            genre: genre.clone(),
            role: selection::role(&sn.node),
            narration: n.narration.clone(),
            proposition: c.map(|c| c.proposition.clone()).unwrap_or_default(),
            status: Status::Pass,
            issues,
            review,
            selected,
            comparison: pool.comparison.clone(),
            graphic,
            alternatives,
            pending: pool.pending.clone(),
            rejected: pool.rejected.clone(),
            next_step: String::new(),
        });
        tl.nodes.push(sn);
    }
    global.extend(sound::voice_issues(b, &tl));
    let public: Vec<_> = decisions
        .iter()
        .filter_map(|d| d.selected.as_ref())
        .filter(|c| c.public_clip.is_some())
        .collect();
    if public
        .iter()
        .map(|c| c.source_out_us - c.source_in_us)
        .sum::<u64>()
        > public.len() as u64 * 5_000_000
    {
        global.push("public_clip_average_exceeds_5_seconds".into());
    }
    let expanded;
    let view = if virtual_cards.is_empty() {
        v
    } else {
        let mut cloned = VaultStore::default();
        cloned.atoms.extend(
            decisions
                .iter()
                .filter_map(|d| d.selected.as_ref())
                .map(|x| v.atoms[x.index].clone()),
        );
        cloned.atoms.extend(virtual_cards);
        expanded = cloned;
        &expanded
    };
    // Give measured reactions and reflective beats a small amount of room
    // after source selection. This runs before editorial checks and edit
    // decisions so the exported timeline carries the same decision.
    let timing = emotional_timing::apply(&mut tl, view, policy);
    let editorial = EditorialPlan::selected(&tl, view, b.voice.as_ref().map(|v| v.duration_ms));
    global.extend(editorial.blocking_issues.clone());
    let media_mix = footage::assess(b, &mut decisions, &mut global);
    let mut blocked = vec![];
    for (i, (row, beat)) in decisions.iter_mut().zip(&editorial.beats).enumerate() {
        row.issues.extend(beat.blockers.iter().cloned());
        for reason in &beat.review {
            // Trim witnesses are stronger than pooled embeddings. Carry actual sequence risks forward.
            if [
                "check_repeated_image_",
                "check_story_order_after_",
                "three_visual_tone_changes",
                "sustained_mood_mismatch",
                "word_times_disagree",
                "source_reused_from_beat",
                "check_short_reaction_hold",
                "check_speaking_reaction",
            ]
            .iter()
            .any(|prefix| reason.starts_with(prefix))
                && b.beats
                    .iter()
                    .find(|c| c.beat == nodes[i].id)
                    .is_none_or(|c| c.motivation.trim().is_empty())
            {
                row.review.push(reason.clone());
            }
        }
        // Keep the handoff compact. Multiple independent validators can emit
        // the same issue, but the agent only needs one actionable occurrence.
        row.issues.sort();
        row.issues.dedup();
        if !row.issues.is_empty() {
            row.status = Status::Block;
            blocked.push(row.beat);
        } else if !row.review.is_empty() {
            row.status = Status::Review;
        }
        row.next_step = recommendation(row);
    }
    let mut edits = cinecore_ir::edit_decisions(&tl, view, style);
    for (i, d) in edits.iter_mut().enumerate() {
        let limit = genres[i].1.dissolve_ms;
        let boundary = i > 0 && genres[i - 1].0 != genres[i].0;
        if boundary
            || limit < 120
            || decisions[i].graphic.is_some()
            || (i > 0 && decisions[i - 1].graphic.is_some())
        {
            d.dissolve_ms = 0;
            if i != 0 {
                d.transition = "cut";
            }
            if boundary {
                d.reason = "agent_boundary";
            }
        } else {
            d.dissolve_ms = d.dissolve_ms.min(limit);
        }
    }
    let score = sound::design(b, &tl, view, &genres, &edits, &bp.bgm_path);
    for cue in &score.cues {
        credits.insert(cue.origin.clone(), cue.credit.clone());
    }
    if !bp.bgm_path.is_empty()
        && !score
            .cues
            .iter()
            .any(|c| c.track == "A2" && c.path == bp.bgm_path)
    {
        global.push("requested_music_did_not_clear_review".into());
    }
    if let Some(v) = &b.voice {
        credits.insert(v.source.origin.clone(), v.source.rights.attribution.clone());
    }
    global.sort();
    global.dedup();
    let minutes = footage::minutes(b, &mut decisions, &tl, &edits, &score)?;
    if minutes.iter().any(|m| m.video_shortfall_ms > 0) && media_mix.video_shortfall_ms == 0 {
        global.push("minute_footage_below_target:see_minute_plan".into());
    }
    let mut review = vec![];
    let mut missing: BTreeSet<_> = blocked.iter().copied().collect();
    for row in &decisions {
        if row.status == Status::Review {
            review.push(row.beat);
        }
        if row.review.iter().any(|r| {
            matches!(
                r.as_str(),
                "review_still_after_video_search" | "find_footage_to_replace_static_picture"
            )
        }) {
            missing.insert(row.beat);
        }
    }
    let (discovery, search_window) =
        research::discovery(b, &nodes, bp.premixed, &decisions, &missing, query_offset)?;
    let final_review_cut = if policy.requires_final_review {
        Some(fingerprint(&(
            &b.project_id,
            b.mode,
            minutes.iter().map(|m| &m.cut).collect::<Vec<_>>(),
        ))?)
    } else {
        None
    };
    let status = if !global.is_empty() || !blocked.is_empty() {
        Status::Block
    } else if !review.is_empty() || minutes.iter().any(|m| m.review_issue.is_some()) {
        Status::Review
    } else if final_review_cut.as_ref().is_some_and(|cut| {
        !b.final_review.as_ref().is_some_and(|r| {
            &r.cut == cut && !r.picture.trim().is_empty() && !r.sound.trim().is_empty()
        })
    }) {
        Status::Review
    } else {
        Status::Pass
    };
    let revision = fingerprint(&(
        env!("CARGO_PKG_VERSION"),
        b,
        bp,
        vault_hash(v)?,
        style,
        &tl,
        &edits,
        &score,
        &decisions,
    ))?;
    tl.studio = Some(StudioBinding {
        project_id: b.project_id.clone(),
        revision: revision.clone(),
    });
    let report=StudioReport{schema:1,project_id:b.project_id.clone(),intent:b.intent.clone(),mode:b.mode,mode_policy:policy,status,revision,
        scope:"Metadata plan only. Requires local materialization and editorial viewing for quality assessment.",
        global_issues:global,blocked,review,decisions,alternatives,claims:graph,edits,score,timing,media_mix,minutes,final_review_cut,discovery,search_window,credits,
        questions:vec!["What will the intended viewer understand from these pictures alone?".into(),
            "Where does the intended emotional turn land, and is there enough time to register it?".into(),
            "Which next question keeps the viewer watching? Use only local user/agent feedback.".into()]};
    Ok(Plan {
        timeline: tl,
        report,
        editorial,
    })
}

fn card_atom(n: &StoryNode, uri: &str) -> MediaAtom {
    let id = format!("__studio_card_{}", n.id);
    MediaAtom {
        source_id: id.clone(),
        atom_id: id,
        source_title: "Cited graphic".into(),
        uri: uri.into(),
        kind: "video".into(),
        clean: true,
        width: 1920,
        height: 1080,
        start_ms: 0,
        end_ms: n.duration_ms(),
        ..Default::default()
    }
}

#[cfg(test)]
mod director_plan_tests {
    use super::*;

    #[test]
    fn narration_copy_is_not_a_visual_plan() {
        let n = StoryNode {
            narration: "The market collapsed".into(),
            visual_cue: "The market collapsed".into(),
            ..Default::default()
        };
        let c = EvidenceContract {
            beat: 1,
            sentence: n.narration.clone(),
            proposition: n.narration.clone(),
            ..Default::default()
        };
        assert!(!authored_visual_plan(&n, &c));
    }

    #[test]
    fn explicit_show_and_action_make_a_visual_plan() {
        let mut n = StoryNode {
            narration: "The market collapsed".into(),
            visual_cue: "traders reacting on exchange floor".into(),
            ..Default::default()
        };
        n.direction.must_show.push("traders".into());
        let c = EvidenceContract {
            beat: 1,
            sentence: n.narration.clone(),
            proposition: n.visual_cue.clone(),
            ..Default::default()
        };
        assert!(authored_visual_plan(&n, &c));
    }

    #[test]
    fn studio_brief_does_not_copy_narration_into_proposition() {
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            video_title: "t".into(),
            nodes: vec![StoryNode {
                id: 1,
                narration: "An abstract claim".into(),
                visual_cue: "An abstract claim".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let brief = StudioBrief::new(&bp, "id".into(), "documentary".into());
        assert!(brief.beats[0].proposition.is_empty());
        assert!(!authored_visual_plan(&bp.nodes[0], &brief.beats[0]));
    }
}

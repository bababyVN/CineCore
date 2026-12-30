//! Studio files are local, project-specific editorial decisions. Search results are never decisions.
use anyhow::{ensure, Context, Result};
use cinecore_ir::{MusicStructureMap, StoryNode, VisualStrategy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenreProfile {
    pub pacing_ms: [u64; 2],
    pub sources_per_claim: usize,
    pub preferred_roles: Vec<String>,
    pub music_gain: f64,
    pub fx_gap_ms: u64,
    pub reaction_hold_ms: u64,
    pub dissolve_ms: u64,
    pub allow_contrast: bool,
    pub allow_graphics: bool,
    pub allow_photos: bool,
    pub max_source_ms: u64,
}

pub fn profiles() -> BTreeMap<String, GenreProfile> {
    serde_json::from_str(include_str!("../genres.json")).expect("built-in genre profiles")
}

/// Editorial effort profile selected by the agent before a project is planned.
///
/// The token figures are planning budgets for a 30-minute project. They are
/// soft targets for the remote agent, not a promise about provider billing.
/// Local indexing, ASR, vision embeddings and rendering remain outside these
/// figures.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProductionMode {
    /// Flagship mode. Spend more context only after local evidence has been
    /// indexed and keep a human/agent release gate.
    XHigh,
    /// Research mode. Bounded maximum effort for genuinely unresolved beats.
    /// It is intentionally finite and always requires final review.
    Max,
    High,
    #[default]
    Medium,
    Low,
}

impl std::str::FromStr for ProductionMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "high" => Ok(Self::High),
            "medium" | "med" => Ok(Self::Medium),
            "low" => Ok(Self::Low),
            "xhigh" | "x-high" => Ok(Self::XHigh),
            "max" => Ok(Self::Max),
            other => Err(format!(
                "unknown production mode {other}; use max, xhigh, high, medium or low"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ModePolicy {
    pub mode: ProductionMode,
    pub target_context_tokens_30m: u64,
    pub soft_context_limit_tokens_30m: u64,
    pub max_web_queries: usize,
    pub candidates_per_beat: usize,
    pub alternatives_per_beat: usize,
    pub research_passes: u8,
    pub critique_passes: u8,
    pub emotional_timing_weight: f64,
    pub intentional_lead_lag_ms: u64,
    /// XHigh and Max must stop for a final agent/user decision.
    pub requires_final_review: bool,
    /// Max is reserved for beats where another pass has measurable value.
    pub value_of_information_gate: bool,
}

impl ProductionMode {
    pub const fn policy(self) -> ModePolicy {
        match self {
            Self::Max => ModePolicy {
                mode: Self::Max,
                target_context_tokens_30m: 96_000_000,
                soft_context_limit_tokens_30m: 160_000_000,
                max_web_queries: 1_024,
                candidates_per_beat: 32,
                alternatives_per_beat: 10,
                research_passes: 6,
                critique_passes: 6,
                emotional_timing_weight: 1.2,
                intentional_lead_lag_ms: 900,
                requires_final_review: true,
                value_of_information_gate: true,
            },
            Self::XHigh => ModePolicy {
                mode: Self::XHigh,
                target_context_tokens_30m: 48_000_000,
                soft_context_limit_tokens_30m: 80_000_000,
                max_web_queries: 512,
                candidates_per_beat: 18,
                alternatives_per_beat: 6,
                research_passes: 4,
                critique_passes: 4,
                emotional_timing_weight: 1.2,
                intentional_lead_lag_ms: 900,
                requires_final_review: true,
                value_of_information_gate: true,
            },
            // Maximum research breadth and alternate editorial readings.
            Self::High => ModePolicy {
                mode: Self::High,
                target_context_tokens_30m: 24_000_000,
                soft_context_limit_tokens_30m: 40_000_000,
                max_web_queries: 256,
                candidates_per_beat: 12,
                alternatives_per_beat: 4,
                research_passes: 3,
                critique_passes: 3,
                emotional_timing_weight: 1.2,
                intentional_lead_lag_ms: 900,
                requires_final_review: false,
                value_of_information_gate: false,
            },
            // Best quality per remote token for a skilled individual.
            Self::Medium => ModePolicy {
                mode: Self::Medium,
                target_context_tokens_30m: 6_000_000,
                soft_context_limit_tokens_30m: 10_000_000,
                max_web_queries: 96,
                candidates_per_beat: 6,
                alternatives_per_beat: 2,
                research_passes: 2,
                critique_passes: 2,
                emotional_timing_weight: 1.2,
                intentional_lead_lag_ms: 900,
                requires_final_review: false,
                value_of_information_gate: false,
            },
            // Batch mode. Grounding and voice clock stay mandatory while
            // breadth, alternates and critique are deliberately bounded.
            Self::Low => ModePolicy {
                mode: Self::Low,
                target_context_tokens_30m: 1_200_000,
                soft_context_limit_tokens_30m: 2_000_000,
                max_web_queries: 24,
                candidates_per_beat: 3,
                alternatives_per_beat: 0,
                research_passes: 1,
                critique_passes: 1,
                emotional_timing_weight: 1.2,
                intentional_lead_lag_ms: 900,
                requires_final_review: false,
                value_of_information_gate: false,
            },
        }
    }
}

impl GenreProfile {
    pub(crate) fn validate(&self) -> Result<()> {
        let [lo, hi] = self.pacing_ms;
        ensure!(
            lo >= 100
                && lo <= hi
                && hi <= 120_000
                && self.sources_per_claim <= 10
                && (0.0..=0.4).contains(&self.music_gain)
                && self.dissolve_ms <= 600
                && self.reaction_hold_ms <= hi
                && (300..=120_000).contains(&self.fx_gap_ms)
                && (lo..=14_400_000).contains(&self.max_source_ms),
            "Invalid profile limits"
        );
        ensure!(
            !self.preferred_roles.is_empty()
                && self.preferred_roles.iter().all(|s| matches!(
                    s.as_str(),
                    "establishing"
                        | "action"
                        | "detail"
                        | "reaction"
                        | "evidence"
                        | "illustration"
                        | "pause"
                        | "graphic"
                        | "dialogue"
                )),
            "Unknown or empty shot grammar"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub genre: String,
    pub beat: Option<usize>,
    pub chapter: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RightsStatus {
    #[default]
    Unknown,
    Licensed,
    Owned,
    PublicDomain,
    Approved,
    Denied,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rights {
    pub status: RightsStatus,
    pub basis: String,
    pub reviewer: String,
    pub attribution: String,
}
impl Rights {
    pub fn cleared(&self) -> bool {
        !self.basis.trim().is_empty()
            && match self.status {
                RightsStatus::Unknown | RightsStatus::Denied => false,
                RightsStatus::Approved => matches!(self.reviewer.as_str(), "user" | "agent"),
                _ => true,
            }
    }
}

/// Scope for approval is a specific source and file, never a whole provider.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub origin: String,
    pub uri: String,
    /// What is shown, independent of the file extension. For mixed sources
    /// leave this unset and classify each observed trim on its witness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(default)]
    pub rights: Rights,
    /// Required for release. Never read source bytes during planning.
    #[serde(default)]
    pub sha256: String,
    /// Loaded from matching acquisition receipts, never accepted in studio.json.
    /// True when a lookup for this beat was not copied to other beats.
    #[serde(skip)]
    pub(crate) searches: BTreeMap<usize, bool>,
}

impl Source {
    pub(crate) fn online(&self) -> bool {
        let origin = self.origin.to_ascii_lowercase();
        origin.contains("https://") || origin.contains("http://")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Citation {
    pub url: String,
    pub publisher: String,
    pub excerpt: String,
    pub locator: String,
    pub verdict: Verdict,
    pub reproduction: Option<Rights>,
    #[serde(default)]
    pub primary: bool,
    /// Syndicated copies have the same independent origin.
    #[serde(default)]
    pub original_publisher: String,
    pub measurement: Option<Measurement>,
    /// Parent claims whose causal link is expressly supported in this passage.
    #[serde(default)]
    pub supports_causes: Vec<String>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Supports,
    Contradicts,
    Unchecked,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub value: f64,
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub text: String,
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub causes: Vec<String>,
    pub measurement: Option<Measurement>,
    #[serde(default)]
    pub citations: Vec<Citation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimBinding {
    /// Captures the reviewed pair so a paraphrase cannot drift after a rewrite.
    pub sentence: String,
    pub claim_text: String,
    pub by: Reviewer,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceContract {
    pub beat: usize,
    pub sentence: String,
    pub proposition: String,
    #[serde(default)]
    pub objects: Vec<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub claims: Vec<String>,
    #[serde(default)]
    pub claim_bindings: BTreeMap<String, ClaimBinding>,
    #[serde(default)]
    pub queries: Vec<String>,
    #[serde(default)]
    pub music_moods: Vec<String>,
    #[serde(default)]
    pub sound_events: Vec<String>,
    #[serde(default)]
    pub silence: bool,
    #[serde(default)]
    pub allow_cited_card: bool,
    pub graphic: Option<Graphic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_review: Option<StillReview>,
    #[serde(default)]
    pub required_performance: String,
    #[serde(default)]
    pub motivation: String,
    #[serde(default)]
    pub on_screen_text: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "template", rename_all = "snake_case", deny_unknown_fields)]
pub enum Graphic {
    Quote {
        claim: String,
        citation: usize,
    },
    Map {
        claim: String,
        citation: usize,
        stops: Vec<Stop>,
    },
    Statistic {
        claim: String,
        citation: usize,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// A still exception is bound to a shot, its meaning and a reviewed query.
/// It never waives the source, observation, rights or overall duration gate.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillReview {
    pub atom: String,
    pub proposition: String,
    pub query: String,
    pub reason: String,
    pub by: Reviewer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picture {
    Footage,
    Photo,
    Graphic,
}

/// An assertion about the exact visible range, in original source time (not clip time).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub beat: usize,
    pub atom: String,
    /// Same filmed action across copies, distinct from a location or story chapter.
    #[serde(default, alias = "scene_id", skip_serializing_if = "Option::is_none")]
    pub scene_key: Option<String>,
    pub source: String,
    pub proposition: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub method: ObservationMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    pub confidence: f64,
    #[serde(default)]
    pub claims: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub performance: String,
    #[serde(default)]
    pub cause_confirmed: bool,
    #[serde(default)]
    pub framing: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservationMethod {
    Editor,
    LocalVision,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub project_id: String,
    pub beat: usize,
    pub sentence: String,
    pub atom: String,
    pub by: Reviewer,
    pub decision: Decision,
    pub reason: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reviewer {
    User,
    Agent,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Prefer,
    Reject,
    Lock,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceProfile {
    pub source: Source,
    pub duration_ms: u64,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub synthetic: bool,
    #[serde(default)]
    pub authorized: bool,
    #[serde(default)]
    pub checks: Vec<TakeCheck>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeCheck {
    pub beat: usize,
    pub transcript: String,
    pub speaker: String,
    pub accent: String,
    pub identity: f64,
    pub pronunciation_confirmed: bool,
    pub emotion: f64,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Music {
    pub source: Source,
    pub map: MusicStructureMap,
    pub instrumental: bool,
    pub measured_lufs: f64,
    pub peak_db: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub source: Source,
    pub event: String,
    pub onset_ms: u64,
    pub duration_ms: u64,
    pub peak_db: f64,
    pub confidence: f64,
    #[serde(default)]
    pub mood: String,
}

/// A local editorial judgement bound to the actual pictures, words, joins and sound cues.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MinuteReview {
    pub cut: String,
    pub anchor_beat: usize,
    pub turn: String,
    pub sound: String,
    pub bridge: String,
    pub by: Reviewer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalReview {
    pub cut: String,
    pub by: Reviewer,
    pub picture: String,
    pub sound: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct StudioBrief {
    pub schema: u8,
    pub project_id: String,
    pub project_name: String,
    pub intent: String,
    pub genre: String,
    #[serde(default)]
    pub mode: ProductionMode,
    pub profiles: BTreeMap<String, GenreProfile>,
    pub changes: Vec<Change>,
    pub beats: Vec<EvidenceContract>,
    pub claims: BTreeMap<String, Claim>,
    pub sources: BTreeMap<String, Source>,
    /// Project-relative directories explicitly selected from studio-acquire.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footage_batches: Vec<String>,
    pub observations: Vec<Witness>,
    pub feedback: Vec<Feedback>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub minute_reviews: BTreeMap<usize, MinuteReview>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_review: Option<FinalReview>,
    pub voice: Option<VoiceProfile>,
    pub music: Vec<Music>,
    pub effects: Vec<Effect>,
    pub no_music: bool,
    pub no_effects: bool,
    pub no_graphics: bool,
    pub no_photos: bool,
    pub max_queries: usize,
    /// Share of the complete picture clock, including graphics and gaps.
    #[serde(default)]
    pub footage: FootagePolicy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FootagePolicy {
    /// Zero is reserved for intentionally still/graphic-led projects.
    pub min_video_percent: u8,
}

impl Default for FootagePolicy {
    fn default() -> Self {
        Self { min_video_percent: 80 }
    }
}

impl StudioBrief {
    pub(crate) fn user_lock(&self, n: &StoryNode) -> bool {
        self.feedback.iter().any(|f| f.beat == n.id && f.by == Reviewer::User
            && f.decision == Decision::Lock && n.pinned_atom_id.as_ref() == Some(&f.atom))
    }

    pub fn new(bp: &cinecore_ir::DirectorBlueprint, id: String, genre: String) -> Self {
        let beats = bp
            .nodes
            .iter()
            .map(|n| EvidenceContract {
                beat: n.id,
                sentence: n.narration.clone(),
                // Do not prefill an unplanned picture with narration. The
                // agent must author what the camera should show before hunt.
                proposition: if (n.visual_cue.trim().is_empty()
                    || n.visual_cue.trim() == n.narration.trim())
                    && !n.explicit_evidence()
                    && n.visual_strategy == cinecore_ir::VisualStrategy::Literal
                    && n.visual_subtext.trim().is_empty()
                {
                    String::new()
                } else {
                    n.effective_cue()
                },
                objects: n.direction.must_show.clone(),
                action: n
                    .direction
                    .sync
                    .as_ref()
                    .map(|s| s.event.clone())
                    .unwrap_or_default(),
                claims: vec![],
                claim_bindings: BTreeMap::new(),
                queries: n.search_queries.iter().map(|x| x.to_string()).collect(),
                music_moods: vec![],
                sound_events: vec![],
                silence: false,
                allow_cited_card: false,
                graphic: None,
                still_review: None,
                required_performance: String::new(),
                motivation: String::new(),
                on_screen_text: false,
            })
            .collect();
        Self {
            schema: 1,
            project_id: id,
            project_name: bp.project_name.clone(),
            intent: bp.video_title.clone(),
            genre,
            mode: ProductionMode::High,
            // A script-first project is video-first. A still is an explicit
            // editorial choice, never the silent fallback for missing footage.
            no_photos: true,
            beats,
            max_queries: ProductionMode::High.policy().max_web_queries,
            ..Default::default()
        }
    }

    /// Resolve anchors by sequence position, including sparse, non-monotonic IDs.
    pub(crate) fn resolve(&self, nodes: &[StoryNode]) -> Result<Vec<(String, GenreProfile)>> {
        ensure!(
            self.schema == 1
                && !self.project_id.trim().is_empty()
                && !self.intent.trim().is_empty(),
            "Expected schema 1, a project_id and an approved intent"
        );
        ensure!(
            !nodes.is_empty() && self.max_queries <= self.mode.policy().max_web_queries,
            "Empty script or excessive query budget"
        );
        ensure!(
            self.footage.min_video_percent <= 100,
            "footage.min_video_percent must be between 0 and 100"
        );
        let mut all = profiles();
        for (key, p) in &self.profiles {
            ensure!(
                !key.trim().is_empty() && !all.contains_key(key),
                "Use a unique name for a custom genre: {key}"
            );
            p.validate()?;
            all.insert(key.clone(), p.clone());
        }
        let ids: BTreeSet<_> = nodes.iter().map(|n| n.id).collect();
        ensure!(ids.len() == nodes.len(), "Duplicate beat IDs");
        ensure!(
            self.beats.iter().all(|c| ids.contains(&c.beat))
                && self
                    .beats
                    .iter()
                    .map(|c| c.beat)
                    .collect::<BTreeSet<_>>()
                    .len()
                    == self.beats.len(),
            "Duplicate or orphaned evidence contract"
        );
        ensure!(
            self.observations.iter().all(|w| ids.contains(&w.beat)
                && w.scene_key.as_ref().is_none_or(|k| !k.trim().is_empty())
                && w.start_ms < w.end_ms
                && (0.0..=1.0).contains(&w.confidence)
                && (0.0..=1.0).contains(&w.framing)),
            "Invalid observation"
        );
        ensure!(
            self.beats.iter().all(|b| {
                b.claims.iter().collect::<BTreeSet<_>>().len() == b.claims.len()
                    && b.claim_bindings.keys().all(|key| b.claims.contains(key))
            }),
            "Duplicate or orphaned claim mapping"
        );
        let mut decisions = BTreeMap::new();
        for f in &self.feedback {
            ensure!(!f.atom.trim().is_empty(), "Missing feedback atom");
            if let Some(old) = decisions.insert((f.beat, &f.atom), f.decision) {
                ensure!(
                    (old == Decision::Reject) == (f.decision == Decision::Reject),
                    "Conflicting feedback on beat {} for {}",
                    f.beat,
                    f.atom
                );
            }
            ensure!(
                f.project_id == self.project_id
                    && !f.reason.trim().is_empty()
                    && nodes
                        .iter()
                        .any(|n| n.id == f.beat && n.narration == f.sentence),
                "Foreign, stale or incomplete feedback for beat {}",
                f.beat
            );
        }
        let mut assets = BTreeMap::new();
        for source in self
            .sources
            .values()
            .chain(self.voice.iter().map(|v| &v.source))
            .chain(self.music.iter().map(|v| &v.source))
            .chain(self.effects.iter().map(|v| &v.source))
        {
            ensure!(
                source.sha256.is_empty()
                    || (source.sha256.len() == 64
                        && source.sha256.bytes().all(|c| c.is_ascii_hexdigit())),
                "Invalid SHA-256 in source {}",
                source.origin
            );
            if !source.uri.is_empty() {
                let identity = serde_json::to_string(source)?;
                if let Some(prev) = assets.insert(&source.uri, identity.clone()) {
                    ensure!(
                        prev == identity,
                        "Conflicting provenance, rights or digest on {}",
                        source.uri
                    );
                }
            }
        }
        ensure!(
            self.music
                .iter()
                .map(|t| &t.source.uri)
                .collect::<BTreeSet<_>>()
                .len()
                == self.music.len(),
            "Duplicate music maps for one recording"
        );
        if let Some(v) = &self.voice {
            ensure!(
                v.checks.iter().all(|e| ids.contains(&e.beat)
                    && (0.0..=1.).contains(&e.identity)
                    && (0.0..=1.).contains(&e.emotion)
                    && e.start_ms < e.end_ms
                    && e.end_ms <= v.duration_ms),
                "Invalid take review or stale recording range"
            );
        }
        let mut switches = BTreeMap::new();
        for change in &self.changes {
            let at = match (change.beat, change.chapter) {
                (Some(id), None) => nodes
                    .iter()
                    .position(|n| n.id == id)
                    .context("Missing sentence anchor")?,
                (None, Some(id)) => {
                    let indices: Vec<_> = nodes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, n)| {
                            (n.section_number == Some(id)
                                && (i == 0
                                    || nodes[i - 1].section_number != Some(id)
                                    || n.is_section_start))
                                .then_some(i)
                        })
                        .collect();
                    ensure!(
                        indices.len() == 1,
                        "Missing or ambiguous chapter anchor {id}"
                    );
                    indices[0]
                }
                _ => anyhow::bail!("A style change needs exactly one beat or chapter"),
            };
            ensure!(
                switches.insert(at, change.genre.clone()).is_none(),
                "Conflicting style changes"
            );
        }
        let mut current = self.genre.clone();
        ensure!(all.contains_key(&current), "Unknown base genre {current}");
        nodes
            .iter()
            .enumerate()
            .map(|(idx, n)| {
                if let Some(s) = switches.get(&idx) {
                    current = s.clone();
                }
                let p = all
                    .get(&current)
                    .with_context(|| format!("Unknown genre {current}"))?
                    .clone();
                ensure!(
                    n.visual_strategy == VisualStrategy::Literal || p.allow_contrast,
                    "Beat {} requests a figurative shot outside the approved genre",
                    n.id
                );
                Ok((current.clone(), p))
            })
            .collect()
    }
}

#[cfg(test)]
mod production_mode_tests {
    use super::*;

    #[test]
    fn flagship_modes_are_finite_and_require_review() {
        assert_eq!("x-high".parse::<ProductionMode>().unwrap(), ProductionMode::XHigh);
        assert_eq!("max".parse::<ProductionMode>().unwrap(), ProductionMode::Max);
        for mode in [ProductionMode::XHigh, ProductionMode::Max] {
            let policy = mode.policy();
            assert!(policy.requires_final_review);
            assert!(policy.value_of_information_gate);
            assert!(policy.soft_context_limit_tokens_30m > policy.target_context_tokens_30m);
        }
    }

    #[test]
    fn briefs_without_a_stored_mode_keep_the_legacy_default() {
        let policy = ProductionMode::default().policy();
        assert_eq!(policy.mode, ProductionMode::Medium);
        assert!(!policy.requires_final_review);
        assert!(policy.target_context_tokens_30m < ProductionMode::High.policy().target_context_tokens_30m);
    }

    #[test]
    fn review_cost_does_not_change_the_editorial_core() {
        let baseline = ProductionMode::Medium.policy();
        for mode in [ProductionMode::Low, ProductionMode::High,
                     ProductionMode::XHigh, ProductionMode::Max] {
            let policy = mode.policy();
            assert_eq!(policy.emotional_timing_weight, baseline.emotional_timing_weight);
            assert_eq!(policy.intentional_lead_lag_ms, baseline.intentional_lead_lag_ms);
        }
        assert!(ProductionMode::Low.policy().candidates_per_beat <
                ProductionMode::High.policy().candidates_per_beat);
        assert!(ProductionMode::High.policy().critique_passes <
                ProductionMode::Max.policy().critique_passes);
    }
}

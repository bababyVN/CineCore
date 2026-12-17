//! Editorial decisions shared by selection, timing, audio, graphics and review.
//! A search phrase, a file title or a transcript does not establish what is on screen.
use crate::{BeatTier, DirectorIntent, MediaAtom, ShotSize, SolvedNode, StoryNode, VisualStrategy};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// Quantized feature direction from a measured source timestamp, relative to this take.
/// The solver uses cosine, so the original scale cancels out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualSample {
    pub at_ms: u64,
    pub vector: Vec<i8>,
}

/// Evidence for one proposed range. Never implies recognition of a named event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchWindow {
    pub offset_ms: u64,
    pub source_length_ms: u64,
    pub samples: usize,
    pub consecutive_matches: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotRole {
    #[default]
    Auto,
    Establishing,
    Action,
    Detail,
    Reaction,
    Evidence,
    Illustration,
    Pause,
    Graphic,
    Dialogue,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShotDirection {
    pub role: ShotRole,
    #[serde(skip_serializing_if="Option::is_none")]
    pub cause_beat: Option<usize>,
    /// Logical AND. Use a canonical label shared with the observation or detector.
    pub must_show: Vec<String>,
    pub avoid: Vec<String>,
    pub sync: Option<ActionSync>,
}

impl ShotDirection {
    pub fn is_empty(&self) -> bool {
        self.role == ShotRole::Auto && self.cause_beat.is_none()
            && self.must_show.is_empty()
            && self.avoid.is_empty()
            && self.sync.is_none()
    }
    pub fn needs_observations(&self) -> bool {
        self.sync.is_some() || !self.must_show.is_empty() || !self.avoid.is_empty()
    }
}

/// 'lead_ms' is positive if the action should appear just BEFORE its spoken cue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionSync {
    pub phrase: String,
    pub event: String,
    /// One-based. Required when the phrase occurs more than once.
    #[serde(default)]
    pub occurrence: Option<usize>,
    #[serde(default)]
    pub lead_ms: i32,
}

/// An actual sighting inside this take. Absolute file times are not accepted.
/// None denotes a subject present throughout the shot, never an action onset.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualObservation {
    pub label: String,
    #[serde(default)]
    pub at_ms: Option<u64>,
    pub source: ObservationSource,
    #[serde(default)]
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSource {
    Editor,
    Detector,
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn same_label(a: &str, b: &str) -> bool {
    let x = words(a);
    !x.is_empty() && x == words(b)
}

impl VisualObservation {
    pub fn reliable(&self) -> bool {
        match self.source {
            ObservationSource::Editor => true,
            ObservationSource::Detector => {
                self.confidence.is_some_and(|p| (0.80..=1.0).contains(&p))
            }
        }
    }
}

impl crate::VaultStore {
    /// Recompute manifest annotations on every ingest, including cached takes.
    /// The edit can keep its own separate per-take observations.
    pub fn bind_source_observations(&mut self, manifest: &crate::SourceManifest) -> Result<usize> {
        let mut sources = std::collections::HashMap::new();
        for s in &manifest.sources {
            ensure!(
                sources.insert(s.id.as_str(), s).is_none(),
                "Duplicate source id {}",
                s.id
            );
            for o in &s.observations {
                o.validate_label(&s.id)?;
            }
        }
        let mut count = 0;
        for a in &mut self.atoms {
            a.source_observations.clear();
            let Some(s) = sources.get(a.source_id.as_str()) else {
                continue;
            };
            if s.id.starts_with("hv3v_"){
                if let Some(origin)=s.tags.iter().find_map(|tag|tag.strip_prefix("slice_origin_ms_")?.parse::<u64>().ok()){
                    a.source_origin_ms=origin;
                }
            }
            let base = a.source_origin_ms.saturating_add(a.start_ms);
            for mark in &s.observations {
                let mut local = mark.clone();
                if let Some(at) = mark.at_ms {
                    ensure!(!a.is_photo(), "Timed source observation on photo {}", s.id);
                    let Some(t) = at.checked_sub(base).filter(|&t| t < a.duration_ms()) else {
                        continue;
                    };
                    local.at_ms = Some(t);
                }
                a.source_observations.push(local);
                count += 1;
            }
        }
        Ok(count)
    }
}

impl VisualObservation {
    fn validate_label(&self, id: &str) -> Result<()> {
        ensure!(!words(&self.label).is_empty(), "Empty observation in {id}");
        if self.source == ObservationSource::Detector || self.confidence.is_some() {
            ensure!(
                self.confidence.is_some_and(|c| (0.0..=1.0).contains(&c)),
                "Invalid or missing confidence on {} in {id}",
                self.label
            );
        }
        Ok(())
    }
}

impl MediaAtom {
    pub fn sightings(&self) -> impl Iterator<Item = &VisualObservation> {
        self.observations.iter().chain(&self.source_observations)
    }

    pub fn same_source(&self, other: &Self) -> bool {
        self.atom_id == other.atom_id
            || (!self.source_id.is_empty() && self.source_id == other.source_id)
            || (!self.uri.is_empty() && self.uri == other.uri)
    }
    pub fn source_interval_us(&self, p: &crate::playback::Playback) -> (u64, u64) {
        let start = self
            .source_origin_ms
            .saturating_mul(1000)
            .saturating_add(p.start_us);
        (start, start.saturating_add(p.duration_us))
    }
    pub fn observed_throughout(&self, label: &str) -> bool {
        self.sightings()
            .any(|o| o.at_ms.is_none() && o.reliable() && same_label(&o.label, label))
            || (self.is_photo()
                && self
                    .detected_objects
                    .iter()
                    .any(|o| (0.80..=1.0).contains(&o.score) && same_label(&o.label, label)))
    }

    pub fn validate_observations(&self) -> Result<()> {
        for o in self.sightings() {
            o.validate_label(&self.atom_id)?;
            if let Some(ms) = o.at_ms {
                ensure!(
                    !self.is_photo() && ms < self.duration_ms(),
                    "Observation '{}' at {}ms outside take {}",
                    o.label,
                    ms,
                    self.atom_id
                );
            }
        }
        Ok(())
    }
}

impl StoryNode {
    pub fn shot_role(&self) -> ShotRole {
        if self.tier == BeatTier::Quote {
            return ShotRole::Dialogue;
        }
        if self.is_breather || self.intent == DirectorIntent::EmotionalBreathe {
            return ShotRole::Pause;
        }
        if self.channel.eq_ignore_ascii_case("gfx") {
            return ShotRole::Graphic;
        }
        if self.direction.role != ShotRole::Auto {
            return self.direction.role;
        }
        if self.direction.sync.is_some() || self.intent == DirectorIntent::DramaticAction {
            return ShotRole::Action;
        }
        if !self.direction.must_show.is_empty() {
            return ShotRole::Detail;
        }
        if self.visual_strategy != VisualStrategy::Literal {
            return ShotRole::Illustration;
        }
        if self.intent == DirectorIntent::ComedyPunchline {
            return ShotRole::Reaction;
        }
        if self.is_section_start || self.is_title_card {
            return ShotRole::Establishing;
        }
        ShotRole::Illustration
    }

    /// Readability beats decorating the image during dialogue, a reaction or a reveal.
    pub fn reserves_picture(&self) -> bool {
        self.direction.needs_observations()
            || !self.overlay_elements.is_empty()
            || !self.gfx_html_path.trim().is_empty()
            || matches!(
                self.shot_role(),
                ShotRole::Dialogue | ShotRole::Pause | ShotRole::Graphic | ShotRole::Reaction
            )
    }

    pub fn important_audio(&self) -> bool {
        matches!(
            self.shot_role(),
            ShotRole::Dialogue | ShotRole::Pause | ShotRole::Reaction
        )
    }

    pub fn framing_fit(&self, size: ShotSize) -> f64 {
        match (self.shot_role(), size) {
            (ShotRole::Establishing, ShotSize::WS)
            | (ShotRole::Action, ShotSize::MS)
            | (ShotRole::Detail | ShotRole::Reaction | ShotRole::Evidence, ShotSize::CU) => 0.75,
            _ => 0.0,
        }
    }

    pub fn word_clock_current(&self) -> bool {
        if self.words.is_empty() {
            return false;
        }
        self.words
            .iter()
            .all(|w| w.start_ms < w.end_ms && w.end_ms <= self.duration_ms())
            && self
                .words
                .windows(2)
                .all(|pair| pair[0].start_ms < pair[1].start_ms && pair[0].end_ms <= pair[1].end_ms)
            && (self.narration.trim().is_empty()
                || self
                    .words
                    .iter()
                    .flat_map(|w| words(&w.word))
                    .eq(words(&self.narration)))
    }

    /// Only measured word times count. Do not interpolate an event from text length.
    pub fn phrase_ms(&self, phrase: &str, occurrence: Option<usize>) -> Option<u64> {
        let tokens = words(phrase);
        if tokens.is_empty() || !self.word_clock_current() {
            return None;
        }
        let track: Vec<_> = self
            .words
            .iter()
            .flat_map(|w| words(&w.word).into_iter().map(|t| (t, w.start_ms)))
            .collect();
        let mut hits = track
            .windows(tokens.len())
            .filter(|s| s.iter().zip(&tokens).all(|((text, _), k)| text == k))
            .map(|s| s[0].1);
        if let Some(n) = occurrence {
            return hits.nth(n.checked_sub(1)?);
        }
        let hit = hits.next()?;
        hits.next().is_none().then_some(hit)
    }

    pub fn action_ms(&self) -> Result<Option<u64>> {
        let Some(link) = &self.direction.sync else {
            return Ok(None);
        };
        let id = self.id;
        let t=self.phrase_ms(&link.phrase,link.occurrence)
            .with_context(||format!("Beat {id}: missing or ambiguous recorded phrase '{}'. Check word timings and occurrence.",link.phrase))?;
        let at = i128::from(t) - i128::from(link.lead_ms);
        ensure!(
            at >= 0 && at < i128::from(self.duration_ms()),
            "Beat {id}: action falls outside the shot"
        );
        Ok(Some(at as u64))
    }

    pub fn validate_direction(&self) -> Result<()> {
        let d = &self.direction;
        if d.is_empty() {
            return Ok(());
        }
        let id = self.id;
        ensure!(
            d.role == ShotRole::Auto || d.role == self.shot_role(),
            "Beat {id}: conflicting shot role"
        );
        ensure!(
            d.role != ShotRole::Dialogue || self.tier == BeatTier::Quote,
            "Beat {id}: dialogue needs a quote beat"
        );
        ensure!(
            d.role != ShotRole::Dialogue || !self.narration.trim().is_empty(),
            "Beat {id}: dialogue needs the requested line"
        );
        ensure!(
            d.role != ShotRole::Graphic || self.channel.eq_ignore_ascii_case("gfx"),
            "Beat {id}: graphic needs channel=gfx"
        );
        for key in d.must_show.iter().chain(&d.avoid) {
            ensure!(
                !words(key).is_empty(),
                "Beat {id}: empty visual requirement"
            );
        }
        ensure!(
            !d.must_show
                .iter()
                .any(|key| d.avoid.iter().any(|k| same_label(key, k))),
            "Beat {id}: a subject cannot be both required and excluded"
        );
        if let Some(link) = &d.sync {
            ensure!(
                !matches!(
                    self.shot_role(),
                    ShotRole::Graphic | ShotRole::Pause | ShotRole::Dialogue
                ) && self.media_mode != crate::MediaMode::Photo,
                "Beat {id}: action sync needs moving picture under narration"
            );
            ensure!(
                !words(&link.event).is_empty()
                    && !d.avoid.iter().any(|key| same_label(key, &link.event)),
                "Beat {id}: missing or excluded action"
            );
            self.action_ms()?;
        }
        Ok(())
    }

    /// Resolve a legal source window, in microseconds relative to this atom.
    /// Candidate offsets are interval boundaries or exact event placements.
    pub fn directed_offset_us(
        &self,
        atom: &MediaAtom,
        desired: u64,
        length: u64,
        rate: f64,
        available: u64,
    ) -> Result<u64> {
        let d = &self.direction;
        let max_start = available.saturating_sub(length);
        let desired = desired.min(max_start);
        if !d.needs_observations() {
            return Ok(desired);
        }
        self.validate_direction()?;
        atom.validate_observations()?;
        ensure!(
            length > 0 && length <= available,
            "Beat {}: empty source window",
            self.id
        );
        // Do not satisfy a requirement with the last microsecond of a shot.
        // Keep a frame of air around observations, except at the take edges.
        let guard = 50_000.min(length / 4);
        let mut offsets = vec![desired];
        let action = self.action_ms()?;
        if let (Some(link), Some(at)) = (&d.sync, action) {
            ensure!(
                !atom.is_photo(),
                "Beat {}: a still cannot show timed motion",
                self.id
            );
            let source_delay = (at as f64 * 1000.0 * rate).round() as u64;
            offsets.clear();
            for o in atom
                .sightings()
                .filter(|o| o.reliable() && same_label(&o.label, &link.event))
            {
                if let Some(mark) = o.at_ms {
                    let Some(p) = mark.saturating_mul(1000).checked_sub(source_delay) else {
                        continue;
                    };
                    if p <= max_start && source_delay < length {
                        offsets.push(p);
                    }
                }
            }
            ensure!(
                !offsets.is_empty(),
                "Beat {}: no usable '{}' onset in {}",
                self.id,
                link.event,
                atom.atom_id
            );
        } else if self.tier != BeatTier::Quote {
            offsets.extend([0, max_start]);
            for t in atom
                .sightings()
                .filter(|o| o.reliable())
                .filter_map(|o| o.at_ms)
            {
                let p = t.saturating_mul(1000);
                for bound in [
                    p.saturating_sub(guard),
                    p.saturating_add(guard).saturating_add(1),
                    p.saturating_sub(length.saturating_add(guard)),
                    p.saturating_add(guard).saturating_sub(length),
                ] {
                    if bound <= max_start {
                        offsets.push(bound);
                    }
                }
            }
        }
        offsets.sort_by_key(|t| t.abs_diff(desired));
        for start in offsets {
            let seen = |key: &str, exclude: bool| {
                atom.observed_throughout(key)
                    || atom.sightings().any(|o| {
                        o.reliable()
                            && same_label(&o.label, key)
                            && o.at_ms.is_some_and(|ms| {
                                let t = ms.saturating_mul(1000);
                                if exclude {
                                    start.saturating_sub(guard) < t.saturating_add(1)
                                        && t < start.saturating_add(length).saturating_add(guard)
                                } else {
                                    let head = if start == 0 { 0 } else { guard };
                                    let tail = if start == max_start { 1 } else { guard.max(1) };
                                    t >= start + head && t <= start + length - tail
                                }
                            })
                    })
            };
            if d.must_show.iter().all(|k| seen(k, false)) && d.avoid.iter().all(|k| !seen(k, true))
            {
                return Ok(start);
            }
        }
        bail!(
            "Beat {}: {} lacks required visible subjects or contains an excluded subject",
            self.id,
            atom.atom_id
        )
    }
}

impl SolvedNode {
    pub fn chosen_candidate(&self) -> Option<&crate::CandidatePick> {
        let chosen = self.chosen_atom_id.as_deref()?;
        self.top_candidates.iter().find(|c| c.atom_id == chosen)
    }
}

/// Similarity is attached to the selected take, not to its rank. Older
/// project files only retained a rounded score inside an explanation.
impl crate::CandidatePick {
    pub fn similarity(&self) -> Option<f64> {
        self.visual_similarity
            .or_else(|| {
                let value = self
                    .reason
                    .split('|')
                    .find_map(|part| part.trim().strip_prefix("SigLIP="))?;
                value.split_whitespace().next()?.parse::<f64>().ok()
            })
            .filter(|v| v.is_finite())
    }
}

impl SolvedNode {
    pub fn chosen_similarity(&self) -> Option<f64> {
        let pick = self.chosen_candidate()?;
        if pick
            .window
            .as_ref()
            .is_some_and(|w| w.offset_ms != self.best_in_offset_ms)
        {
            return None;
        }
        pick.similarity()
    }
}

impl StoryNode {
    pub fn explicit_evidence(&self) -> bool {
        !self.direction.must_show.is_empty() || self.direction.sync.is_some()
    }
    /// For inherited scene annotations, an exact label can qualify a
    /// candidate, never a substring in a generic multi-character caption.
    pub fn cast_matches(&self, a: &MediaAtom) -> bool {
        self.required_characters
            .iter()
            .filter(|name| !name.trim().is_empty())
            .all(|name| {
                a.characters.iter().any(|label| same_label(label, name))
                    || a.observed_throughout(name)
            })
    }
    pub fn spoken_conflict(&self, a: &MediaAtom) -> bool {
        a.has_lip_flap
            && !a.is_photo()
            && self.tier != BeatTier::Quote
            && (self.tier == BeatTier::Broll
                || self.shot_role() == ShotRole::Reaction
                || self.shot_role() == ShotRole::Detail
                || self.shot_role() == ShotRole::Evidence)
    }
    pub fn similarity_floor(&self) -> f64 {
        if self
            .required_scene_id
            .as_ref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            0.055
        } else {
            0.085
        }
    }
}

impl SolvedNode {
    pub fn needs_search(&self, floor: f64) -> bool {
        let n = &self.node;
        if n.channel.eq_ignore_ascii_case("gfx") || n.pinned_atom_id.is_some() || n.is_breather {
            return false;
        }
        self.chosen_atom_id.is_none()
            || self.needs_refill
            || (n.tier != BeatTier::Quote
                && !n.explicit_evidence()
                && self.chosen_similarity().is_none_or(|s| s < floor))
    }
    pub fn needs_visual_review(&self) -> bool {
        self.chosen_atom_id.is_none()
            || self.needs_refill
            || (!self.node.explicit_evidence()
                && !self.node.has_requested_dialogue()
                && !self.node.channel.eq_ignore_ascii_case("gfx")
                && (self.chosen_similarity().is_none_or(|x| x < 0.105)
                    || self
                        .chosen_candidate()
                        .and_then(|p| p.window.as_ref())
                        .is_some_and(|w| {
                            w.consecutive_matches < 2 || w.offset_ms != self.best_in_offset_ms
                        })))
    }

    pub fn invalidate_selection_score(&mut self) {
        self.top_candidates.clear();
        self.needs_refill = true;
        self.refill_reason = "cue_changed_resolve_required".into();
    }

    /// Alternative atoms can describe overlapping parts of the very same file.
    pub fn shares_source_time(&self, a: &MediaAtom, other: &Self, b: &MediaAtom) -> bool {
        if a.atom_id == b.atom_id {
            return true;
        }
        if a.is_photo() || b.is_photo() {
            return false;
        }
        if !a.same_source(b) {
            return false;
        }
        let (Ok(left), Ok(right)) = (self.playback(a, None), other.playback(b, None)) else {
            return true;
        };
        let (lo, hi) = a.source_interval_us(&left);
        let (other_lo, other_hi) = b.source_interval_us(&right);
        lo < other_hi && other_lo < hi
    }
}

impl crate::SolvedTimeline {
    pub fn as_edit_blueprint(&self) -> crate::DirectorBlueprint {
        crate::DirectorBlueprint {
            premixed: self.premixed,
            timeline_mode: self.timeline_mode,
            breather_blocks: self.breather_blocks.clone(),
            music_structure: self.music_structure.clone(),
            project_name: self.project_name.clone(),
            video_title: self.video_title.clone(),
            watermark_label: self.watermark_label.clone(),
            voice_path: self.voice_path.clone(),
            srt_path: self.srt_path.clone(),
            bgm_path: self.bgm_path.clone(),
            bgm_by_mood: self.bgm_by_mood.clone(),
            aspect_ratio: self.aspect_ratio.clone(),
            nodes: self.nodes.iter().map(|sn| sn.node.clone()).collect(),
            ..Default::default()
        }
    }

    pub fn measured_similarity(&self) -> (Option<f64>, usize) {
        let (sum, count) = self
            .nodes
            .iter()
            .filter_map(SolvedNode::chosen_similarity)
            .fold((0.0, 0usize), |(sum, count), x| (sum + x, count + 1));
        ((count > 0).then(|| sum / count as f64), count)
    }

    /// Validate against the current edit without mutating it on a failed proposal.
    pub fn proposed_take(
        &self,
        beat: usize,
        id: &str,
        lock: bool,
        atoms: &std::collections::HashMap<&str, &MediaAtom>,
    ) -> Result<SolvedNode> {
        let mut proposal = self
            .nodes
            .iter()
            .find(|sn| sn.node.id == beat)
            .context("Unknown beat")?
            .clone();
        let a = atoms.get(id).context("Unknown take")?;
        let n = &proposal.node;
        ensure!(
            n.accepts_take(a) && n.cast_matches(a),
            "Take {id} conflicts with beat {beat}"
        );
        if !lock {
            ensure!(
                n.accepts_auto_swap(a),
                "Protected beat {beat} or unsuitable alternate {id}"
            );
            let pick = proposal.top_candidates.iter().find(|c| c.atom_id == id);
            ensure!(
                n.explicit_evidence()
                    || pick.is_some_and(|p| p
                        .similarity()
                        .is_some_and(|s| s >= n.similarity_floor())
                        && p.window.as_ref().is_none_or(|w| w.consecutive_matches >= 2)),
                "No measured visual support for alternate {id}"
            );
        }
        proposal.replace_take(id.to_string(), lock);
        let p = proposal.playback(a, None)?;
        if proposal.node.direction.needs_observations() {
            proposal.best_in_offset_ms = (p.start_us / 1000).saturating_sub(a.start_ms);
        }
        for other in self.nodes.iter().filter(|sn| sn.node.id != beat) {
            if let Some(b) = other
                .chosen_atom_id
                .as_deref()
                .and_then(|aid| atoms.get(aid))
            {
                ensure!(
                    !proposal.shares_source_time(a, other, b),
                    "Beat {beat} would repeat source used by beat {}",
                    other.node.id
                );
            }
        }
        Ok(proposal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CandidatePick, WordTiming};

    fn observed(label: &str, at_ms: Option<u64>) -> VisualObservation {
        VisualObservation {
            label: label.into(),
            at_ms,
            source: ObservationSource::Editor,
            confidence: None,
        }
    }
    #[test]
    fn editorial_manifest_times_rebase_once_across_cached_and_trimmed_sources() {
        let base = MediaAtom {
            source_id: "file".into(),
            start_ms: 4000,
            end_ms: 7000,
            source_origin_ms: 6000,
            observations: vec![observed("room", None)],
            ..Default::default()
        };
        let mut catalog = crate::VaultStore {
            atoms: vec![base],
            ..Default::default()
        };
        let mut source = crate::SourceManifest {
            topic: "".into(),
            sources: vec![crate::SourceEntry {
                id: "file".into(),
                observations: vec![
                    observed("old", Some(9999)),
                    observed("enter", Some(10000)),
                    observed("pass", Some(11990)),
                    observed("next", Some(13000)),
                ],
                ..Default::default()
            }],
        };
        assert_eq!(catalog.bind_source_observations(&source).unwrap(), 2);
        assert_eq!(catalog.bind_source_observations(&source).unwrap(), 2);
        assert_eq!(
            catalog.atoms[0]
                .sightings()
                .map(|s| s.at_ms)
                .collect::<Vec<_>>(),
            vec![None, Some(0), Some(1990)]
        );
        source.sources[0].observations.clear();
        assert_eq!(catalog.bind_source_observations(&source).unwrap(), 0);
        assert!(catalog.atoms[0].observed_throughout("room"));
        assert_eq!(catalog.atoms[0].sightings().count(), 1);
    }

    fn speaking() -> StoryNode {
        let words = [("Họ", 100), ("thu", 900), ("hộ", 1200), ("chiếu", 1600)]
            .iter()
            .map(|&(word, t)| WordTiming {
                word: word.into(),
                start_ms: t,
                end_ms: t + 150,
            })
            .collect();
        StoryNode {
            id: 4,
            start_ms: 8200,
            end_ms: 10200,
            narration: "Họ thu hộ chiếu.".into(),
            words,
            direction: ShotDirection {
                must_show: vec!["passport".into()],
                sync: Some(ActionSync {
                    phrase: "thu".into(),
                    event: "handover".into(),
                    lead_ms: 100,
                    ..Default::default()
                }),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn editorial_place_action_on_spoken_word_at_authored_rate() {
        let n = StoryNode {
            speed: 1.25,
            ..speaking()
        };
        let mut a = MediaAtom {
            start_ms: 5000,
            end_ms: 11000,
            clean: true,
            observations: vec![observed("passport", None), observed("handover", Some(3000))],
            ..Default::default()
        };
        let sn = SolvedNode {
            node: n,
            ..Default::default()
        };
        let p = sn.playback(&a, None).unwrap();
        assert_eq!(p.start_us, 7_000_000);
        assert_eq!(p.duration_us, 2_500_000);
        assert_eq!((8_000_000 - p.start_us) as f64 / p.speed, 800_000.);
        assert!(sn.playback(&a, Some(9_300_000)).is_err());
        a.observations[1].at_ms = None;
        assert!(sn.playback(&a, None).is_err());
    }

    #[test]
    fn editorial_title_transcript_and_weak_detector_do_not_prove_a_sighting() {
        let mut n = speaking();
        n.direction.sync = None;
        let mut a = MediaAtom {
            start_ms: 3000,
            end_ms: 6500,
            clean: true,
            source_title: "passport".into(),
            transcript: "passport".into(),
            observations: vec![VisualObservation {
                source: ObservationSource::Detector,
                confidence: Some(0.61),
                ..observed("passport", Some(2500))
            }],
            ..Default::default()
        };
        assert!(!n.accepts_take(&a));
        a.observations[0].confidence = Some(0.92);
        assert!(n.accepts_take(&a));
        let p = SolvedNode {
            node: n.clone(),
            ..Default::default()
        }
        .playback(&a, None)
        .unwrap();
        assert!(p.start_us + p.duration_us >= 5_550_000);
        n.direction.avoid.push("logo".into());
        a.observations.push(observed("logo", Some(2480)));
        assert!(!n.accepts_take(&a));
        a.observations[1].at_ms = Some(120);
        assert!(n.accepts_take(&a));
        n.direction.avoid.push("Passport".into());
        assert!(n.validate_direction().is_err());
    }

    #[test]
    fn editorial_ambiguous_and_stale_words_are_never_guessed() {
        let mut n = speaking();
        assert_eq!(n.phrase_ms("hộ chiếu", None), Some(1200));
        n.narration = "Họ không thu hộ chiếu.".into();
        assert!(n.action_ms().is_err());
        n.narration = "thu thu hộ chiếu".into();
        n.words[0].word = "Thu".into();
        assert!(n.action_ms().is_err());
        assert_eq!(n.phrase_ms("thu", Some(2)), Some(900));
        assert_eq!(n.phrase_ms("thu", Some(0)), None);
        n.words[0].end_ms = 2200;
        assert_eq!(n.phrase_ms("thu", Some(2)), None);
    }

    #[test]
    fn editorial_literal_cue_is_preserved_and_selected_take_has_its_own_score() {
        let n = StoryNode {
            visual_cue: "passport".into(),
            visual_subtext: "bird".into(),
            ..Default::default()
        };
        assert_eq!(n.effective_cue(), "passport");
        let mut sn = SolvedNode {
            node: n,
            chosen_atom_id: Some("b".into()),
            top_candidates: vec![
                CandidatePick {
                    window: None,
                    atom_id: "a".into(),
                    score: 44.,
                    reason: "SigLIP=0.23".into(),
                    visual_similarity: None,
                },
                CandidatePick {
                    window: None,
                    atom_id: "b".into(),
                    score: 2.,
                    reason: "SigLIP=0.08".into(),
                    visual_similarity: Some(0.075),
                },
            ],
            ..Default::default()
        };
        assert_eq!(sn.chosen_similarity(), Some(0.075));
        sn.replace_take("c".into(), true);
        assert_eq!(sn.chosen_similarity(), None);
        sn.replace_take("a".into(), true);
        assert_eq!(sn.chosen_similarity(), Some(0.23));
    }
}

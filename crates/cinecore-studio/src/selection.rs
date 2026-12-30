//! Enumerate only grounded source windows. Scores break ties inside that set.
use crate::model::*;
use cinecore_ir::{
    same_label, BeatTier, CartridgeSpec, DialogueEvidence, ObservationSource, ShotRole, ShotSize,
    SolvedNode, StoryNode, VaultStore, VisualStrategy,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

fn public_clip(origin: &str) -> Option<String> {
    static PLATFORM: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(
        r"(?i)https?://(?:[a-z0-9-]+\.)*(youtube\.com|youtube-nocookie\.com|youtu\.be|vimeo\.com|tiktok\.com|instagram\.com|facebook\.com|fb\.watch|twitter\.com|x\.com|bilibili\.com|b23\.tv)/([^\s<>]+)"
    ).unwrap());
    let c = PLATFORM.captures(origin)?;
    let host = c[1].to_ascii_lowercase();
    let (path, query) = c[2].split_once('?').unwrap_or((&c[2], ""));
    let path = path.split('#').next()?.trim_matches('/');
    if matches!(host.as_str(), "youtube.com" | "youtube-nocookie.com" | "youtu.be") {
        let id = if host == "youtu.be" { path.split('/').next()? }
        else if path == "watch" { query.split(['&', '#']).find_map(|q| q.strip_prefix("v="))? }
        else { path.split('/').nth(1)? };
        return Some(format!("youtube:{id}"));
    }
    let host = if host == "twitter.com" { "x.com" } else { &host };
    Some(format!("{host}/{}", if path == "watch" { &c[2] } else { path }))
}

#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub atom: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_key: Option<String>,
    pub source: String,
    pub source_in_us: u64,
    pub source_out_us: u64,
    pub offset_ms: u64,
    pub kind: String,
    pub picture: Option<Picture>,
    pub provenance: String,
    #[serde(skip)]
    pub(super) public_clip: Option<String>,
    #[serde(skip)]
    digest: String,
    pub evidence: String,
    pub confidence: f64,
    pub issues: Vec<String>,
    pub measured_audio_ms: u64,
    pub speech_ms: u64,
    pub transcript: String,
    pub performance: Option<String>,
    pub cause_confirmed: bool,
    pub framing: f64,
    pub emotion: f64,
    pub score: f64,
    #[serde(skip)]
    pub index: usize,
}

#[derive(Default)]
pub(crate) struct Pool {
    pub ready: Vec<Candidate>,
    pub pending: Vec<Candidate>,
    pub rejected: BTreeMap<String, usize>,
    pub comparison: Option<Comparison>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Comparison {
    pub required: usize,
    pub inspected: Vec<String>,
    pub declined: usize,
    pub specific_search: bool,
}

impl Pool {
    fn reject(&mut self, reason: &str) {
        *self.rejected.entry(reason.into()).or_default() += 1;
    }
}

pub(crate) struct Index<'a> {
    brief: &'a StudioBrief,
    vault: &'a VaultStore,
    witnesses: HashMap<(usize, &'a str), Vec<&'a Witness>>,
    labels: HashMap<String, Vec<usize>>,
    names: HashMap<&'a str, usize>,
    marked: HashMap<usize, Vec<usize>>,
}

fn label_key(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

impl<'a> Index<'a> {
    /// Count a witnessed near-miss without ever making it a selectable shot.
    pub fn compare(&self, beat: usize, pool: &Pool, required: usize) -> Comparison {
        let mut report = Comparison { required, ..Default::default() };
        let mut seen = HashSet::new();
        let mut observations = Vec::new();
        for w in self.brief.observations.iter().filter(|w| w.beat == beat
            && w.method == ObservationMethod::Editor && w.confidence >= 0.8
            && w.scene_key.is_some() && !w.note.trim().is_empty() && !w.proposition.trim().is_empty()) {
            let Some(&idx) = self.names.get(w.atom.as_str()) else { continue };
            let a = &self.vault.atoms[idx];
            let Some(s) = self.brief.sources.get(&w.source) else { continue };
            if a.kind != "video" || a.source_id != w.source || s.uri != a.uri || !s.rights.cleared()
                || (s.online() && !s.searches.contains_key(&beat))
                || a.source_origin_ms.saturating_add(a.start_ms) > w.start_ms
                || a.source_origin_ms.saturating_add(a.end_ms) < w.end_ms
                || !matches!(s.picture, None | Some(Picture::Footage))
                || w.picture.or(s.picture) != Some(Picture::Footage) {
                continue;
            }
            let declined = self.brief.feedback.iter().find(|f|
                f.beat == beat && f.atom == w.atom && f.decision == Decision::Reject);
            if declined.is_none() && !pool.ready.iter().any(|r| r.index == idx
                && r.evidence == "editor_trim" && r.picture == Some(Picture::Footage)
                && r.source_in_us >= w.start_ms.saturating_mul(1000)
                && r.source_out_us <= w.end_ms.saturating_mul(1000)) {
                continue;
            }
            observations.push((w, s, declined));
        }
        // Always credit usable takes first if a reupload also appeared as a rejection.
        observations.sort_by_key(|(_, _, declined)| declined.is_some());
        for (w, s, declined) in observations {
            let mut keys = vec![("url", public_clip(&s.origin).unwrap_or_else(|| s.origin.clone())),
                ("file", s.uri.clone()), ("scene", label_key(w.scene_key.as_deref().unwrap())),
                ("note", label_key(&w.note))];
            if !s.sha256.is_empty() {
                keys.push(("digest", s.sha256.to_ascii_lowercase()));
            }
            if let Some(f) = declined {
                keys.push(("reason", label_key(&f.reason)));
            }
            if keys.iter().any(|key| key.1.is_empty() || seen.contains(key)) {
                continue;
            }
            seen.extend(keys);
            report.inspected.push(w.source.clone());
            report.declined += usize::from(declined.is_some());
            report.specific_search |= s.searches.get(&beat) == Some(&true);
        }
        report
    }

    pub fn build(brief: &'a StudioBrief, vault: &'a VaultStore) -> anyhow::Result<Self> {
        let mut by = Self {
            brief,
            vault,
            witnesses: HashMap::new(),
            labels: HashMap::new(),
            names: HashMap::new(),
            marked: HashMap::new(),
        };
        for (i, a) in vault.atoms.iter().enumerate() {
            anyhow::ensure!(
                !a.atom_id.trim().is_empty() && by.names.insert(&a.atom_id, i).is_none(),
                "Missing or duplicate atom id {}",
                a.atom_id
            );
            for o in a.sightings().filter(|o| o.reliable()) {
                by.labels.entry(label_key(&o.label)).or_default().push(i);
            }
            if a.is_photo() {
                for o in &a.detected_objects {
                    by.labels.entry(label_key(&o.label)).or_default().push(i);
                }
            }
        }
        for w in &brief.observations {
            if let Some(&i) = by.names.get(w.atom.as_str()) {
                by.witnesses.entry((w.beat, &w.atom)).or_default().push(w);
                by.marked.entry(w.beat).or_default().push(i);
            }
        }
        Ok(by)
    }

    pub fn candidates(
        &self,
        n: &StoryNode,
        c: &EvidenceContract,
        p: &GenreProfile,
        style: &CartridgeSpec,
    ) -> Pool {
        let mut out = Pool::default();
        let requested = n.tier == BeatTier::Quote || self.brief.user_lock(n);
        let feedback: Vec<_> = self
            .brief
            .feedback
            .iter()
            .filter(|f| f.beat == n.id)
            .collect();
        let mut shortlist = self.marked.get(&n.id).cloned().unwrap_or_default();
        for tag in n
            .direction
            .must_show
            .iter()
            .chain(n.direction.sync.iter().map(|s| &s.event))
            .chain(std::iter::once(&c.proposition))
        {
            if let Some(items) = self.labels.get(&label_key(tag)) {
                shortlist.extend(items);
            }
        }
        if let Some(id) = n
            .pinned_atom_id
            .as_deref()
            .and_then(|id| self.names.get(id))
        {
            shortlist.push(*id);
        }
        shortlist.sort_unstable();
        shortlist.dedup();
        if shortlist.is_empty() {
            out.reject("no_sighting_for_proposition");
        }
        for idx in shortlist {
            let a = &self.vault.atoms[idx];
            if feedback
                .iter()
                .any(|f| f.atom == a.atom_id && f.decision == Decision::Reject)
            {
                out.reject("project_rejection");
                continue;
            }
            if n.pinned_atom_id.as_ref().is_some_and(|id| id != &a.atom_id) {
                out.reject("locked_elsewhere");
                continue;
            }
            if !matches!(a.kind.as_str(), "photo" | "video")
                || a.source_id.is_empty()
                || a.uri.trim().is_empty()
                || a.validate_observations().is_err()
                || !n.accepts_take(a)
                || !n.cast_matches(a)
                || n.spoken_conflict(a)
            {
                out.reject("direction_or_take_conflict");
                continue;
            }
            if a.is_photo()
                && (self.brief.no_photos
                    || !p.allow_photos
                    || !c.action.is_empty()
                    || !c.required_performance.is_empty())
            {
                out.reject("moving_picture_required");
                continue;
            }
            if !a.is_photo() && a.duration_ms() == 0 {
                out.reject("unknown_take_duration");
                continue;
            }
            if !a.is_photo() && a.width > 0 && a.height > 0 && a.width.min(a.height) < 240 {
                out.reject("low_resolution");
                continue;
            }
            // A source can be semantically relevant while still being visibly
            // unusable. Keep these artifacts out of the ready pool instead of
            // hiding them behind a crop, zoom or a high semantic score.
            if !a.is_photo()
                && a.width > 0
                && a.height > 0
                && a.width.min(a.height) < style.min_width
            {
                out.reject("below_editorial_min_width");
                continue;
            }
            if !a.is_photo() && a.has_corner_bug && !a.overlay_cropped_out {
                out.reject("uncropped_corner_bug");
                continue;
            }
            if !a.is_photo() && a.letterbox_ratio > 0.18 {
                out.reject("excessive_letterbox_or_pillarbox");
                continue;
            }
            let witnesses = self
                .witnesses
                .get(&(n.id, &a.atom_id[..]))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let base = a.source_origin_ms.saturating_add(a.start_ms);
            let mut offsets = vec![0];
            if !a.is_photo() {
                for w in witnesses {
                    if let Some(x) = w.start_ms.checked_sub(base) {
                        offsets.push(x);
                    }
                }
                for s in a
                    .sightings()
                    .filter(|o| o.reliable())
                    .filter_map(|o| o.at_ms)
                {
                    offsets.push(s.saturating_sub(n.duration_ms() / 2));
                }
                for win in n.performance_windows(a) {
                    offsets.push(
                        win[2]
                            .at_ms
                            .saturating_sub(n.duration_ms().saturating_sub(p.reaction_hold_ms)),
                    );
                }
            }
            offsets.sort_unstable();
            offsets.dedup();
            let preferred = feedback
                .iter()
                .any(|f| f.atom == a.atom_id && f.decision == Decision::Prefer);
            let base_score = cinecore_solver::score_unary_with_digest(
                n,
                None,
                a,
                self.vault.video_digests.get(&a.source_id),
                style,
            )
            .map(|(score, _)| score.clamp(-5., 5.) / 5.)
            .unwrap_or_default();
            let mut ranges = std::collections::HashSet::new();
            for offset in offsets {
                let sn = SolvedNode {
                    node: n.clone(),
                    best_in_offset_ms: offset,
                    ..Default::default()
                };
                let Ok(play) = sn.playback(a, None) else {
                    out.reject("unusable_trim");
                    continue;
                };
                if !a.is_photo()
                    && (play.speed < 0.75
                        || play.speed > 1.5
                        || (n.speed < 0.05 && (play.speed - 1.).abs() > 0.001))
                {
                    out.reject("insufficient_source_duration");
                    continue;
                }
                let (lo, hi) = a.source_interval_us(&play);
                if !ranges.insert((lo, hi)) {
                    continue;
                }
                let local_us = play
                    .start_us
                    .saturating_sub(a.start_ms.saturating_mul(1000));
                let start = local_us.div_ceil(1000);
                let end = local_us.saturating_add(play.duration_us).div_ceil(1000);
                // SolvedNode persists a millisecond offset. Re-resolving must pick
                // the same reviewed range even at fractional playback rates.
                let saved_ms = local_us / 1000;
                if sn.best_in_offset_ms != saved_ms {
                    let restored = SolvedNode {
                        node: n.clone(),
                        best_in_offset_ms: saved_ms,
                        ..Default::default()
                    };
                    if !restored.playback(a, None).is_ok_and(|q| {
                        q.start_us == play.start_us && q.duration_us == play.duration_us
                    }) {
                        out.reject("unstable_submillisecond_trim");
                        continue;
                    }
                }
                let visible = |o: &cinecore_ir::VisualObservation| {
                    o.reliable() && o.at_ms.is_none_or(|t| start <= t && t < end)
                };
                let witness = witnesses
                    .iter()
                    .copied()
                    .filter(|w| {
                        w.source == a.source_id
                            && same_label(&c.proposition, &w.proposition)
                            && w.start_ms.saturating_mul(1000) <= lo
                            && w.end_ms.saturating_mul(1000) >= hi
                            && !w.note.trim().is_empty()
                            && w.confidence >= 0.8
                    })
                    .max_by(|x, y| {
                        (x.method == ObservationMethod::Editor)
                            .cmp(&(y.method == ObservationMethod::Editor))
                            .then_with(|| x.confidence.total_cmp(&y.confidence))
                    });
                let mut issues = vec![];
                let observed = a.observed_throughout(&c.proposition)
                    || a.sightings()
                        .any(|o| visible(o) && same_label(&o.label, &c.proposition));
                let direct = a.sightings().any(|o| {
                    visible(o)
                        && o.source == ObservationSource::Editor
                        && same_label(&o.label, &c.proposition)
                });
                if witness.is_none() && !observed {
                    out.reject("unverified_visual_proposition");
                    continue;
                }
                if n.direction.must_show.iter().any(|tag| {
                    !a.observed_throughout(tag)
                        && !a
                            .sightings()
                            .any(|o| visible(o) && same_label(&o.label, tag))
                }) {
                    out.reject("required_subject_outside_trim");
                    continue;
                }
                if !c.action.trim().is_empty()
                    && !a
                        .sightings()
                        .any(|o| o.at_ms.is_some() && visible(o) && same_label(&o.label, &c.action))
                {
                    out.reject("no_timed_action");
                    continue;
                }
                if n.required_characters.iter().any(|name| {
                    !a.sightings().any(|o| {
                        visible(o)
                            && same_label(name, &o.label)
                            && o.source == ObservationSource::Editor
                    })
                }) && !witness.is_some_and(|w| w.method == ObservationMethod::Editor)
                {
                    issues.push("confirm_identity_and_era".into());
                }
                if !c.claims.is_empty()
                    && !witness.is_some_and(|w| {
                        w.method == ObservationMethod::Editor
                            && c.claims.iter().all(|key| w.claims.contains(key))
                    })
                {
                    issues.push("confirm_event_and_claims_in_trim".into());
                }
                if !c.required_performance.is_empty()
                    && !witness.is_some_and(|w| {
                        w.method == ObservationMethod::Editor
                            && same_label(&c.required_performance, &w.performance)
                    })
                {
                    issues.push("review_acting_in_context".into());
                }
                if n.visual_strategy != VisualStrategy::Literal && c.motivation.trim().is_empty() {
                    issues.push("contrast_requires_motivation".into());
                }
                let source = self.brief.sources.get(&a.source_id);
                if let Some(web) = source.filter(|s| !a.is_photo() && s.online()) {
                    if !requested && !web.searches.contains_key(&n.id) {
                        issues.push("missing_beat_search_receipt".into());
                    }
                    if !witness.is_some_and(|w| w.method == ObservationMethod::Editor && w.scene_key.is_some()) {
                        issues.push("inspect_public_trim_and_action".into());
                    }
                }
                // An MP4 container can hold a rendered slideshow. A reviewed
                // trim can narrow a source declaration, never promote a known
                // graphic or a photo into footage.
                let declared = source.and_then(|s| s.picture);
                let picture = if a.is_photo() {
                    Some(Picture::Photo)
                } else if matches!(declared, Some(Picture::Photo | Picture::Graphic)) {
                    declared
                } else {
                    witness.and_then(|w| w.picture).or(declared)
                };
                if picture == Some(Picture::Graphic) {
                    // Graphics require the separate cited-graphic checks.
                    out.reject("use_cited_graphic_contract");
                    continue;
                }
                if !a.is_photo() && picture == Some(Picture::Photo) {
                    out.reject("still_video_is_not_footage");
                    continue;
                }
                if picture.is_none() && self.brief.footage.min_video_percent > 0 {
                    issues.push("confirm_footage_in_trim".into());
                }
                let provenance = source.map(|s| s.origin.clone()).unwrap_or_default();
                if source.is_some_and(|s| s.rights.status == RightsStatus::Denied) {
                    out.reject("rights_denied");
                    continue;
                }
                if provenance.trim().is_empty() || source.is_none_or(|s| s.uri != a.uri) {
                    issues.push("source_provenance_missing_or_stale".into());
                }
                if source.is_none_or(|s| !s.rights.cleared()) {
                    issues.push("rights_pending".into());
                }
                let audio = a.sound_window(start, end);
                let reading = n.read_range(a, start, end);
                if n.tier == BeatTier::Quote {
                    let line = n.requested_line().unwrap_or(n.narration.trim());
                    let authored = matches!(
                        n.dialogue_window(a, start),
                        Ok((_, DialogueEvidence::AuthoredSource))
                    );
                    let audio_in = n.quote_source_ms.unwrap_or(a.start_ms + start);
                    let Some(qs) = audio_in.checked_sub(a.start_ms) else {
                        out.reject("quote_preroll_outside_take");
                        continue;
                    };
                    let qe = qs.saturating_add(n.quote_duration_ms.unwrap_or(n.duration_ms()));
                    let qa = a.sound_window(qs, qe);
                    if !authored
                        && !matches!(
                            n.dialogue_window(a, start),
                            Ok((_, DialogueEvidence::TimedLine))
                        )
                        || qe > a.duration_ms()
                        || line.is_empty()
                        || !same_label(line, &qa.transcript)
                        || qa.measured_ms != qe - qs
                        || qa.speech_ms == 0
                        || qa.quiet_ms == qe - qs
                        || qa.clipped_ms > 0
                        || a.silent_line(qs, qe)
                    {
                        out.reject("dialogue_or_audio_unverified");
                        continue;
                    }
                } else if a.has_lip_flap
                    || a.audio_tags
                        .iter()
                        .any(|t| t == "speech_without_detected_face")
                {
                    if !witness.is_some_and(|w| w.method == ObservationMethod::Editor) {
                        issues.push("visible_speech_under_narration".into());
                    }
                }
                if reading.tone_conflict && c.motivation.trim().is_empty() {
                    issues.push("emotional_conflict".into());
                }
                let performance = reading
                    .performance
                    .as_ref()
                    .map(|r| format!("{} → {} ({}ms hold)", r.from, r.to, r.tail_ms));
                if let Some(r) = &reading.performance {
                    if r.short_hold || r.tail_ms < p.reaction_hold_ms || r.speech_overlap {
                        issues.push("reaction_needs_room".into());
                    }
                }
                let framing = witness.map(|w| w.framing).unwrap_or(0.)
                    + n.framing_fit(a.shot_size)
                    + if reading.role_fit { 0.5 } else { 0. };
                let emotion = reading.adjustment + if performance.is_some() { 0.5 } else { 0. };
                let emotional_weight = self.brief.mode.policy().emotional_timing_weight;
                let confidence = witness.map(|w| w.confidence).unwrap_or_else(|| {
                    if direct {
                        1.
                    } else {
                        a.sightings()
                            .filter(|o| visible(o) && same_label(&o.label, &c.proposition))
                            .filter_map(|o| o.confidence)
                            .map(f64::from)
                            .max_by(f64::total_cmp)
                            .unwrap_or(0.8)
                    }
                });
                let evidence = match witness.map(|w| w.method) {
                    Some(ObservationMethod::Editor) => "editor_trim",
                    Some(ObservationMethod::LocalVision) => "local_vision",
                    _ if direct => "editor_sighting",
                    _ => "detector_sighting",
                };
                let score = confidence * 5.
                    + framing
                    + emotion * emotional_weight
                    + base_score
                    + if preferred { 6. } else { 0. }
                    + if a.is_photo() { 0. } else { 3. }
                    + if p.preferred_roles.contains(&role(n)) {
                        0.45 * framing
                    } else {
                        0.
                    };
                let row = Candidate {
                    atom: a.atom_id.clone(),
                    scene_key: witness.and_then(|w| w.scene_key.as_deref()).map(|s|
                        s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()),
                    source: a.source_id.clone(),
                    source_in_us: lo,
                    source_out_us: hi,
                    offset_ms: saved_ms,
                    kind: a.kind.clone(),
                    picture,
                    public_clip: public_clip(&provenance),
                    digest: source.map(|s| s.sha256.to_ascii_lowercase()).unwrap_or_default(),
                    provenance,
                    evidence: evidence.into(),
                    confidence,
                    issues,
                    measured_audio_ms: audio.measured_ms,
                    speech_ms: audio.speech_ms,
                    transcript: audio.transcript,
                    performance,
                    framing,
                    emotion,
                    score,
                    index: idx,
                    cause_confirmed: witness.is_some_and(|w| {
                        w.method == ObservationMethod::Editor && w.cause_confirmed
                    }),
                };
                if row.issues.is_empty() {
                    out.ready.push(row)
                } else {
                    out.pending.push(row)
                }
            }
        }
        for rows in [&mut out.ready, &mut out.pending] {
            rows.sort_by(|x, y| {
                y.score
                    .total_cmp(&x.score)
                    .then_with(|| x.atom.cmp(&y.atom))
                    .then_with(|| x.offset_ms.cmp(&y.offset_ms))
            });
        }
        // Do not let a highly ranked still displace moving footage for the
        // same beat. A still is a fallback only when no suitable video is in
        // the ready pool. This is the enforcement point for video-first
        // production, rather than a cosmetic score preference.
        if self.brief.footage.min_video_percent > 0
            && out
                .ready
                .iter()
                .any(|row| row.picture == Some(Picture::Footage))
        {
            let before = out.ready.len();
            out.ready.retain(|row| row.kind == "video");
            let removed = before.saturating_sub(out.ready.len());
            if removed > 0 {
                out.rejected
                    .insert("eligible_video_preferred".into(), removed);
            }
        }
        // Keep alternatives from many sources even if one clip has hundreds
        // of near-identical offsets. A lock already restricts the input atom.
        for (rows, limit, label) in [
            (&mut out.ready, 96, "beam_budget"),
            (&mut out.pending, 20, "review_budget"),
        ] {
            if rows.len() > limit {
                let mut counts = HashMap::<String, usize>::new();
                let before = rows.len();
                let rest = rows.split_off(limit / 2);
                let mut deferred = Vec::new();
                for row in rest {
                    let n = counts.entry(row.source.clone()).or_default();
                    if *n < 3 && rows.len() < limit {
                        *n += 1;
                        rows.push(row);
                    } else if deferred.len() < limit / 2 {
                        deferred.push(row);
                    }
                }
                rows.extend(deferred.into_iter().take(limit - rows.len()));
                out.rejected.insert(label.into(), before - rows.len());
            }
        }
        out
    }
}
pub(crate) fn role(n: &StoryNode) -> String {
    serde_json::to_value(n.shot_role())
        .unwrap_or_default()
        .as_str()
        .unwrap_or_default()
        .into()
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    Direct,
    Emotional,
    Contrast,
    Minimal,
}

#[derive(Clone)]
pub(crate) struct Path {
    pub picks: Vec<Option<usize>>,
    pub score: f64,
    pub count: usize,
    pub run: u64,
}

fn affinity(kind: Approach, row: &Candidate, n: &StoryNode, policy: ModePolicy) -> f64 {
    match kind {
        Approach::Direct => 2. * row.confidence,
        Approach::Emotional => {
            policy.emotional_timing_weight * row.emotion
                + if row.performance.is_some() { 1.5 } else { 0. }
        }
        Approach::Contrast => {
            if n.visual_strategy != VisualStrategy::Literal {
                row.framing * 1.8
            } else {
                0.
            }
        }
        Approach::Minimal => -0.7 * row.emotion.abs() + row.framing * 0.3,
    }
}

impl Candidate {
    fn same_public_clip(&self, other: &Self) -> bool {
        self.public_clip.is_some() && self.public_clip == other.public_clip
    }
    fn same_file(&self, other: &Self, v: &VaultStore) -> bool {
        v.atoms[self.index].same_source(&v.atoms[other.index])
            || self.same_public_clip(other)
            || (!self.digest.is_empty() && self.digest == other.digest)
    }
}

fn overlap(x: &Candidate, y: &Candidate, v: &VaultStore) -> bool {
    let a = &v.atoms[x.index];
    let b = &v.atoms[y.index];
    // studio-acquire represents a whole film by one atom. Separate witnessed
    // actions can use disjoint windows of that file.
    (x.index == y.index && (x.scene_key.is_none() || y.scene_key.is_none()))
        || (x.scene_key.is_some() && x.scene_key == y.scene_key)
        // A single matching thumbnail can also be a new reaction in a locked-off camera.
        || ((x.scene_key.is_none() || y.scene_key.is_none())
            && a.phash.len() >= 12
            && a.phash.eq_ignore_ascii_case(&b.phash)
            && !a.phash.bytes().all(|c| c == b'0')
            && !a.phash.bytes().all(|c| c == b'f' || c == b'F'))
        || (x.same_file(y, v)
            && (a.is_photo()
                || b.is_photo()
                || ((x.public_clip.is_some() || y.public_clip.is_some())
                    && (x.source_in_us == y.source_out_us || y.source_in_us == x.source_out_us))
                || (x.source_in_us < y.source_out_us && y.source_in_us < x.source_out_us)))
}

pub(crate) fn compose(
    kind: Approach,
    nodes: &[StoryNode],
    pools: &[Pool],
    genres: &[(String, GenreProfile)],
    v: &VaultStore,
    policy: ModePolicy,
) -> Path {
    let pinned: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.pinned_atom_id.is_some())
        .filter_map(|(i, _)| pools[i].ready.first().map(|x| (i, x)))
        .collect();
    let id_map: HashMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let mut beam = vec![Path {
        picks: vec![],
        score: 0.,
        count: 0,
        run: 0,
    }];
    for (i, n) in nodes.iter().enumerate() {
        let mut next = vec![];
        let p = &genres[i].1;
        for path in &beam {
            let previous = path
                .picks
                .last()
                .and_then(|pick| pick.map(|j| &pools[i - 1].ready[j]));

            // Retain a gap as a possible branch so a scarce shot isn't stolen from a future lock.
            next.push((path, None, path.count, path.score, 0));
            let mut available = 0;
            for (choice, row) in pools[i].ready.iter().enumerate() {
                if available == policy.candidates_per_beat {
                    break;
                }
                let a = &v.atoms[row.index];
                if row.public_clip.is_some()
                    && (!(1000..=10000).contains(&n.duration_ms())
                        || !(1_000_000..=10_000_000).contains(&(row.source_out_us - row.source_in_us))
                        || (row.source_in_us == 0 && row.source_out_us >= a.end_ms.saturating_mul(1000)))
                {
                    continue;
                }
                if previous.is_some_and(|prev| (prev.public_clip.is_some() || row.public_clip.is_some())
                    && row.same_file(prev, v))
                {
                    continue;
                }
                if path
                    .picks
                    .iter()
                    .enumerate()
                    .any(|(idx, pick)| pick.is_some_and(|k| overlap(row, &pools[idx].ready[k], v)))
                {
                    continue;
                }
                if n.pinned_atom_id.is_none()
                    && pinned.iter().any(|(j, x)| *j > i && overlap(row, x, v))
                {
                    continue;
                }
                if let Some(id) = n.direction.cause_beat {
                    let Some(&j) = id_map.get(&id).filter(|&&j| j < i) else {
                        continue;
                    };
                    let Some(k) = path.picks[j] else {
                        continue;
                    };
                    let prior = &pools[j].ready[k];
                    let relation = cinecore_ir::continuity(
                        &v.atoms[prior.index],
                        prior.source_out_us,
                        a,
                        row.source_in_us,
                    );
                    if relation == cinecore_ir::Continuity::Reversed
                        || (relation != cinecore_ir::Continuity::SameEvent && !row.cause_confirmed)
                    {
                        continue;
                    }
                }
                let mut run = n.duration_ms();
                if run > p.max_source_ms {
                    continue;
                }
                let mut cost = 0.;
                if let Some(prev) = previous {
                    let b = &v.atoms[prev.index];
                    if a.same_source(b) {
                        // Film analysis can compare distinct scenes in the same film.
                        // Unknown scenes and custom profiles keep the original source limit.
                        let new_scene = genres[i].0 == "film_analysis"
                            && !a.scene_id.trim().is_empty()
                            && !b.scene_id.trim().is_empty()
                            && a.scene_id != b.scene_id
                            && row.picture == Some(Picture::Footage)
                            && prev.picture == Some(Picture::Footage);
                        if !new_scene {
                            run = run.saturating_add(path.run);
                        }
                        if run > p.max_source_ms {
                            continue;
                        }
                        if a.scene_id == b.scene_id && row.source_in_us == prev.source_out_us {
                            cost -= 0.55;
                        } else {
                            cost += 0.6;
                        }
                    }
                    if !n.is_section_start
                        && !matches!(n.shot_role(), ShotRole::Reaction | ShotRole::Dialogue)
                    {
                        if a.shot_size == b.shot_size && a.shot_size != ShotSize::Unknown {
                            cost += 0.55;
                        }
                        cost += (a.luma - b.luma).abs() as f64 * 0.7;
                        if !a.motion_direction.is_empty()
                            && !b.motion_direction.is_empty()
                            && a.motion_direction != b.motion_direction
                        {
                            cost += 0.5;
                        }
                        if matches!(kind, Approach::Minimal) {
                            cost += a.motion_energy.abs() as f64;
                        }
                    }
                }
                let score = path.score + row.score + affinity(kind, row, n, policy) - cost
                    + if n.pinned_atom_id.is_some() { 500. } else { 0. };
                available += 1;
                next.push((path, Some(choice), path.count + 1, score, run));
            }
        }
        // Expand lightweight links first. Copy the history only for surviving paths.
        next.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.total_cmp(&a.3)));
        beam = next
            .into_iter()
            .take(24)
            .map(|(parent, pick, count, score, run)| {
                let mut picks = parent.picks.clone();
                picks.push(pick);
                Path {
                    picks,
                    score,
                    count,
                    run,
                }
            })
            .collect();
    }
    beam.remove(0)
}

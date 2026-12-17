//! Measured musical phrases, per-beat ducking and onsets tied to observed actions.
//! Silence is the baseline. There is no synthetic fall-through.
use crate::model::*;
use cinecore_ir::{
    same_label, BeatTier, EditDecision, MediaAtom, Mood, ShotRole, SolvedTimeline, StoryNode,
    VaultStore,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Serialize)]
pub struct Cue {
    pub beat: usize,
    pub track: String,
    pub path: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub source_ms: u64,
    pub gain: f64,
    pub reason: String,
    pub origin: String,
    pub credit: String,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct SoundOption {
    pub path: String,
    pub kind: String,
    pub origin: String,
    pub rights: RightsStatus,
    pub score: Option<f64>,
    pub issue: Option<String>,
}
#[derive(Debug, Default, Serialize)]
pub struct Score {
    pub cues: Vec<Cue>,
    pub alternatives: Vec<SoundOption>,
    pub silence: Vec<usize>,
}

pub(crate) fn voice_issues(brief: &StudioBrief, tl: &SolvedTimeline) -> Vec<String> {
    let mut issues = vec![];
    let Some(v) = &brief.voice else {
        if !tl.voice_path.trim().is_empty() {
            issues.push("recording_provenance_missing".into());
        }
        return issues;
    };
    if tl.voice_path.trim().is_empty()
        || v.source.uri != tl.voice_path
        || v.source.origin.trim().is_empty()
        || !v.source.rights.cleared()
    {
        issues.push("recording_or_consent_unconfirmed".into());
    }
    if v.synthetic && (!v.authorized || v.speaker.trim().is_empty() || v.accent.trim().is_empty()) {
        issues.push("speaker_permission_or_profile_missing".into());
    }
    if let Err(error) = cinecore_audio::VoicePlan::resolve(tl, v.duration_ms) {
        issues.push(format!("recording_clock:{error}"));
    }
    issues
}
pub(crate) fn check_sentence(
    n: &StoryNode,
    c: &EvidenceContract,
    tl: &SolvedTimeline,
    brief: &StudioBrief,
) -> Vec<String> {
    let mut issues = vec![];
    if n.tier == BeatTier::Quote || n.narration.trim().is_empty() || n.is_breather {
        return issues;
    }
    if tl.voice_path.trim().is_empty() {
        if !c.on_screen_text {
            issues.push("missing_narrator_or_caption_direction".into());
        }
        return issues;
    }
    if !n.word_clock_current() || n.words.windows(2).any(|w| w[0].end_ms > w[1].start_ms) {
        issues.push("missing_or_stale_recorded_words".into());
    }
    if let Some(profile) = &brief.voice {
        if profile.synthetic {
            let checks: Vec<_> = profile.checks.iter().filter(|r| r.beat == n.id).collect();
            if checks.len() != 1
                || checks.first().is_none_or(|r| {
                    r.speaker != profile.speaker
                        || r.accent != profile.accent
                        || !(0.82..=1.).contains(&r.identity)
                        || !same_label(&r.transcript, &n.narration)
                        || !r.pronunciation_confirmed
                        || r.start_ms != n.start_ms
                        || r.end_ms != n.end_ms
                })
            {
                issues.push("speaker_region_words_or_pronunciation_unverified".into());
            }
        }
    }
    issues
}

fn target(n: &StoryNode) -> f64 {
    if n.important_audio() {
        return 0.14;
    }
    match n.mood {
        Mood::Action => 0.85,
        Mood::Tense => 0.64,
        Mood::Funny | Mood::Upbeat => 0.68,
        Mood::Neutral => 0.38,
        Mood::Warm | Mood::Nostalgic => 0.30,
        Mood::Curious => 0.46,
        Mood::Reflective | Mood::Sad => 0.19,
    }
}

fn want_silence(n: &StoryNode, c: &EvidenceContract) -> bool {
    c.silence || n.is_breather || n.shot_role() == ShotRole::Pause || n.comedy_silence_ms > 0
}

fn source_issue(s: &Source) -> Option<String> {
    if s.uri.trim().is_empty() || s.origin.trim().is_empty() {
        Some("missing_provenance".into())
    } else if !s.rights.cleared() {
        Some("rights_pending_or_denied".into())
    } else {
        None
    }
}
fn energy(track: &Music, lo: u64, hi: u64) -> f64 {
    let m = &track.map;
    let mut integrated = 0.;
    let mut t = lo;
    while t < hi {
        let i = t / m.energy_step_ms;
        let end = hi.min((i + 1).saturating_mul(m.energy_step_ms));
        integrated += m.energy_curve[i as usize] as f64 * (end - t) as f64;
        t = end;
    }
    integrated / hi.saturating_sub(lo).max(1) as f64
}

#[derive(Debug, Clone, Copy)]
struct Passage {
    first: usize,
    end: usize, // exclusive
    at: u64,
    until: u64,
}

fn music_fit(
    t: &Music,
    tl: &SolvedTimeline,
    contracts: &BTreeMap<usize, &EvidenceContract>,
    edits: &[EditDecision],
    span: Passage,
    offset: u64,
) -> Result<f64, &'static str> {
    let m = &t.map;
    let mut weighted = 0.;
    let mut weight = 0.;
    let mut useful = 0u64;
    for (sn, edit) in tl.nodes[span.first..span.end]
        .iter()
        .zip(&edits[span.first..span.end])
    {
        let n = &sn.node;
        let Some(&c) = contracts.get(&n.id) else {
            continue;
        };
        if sn.chosen_atom_id.is_none() || want_silence(n, c) {
            continue;
        }
        if !t.instrumental && (!tl.voice_path.is_empty() || n.tier == BeatTier::Quote) {
            return Err("vocals_mask_dialogue");
        }
        let start = offset + n.start_ms.saturating_sub(span.at);
        let end = offset + n.end_ms.saturating_sub(span.at);
        if start >= end
            || end > m.duration_ms
            || end.div_ceil(m.energy_step_ms) > m.energy_curve.len() as u64
        {
            return Err("unmeasured_short_or_changed_track");
        }
        let action = offset + edit.action_ms.unwrap_or(n.start_ms).saturating_sub(span.at);
        let rhythmic = m.downbeats_ms.iter().any(|d| d.abs_diff(action) <= 90)
            || m.phrases_ms.iter().any(|d| d.abs_diff(action) <= 180);
        if let Some(drop) = m.drop_ms.filter(|&d| start <= d && d < end) {
            if n.important_audio()
                || (!n.words.is_empty()
                    && (edit.action_ms.is_none() || action.abs_diff(drop) > 350))
            {
                return Err("drop_over_protected_line");
            }
        }
        let blocked = m
            .hard_stops
            .iter()
            .map(|gap| gap.end_ms.min(end).saturating_sub(gap.start_ms.max(start)))
            .sum::<u64>();
        let e = energy(t, start, end);
        if (e < 0.01 || blocked == end - start) && n.shot_role() == ShotRole::Action {
            return Err("silent_at_action");
        }
        let directed = c.music_moods.iter().any(|s| same_label(s, &m.mood));
        if !c.music_moods.is_empty() && !directed {
            return Err("outside_approved_moods");
        }
        let related = directed
            || serde_json::to_value(n.mood)
                .ok()
                .and_then(|v| v.as_str().map(|s| same_label(s, &m.mood)))
                .unwrap_or(false);
        let fit = 0.66 - (e - target(n)).abs()
            + if related { 0.25 } else { 0. }
            + if rhythmic { 0.09 } else { 0. }
            - blocked as f64 / (end - start) as f64 * 0.25;
        if !n.important_audio() || e < 0.46 {
            useful += end - start - blocked;
        }
        let w = n.duration_ms() as f64 * if n.important_audio() { 1.6 } else { 1. };
        weight += w;
        weighted += w * fit;
    }
    if weight == 0. || useful == 0 {
        return Err("silence_requested");
    }
    let average = weighted / weight;
    if average < 0.34 {
        return Err("silence_fits_better");
    }
    Ok(average)
}

#[derive(Clone, Copy)]
struct MusicSlice<'a> {
    track: &'a Music,
    at: u64,
    source: u64,
}

/// Permit a new cue at an agent-approved boundary or after deliberate silence.
/// Never loop a shorter recording to conceal an inadequate source range.
fn arrange<'a>(
    brief: &'a StudioBrief,
    tl: &SolvedTimeline,
    contracts: &BTreeMap<usize, &EvidenceContract>,
    genres: &[(String, GenreProfile)],
    edits: &[EditDecision],
    lock: &str,
    out: &mut Score,
) -> Vec<Option<MusicSlice<'a>>> {
    let mut result = vec![None; tl.nodes.len()];
    if brief.no_music || tl.nodes.is_empty() {
        return result;
    }
    let mut starts = vec![0];
    if lock.is_empty() {
        for i in 1..tl.nodes.len() {
            let prior = &tl.nodes[i - 1].node;
            let silent = contracts
                .get(&prior.id)
                .is_some_and(|c| want_silence(prior, c));
            let now = &tl.nodes[i].node;
            let resumes = contracts
                .get(&now.id)
                .is_some_and(|c| !want_silence(now, c));
            if genres[i - 1].0 != genres[i].0
                || (silent && resumes)
                || brief.changes.iter().any(|ch| {
                    ch.beat == Some(now.id)
                        || (ch.chapter.is_some()
                            && ch.chapter == now.section_number
                            && now.section_number != prior.section_number)
                })
            {
                starts.push(i);
            }
        }
    }
    starts.push(tl.nodes.len());
    let mut consumed = BTreeMap::<&str, u64>::new();
    let mut last = None;
    let mut reasons = vec![None; brief.music.len()];
    let mut scores = vec![None; brief.music.len()];
    let invalid: Vec<_> = brief
        .music
        .iter()
        .map(|t| {
            let m = &t.map;
            source_issue(&t.source)
                .or_else(|| {
                    (!lock.is_empty() && lock != t.source.uri)
                        .then(|| "different_director_lock".into())
                })
                .or_else(|| {
                    (m.path != t.source.uri
                        || m.validate().is_err()
                        || m.energy_step_ms == 0
                        || !(-60.0..=-4.0).contains(&t.measured_lufs)
                        || !(-45.0..=0.).contains(&t.peak_db))
                    .then(|| "unmeasured_short_or_changed_track".into())
                })
        })
        .collect();
    for pair in starts.windows(2) {
        let first = pair[0];
        let end = pair[1];
        let span = Passage {
            first,
            end,
            at: tl.nodes[first].node.start_ms,
            until: tl.nodes[end - 1].node.end_ms,
        };
        let len = span.until.saturating_sub(span.at);
        if len == 0 || genres[first].1.music_gain <= 0. {
            continue;
        }
        let mut candidates = Vec::new();
        for (index, t) in brief.music.iter().enumerate() {
            if invalid[index].is_some() {
                continue;
            }
            let m = &t.map;
            let min = consumed
                .get(t.source.uri.as_str())
                .copied()
                .unwrap_or_default();
            let mut offsets = vec![span.at];
            if lock.is_empty() {
                offsets.push(0);
                offsets.extend(m.phrases_ms.iter().copied().filter(|x| *x >= min).take(48));
                offsets.extend(
                    m.energy_phases
                        .iter()
                        .map(|s| s.start_ms)
                        .filter(|x| *x >= min)
                        .take(16),
                );
            }
            offsets.sort_unstable();
            offsets.dedup();
            for source in offsets {
                if source < min
                    || source.checked_add(len).is_none_or(|e| {
                        e > m.duration_ms
                            || e.div_ceil(m.energy_step_ms) > m.energy_curve.len() as u64
                    })
                {
                    reasons[index].get_or_insert("unmeasured_short_or_changed_track");
                    continue;
                }
                match music_fit(t, tl, contracts, edits, span, source) {
                    Ok(mut fit) => {
                        // Keep continuous score unless another approved phrase fits substantially better.
                        if last == Some((index, source)) {
                            fit += 0.12;
                        }
                        if source == span.at {
                            fit += 0.03;
                        }
                        let best = scores[index].get_or_insert(fit);
                        *best = fit.max(*best);
                        candidates.push((fit, index, source));
                    }
                    Err(reason) => {
                        reasons[index] = Some(reason);
                    }
                }
            }
        }
        candidates.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| {
                    brief.music[a.1]
                        .source
                        .uri
                        .cmp(&brief.music[b.1].source.uri)
                })
                .then_with(|| a.2.cmp(&b.2))
        });
        if let Some(&(_, index, source)) = candidates.first() {
            let track = &brief.music[index];
            result[first..end].fill(Some(MusicSlice {
                track,
                at: span.at,
                source,
            }));
            consumed.insert(&track.source.uri, source + len);
            last = Some((index, source + len));
        }
    }
    for (i, m) in brief.music.iter().enumerate() {
        out.alternatives.push(SoundOption {
            path: m.source.uri.clone(),
            kind: "music".into(),
            origin: m.source.origin.clone(),
            rights: m.source.rights.status.clone(),
            score: scores[i],
            issue: invalid[i].clone().or_else(|| {
                scores[i]
                    .is_none()
                    .then(|| reasons[i].unwrap_or("silence_requested").to_owned())
            }),
        });
    }
    result
}

pub fn design(
    brief: &StudioBrief,
    tl: &SolvedTimeline,
    v: &VaultStore,
    genres: &[(String, GenreProfile)],
    edits: &[EditDecision],
    music_lock: &str,
) -> Score {
    let mut out = Score::default();
    if tl.premixed {
        return out;
    }
    let contracts: BTreeMap<_, _> = brief.beats.iter().map(|c| (c.beat, c)).collect();
    let atoms: HashMap<_, &MediaAtom> = v.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let arrangement = arrange(brief, tl, &contracts, genres, edits, music_lock, &mut out);
    if !brief.no_effects {
        for fx in &brief.effects {
            let issue = source_issue(&fx.source)
                .or_else(|| (!valid_fx(fx)).then(|| "unverified_effect".into()));
            out.alternatives.push(SoundOption {
                path: fx.source.uri.clone(),
                kind: "sfx".into(),
                origin: fx.source.origin.clone(),
                rights: fx.source.rights.status.clone(),
                score: Some(fx.confidence),
                issue,
            });
        }
    }
    let mut last_fx = None;
    for (i, ((sn, (_, p)), edit)) in tl.nodes.iter().zip(genres).zip(edits).enumerate() {
        let n = &sn.node;
        let Some(&c) = contracts.get(&n.id) else {
            continue;
        };
        let Some(id) = sn.chosen_atom_id.as_deref() else {
            continue;
        };
        if want_silence(n, c) {
            out.silence.push(n.id);
            continue;
        }
        let mut mixed = false;
        if let Some(part) = arrangement[i].filter(|_| p.music_gain > 0.) {
            let t = part.track;
            let source = part.source + n.start_ms.saturating_sub(part.at);
            let finish = source + n.duration_ms();
            let e = energy(t, source, finish);
            if !n.important_audio() || e < 0.46 {
                let normalization = 10_f64.powf((-18. - t.measured_lufs) / 20.).clamp(0.15, 1.);
                let mut gain = p.music_gain * normalization * edit.music_ceiling.unwrap_or(1.);
                if n.tier == BeatTier::Quote {
                    gain = gain.min(0.04);
                }
                if !tl.voice_path.is_empty() && !n.narration.is_empty() {
                    gain = gain.min(0.09);
                }
                // Never insert a vocal hook over a line or fill a measured hard stop.
                let mut pos = source;
                for gap in &t.map.hard_stops {
                    if gap.end_ms <= pos || gap.start_ms >= finish {
                        continue;
                    }
                    if gap.start_ms > pos {
                        out.cues.push(cue(
                            &t.source,
                            n.id,
                            "A2",
                            n.start_ms + (pos - source),
                            gap.start_ms - pos,
                            pos,
                            gain,
                            "measured musical arc",
                        ));
                        mixed = true;
                    }
                    pos = gap.end_ms.min(finish);
                }
                if pos < finish {
                    out.cues.push(cue(
                        &t.source,
                        n.id,
                        "A2",
                        n.start_ms + (pos - source),
                        finish - pos,
                        pos,
                        gain,
                        "measured musical arc",
                    ));
                    mixed = true;
                }
            }
        }
        if !mixed {
            out.silence.push(n.id);
        }
        if brief.no_effects
            || c.sound_events.is_empty()
            || n.important_audio()
            || edit.dissolve_ms != 0
            || n.tier == BeatTier::Quote
        {
            continue;
        }
        let Some(a) = atoms.get(id) else {
            continue;
        };
        if a.is_photo() {
            continue;
        }
        let Ok(play) = sn.playback(a, None) else {
            continue;
        };
        let mut options = vec![];
        for o in a
            .sightings()
            .filter(|o| o.reliable() && c.sound_events.iter().any(|e| same_label(e, &o.label)))
        {
            let Some(mark) = o.at_ms else {
                continue;
            };
            let Some(local) = (a.start_ms + mark)
                .saturating_mul(1000)
                .checked_sub(play.start_us)
            else {
                continue;
            };
            if local >= play.duration_us {
                continue;
            }
            let hit = n.start_ms + (local as f64 / 1000. / play.speed).round() as u64;
            if last_fx.is_some_and(|t: u64| hit.saturating_sub(t) < p.fx_gap_ms) {
                continue;
            }
            for effect in &brief.effects {
                if !valid_fx(effect)
                    || source_issue(&effect.source).is_some()
                    || !same_label(&effect.event, &o.label)
                {
                    continue;
                }
                if !effect.mood.is_empty()
                    && !same_label(
                        &effect.mood,
                        serde_json::to_value(n.mood)
                            .unwrap_or_default()
                            .as_str()
                            .unwrap_or_default(),
                    )
                {
                    continue;
                }
                let Some(at) = hit
                    .checked_sub(effect.onset_ms)
                    .filter(|at| *at >= n.start_ms)
                else {
                    continue;
                };
                if at.saturating_add(effect.duration_ms) > n.end_ms {
                    continue;
                }
                if last_fx.is_some_and(|t| at.saturating_sub(t) < p.fx_gap_ms) {
                    continue;
                }
                // Protect the whole tail, even if the onset lands in a breath.
                let spoken = n.words.iter().any(|w| {
                    at < n.start_ms.saturating_add(w.end_ms)
                        && at + effect.duration_ms > n.start_ms.saturating_add(w.start_ms)
                });
                if spoken && (effect.peak_db > -3.0 || effect.duration_ms > 650) {
                    continue;
                }
                let gain = if spoken { 0.065 } else { 0.16 };
                let rank = effect.confidence - effect.peak_db.abs() / 200.;
                options.push((
                    rank,
                    cue(
                        &effect.source,
                        n.id,
                        "A4",
                        at,
                        effect.duration_ms,
                        0,
                        gain,
                        &format!("{} at {}ms", o.label, hit),
                    ),
                ));
            }
        }
        options.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        if let Some((_, fx)) = options.into_iter().next() {
            if out.silence.last() == Some(&n.id) {
                out.silence.pop();
            }
            last_fx = Some(fx.start_ms + fx.duration_ms);
            out.cues.push(fx);
        }
    }
    out
}
fn valid_fx(f: &Effect) -> bool {
    (0.8..=1.).contains(&f.confidence)
        && !f.event.trim().is_empty()
        && (60..=6000).contains(&f.duration_ms)
        && f.onset_ms < f.duration_ms
        && (-40.0..=0.0).contains(&f.peak_db)
}
#[allow(clippy::too_many_arguments)]
fn cue(
    s: &Source,
    beat: usize,
    track: &str,
    start_ms: u64,
    duration_ms: u64,
    source_ms: u64,
    gain: f64,
    reason: &str,
) -> Cue {
    Cue {
        beat,
        track: track.into(),
        path: s.uri.clone(),
        start_ms,
        duration_ms,
        source_ms,
        gain,
        reason: reason.into(),
        origin: s.origin.clone(),
        credit: s.rights.attribution.clone(),
        sha256: s.sha256.clone(),
    }
}

//! Count the primary picture on the edit clock, never the file extension,
//! search result count, source duration or number of shots.
use super::{EditDecision, Picture, Score, SolvedTimeline, Status, StudioBrief, StudioDecision};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Default, Debug, Serialize)]
pub struct MediaMixReport {
    pub min_video_percent: u8,
    pub timeline_ms: u64,
    pub video_ms: u64,
    pub photo_ms: u64,
    pub graphic_ms: u64,
    pub unclassified_ms: u64,
    pub unresolved_ms: u64,
    pub selected_video_beats: usize,
    pub selected_photo_beats: usize,
    pub selected_graphic_beats: usize,
    pub distinct_video_origins: usize,
    pub still_reviews_needed: usize,
    pub video_percent: f64,
    pub video_shortfall_ms: u64,
}

pub(super) fn assess(
    brief: &StudioBrief,
    decisions: &mut [StudioDecision],
    global: &mut Vec<String>,
) -> MediaMixReport {
    let mut mix = MediaMixReport {
        min_video_percent: brief.footage.min_video_percent,
        ..Default::default()
    };
    let mut origins = BTreeSet::new();
    for row in decisions.iter_mut() {
        // Invalid clocks are separately blocked by the planner.
        let ms = row.end_ms.saturating_sub(row.start_ms);
        mix.timeline_ms += ms;
        if let Some(pick) = &row.selected {
            match pick.picture {
                Some(Picture::Footage) => {
                    mix.selected_video_beats += 1;
                    mix.video_ms += ms;
                    origins.insert(pick.provenance.clone());
                }
                Some(Picture::Photo) => {
                    mix.selected_photo_beats += 1;
                    mix.photo_ms += ms;
                    let reviewed =
                        brief
                            .beats
                            .iter()
                            .find(|b| b.beat == row.beat)
                            .is_some_and(|b| {
                                b.still_review.as_ref().is_some_and(|r| {
                                    r.atom == pick.atom
                                        && r.proposition == b.proposition
                                        && !r.query.trim().is_empty()
                                        && !r.reason.trim().is_empty()
                                        && b.queries.contains(&r.query)
                                })
                            });
                    if mix.min_video_percent > 0 && !reviewed {
                        mix.still_reviews_needed += 1;
                        row.review.push("review_still_after_video_search".into());
                    }
                }
                Some(Picture::Graphic) => {
                    mix.selected_graphic_beats += 1;
                    mix.graphic_ms += ms;
                }
                None => mix.unclassified_ms += ms,
            }
        } else if row.graphic.is_some() {
            mix.selected_graphic_beats += 1;
            mix.graphic_ms += ms;
        } else {
            mix.unresolved_ms += ms;
        }
    }
    mix.distinct_video_origins = origins.len();
    mix.video_percent = 100. * mix.video_ms as f64 / mix.timeline_ms.max(1) as f64;
    let target = (mix.timeline_ms * u64::from(mix.min_video_percent)).div_ceil(100);
    mix.video_shortfall_ms = target.saturating_sub(mix.video_ms);
    if mix.video_shortfall_ms > 0 {
        global.push(format!(
            "footage_below_target:need_{}_more_ms_of_{}",
            mix.video_shortfall_ms, mix.timeline_ms
        ));
    }
    mix
}

/// The clock owns the boundaries. A shot spanning 00:59–01:02 contributes to both minutes.
#[derive(Debug, Serialize)]
pub struct Minute {
    pub minute: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub beats: Vec<usize>,
    pub video_ms: u64,
    pub video_shortfall_ms: u64,
    pub distinct_video_origins: usize,
    pub unkeyed_beats: Vec<usize>,
    pub unresolved_ms: u64,
    pub cut: String,
    pub status: Status,
    pub review_issue: Option<&'static str>,
}

pub(super) fn minutes(
    brief: &StudioBrief,
    rows: &mut [StudioDecision],
    timeline: &SolvedTimeline,
    edits: &[EditDecision],
    score: &Score,
) -> anyhow::Result<Vec<Minute>> {
    let duration = rows.iter().map(|r| r.end_ms).max().unwrap_or_default();
    let mut turns = BTreeSet::new();
    let mut minutes = vec![];
    for start in (0..duration).step_by(60_000) {
        let end = (start + 60_000).min(duration);
        let number = minutes.len() + 1;
        let mut beats = vec![];
        let mut video_ms = 0;
        let mut unresolved_ms = 0;
        let mut origins = BTreeSet::new();
        let mut unkeyed_beats = vec![];
        let mut status = Status::Pass;
        let mut pictures = vec![];
        for (i, row) in rows.iter().enumerate() {
            let ms = row.end_ms.min(end).saturating_sub(row.start_ms.max(start));
            if ms == 0 {
                continue;
            }
            beats.push(row.beat);
            status = status.max(row.status);
            if let Some(pick) = &row.selected {
                if pick.picture == Some(Picture::Footage) {
                    video_ms += ms;
                    origins.insert(&pick.provenance);
                    if pick.scene_key.is_none() {
                        unkeyed_beats.push(row.beat);
                    }
                }
            } else if row.graphic.is_none() {
                unresolved_ms += ms;
            }
            let source = row
                .selected
                .as_ref()
                .and_then(|p| brief.sources.get(&p.source));
            let node = &timeline.nodes[i];
            pictures.push((
                &node.node,
                &node.speed_profile,
                &row.proposition,
                &row.selected,
                &row.graphic,
                source.map(|s| &s.sha256),
                edits.get(i),
            ));
        }
        let cues: Vec<_> = score
            .cues
            .iter()
            .filter(|cue| {
                cue.start_ms < end && cue.start_ms.saturating_add(cue.duration_ms) > start
            })
            .collect();
        let cut = super::fingerprint(&(
            &brief.project_id,
            &brief.intent,
            start,
            end,
            pictures,
            cues,
            timeline.premixed,
            &timeline.voice_path,
            brief.voice.as_ref().map(|v| &v.source.sha256),
        ))?;
        let target = ((end - start) * u64::from(brief.footage.min_video_percent)).div_ceil(100);
        let video_shortfall_ms = target.saturating_sub(video_ms);
        // Even a film above the overall target can have a static minute.
        // Reopen only its stills/cards if filling the gaps cannot fix it.
        let distinct_video_origins = origins.len();
        if video_shortfall_ms > unresolved_ms {
            for row in rows.iter_mut().filter(|r| r.start_ms < end && r.end_ms > start) {
                if row.graphic.is_some() || row.selected.as_ref().is_some_and(|p|
                    matches!(p.picture, Some(Picture::Photo | Picture::Graphic)))
                {
                    let reason = "find_footage_to_replace_static_picture";
                    if !row.review.iter().any(|s| s == reason) {
                        row.review.push(reason.into());
                    }
                    row.status = row.status.max(Status::Review);
                    row.next_step = super::recommendation(row);
                }
            }
        }
        let review_issue = if video_shortfall_ms > 0 {
            status = Status::Block;
            Some("minute_footage_below_target")
        } else if duration < 60_000 || status != Status::Pass {
            None
        } else {
            match brief.minute_reviews.get(&number) {
                None => Some("watch_minute"),
                Some(r) if r.cut != cut => Some("cut_changed"),
                Some(r) if !beats.contains(&r.anchor_beat) => Some("anchor_outside_minute"),
                Some(r)
                    if [&r.turn, &r.sound, &r.bridge]
                        .iter()
                        .any(|v| v.trim().is_empty()) =>
                {
                    Some("incomplete_review")
                }
                Some(r)
                    if !turns.insert(
                        r.turn
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_lowercase(),
                    ) =>
                {
                    Some("repeated_turn")
                }
                Some(_) => None,
            }
        };
        if review_issue.is_some() && status != Status::Block {
            status = Status::Review;
        }
        minutes.push(Minute {
            minute: number,
            start_ms: start,
            end_ms: end,
            beats,
            video_ms,
            video_shortfall_ms,
            distinct_video_origins,
            unkeyed_beats,
            unresolved_ms,
            cut,
            status,
            review_issue,
        });
    }
    Ok(minutes)
}

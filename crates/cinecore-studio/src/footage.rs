//! Count the primary picture on the edit clock, never the file extension,
//! search result count, source duration or number of shots.
use super::{Picture, StudioBrief, StudioDecision};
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
        // Fix gaps first. If even filling every gap would miss the target,
        // return stills and full-frame cards to the sourcing queue too.
        if mix.video_shortfall_ms > mix.unresolved_ms {
            for row in decisions {
                if row.graphic.is_some()
                    || row
                        .selected
                        .as_ref()
                        .is_some_and(|c| c.picture == Some(Picture::Photo))
                {
                    row.review
                        .push("find_footage_to_replace_static_picture".into());
                }
            }
        }
    }
    mix
}

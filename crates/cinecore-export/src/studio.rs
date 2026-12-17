//! The sole path from approved Studio metadata to materialized project files.
use super::*;
use anyhow::{ensure, Context};
use cinecore_gfx::batch::{attach_captions, render_scenes, Scene};
use cinecore_studio::{write_new, Release};
use std::collections::BTreeMap;

/// Check original file durations before rendering graphics or registering a draft.
fn preflight(r: &Release, tl: &SolvedTimeline) -> Result<()> {
    let report = r.report();
    if let Some(voice) = &r.brief().voice {
        let info = probe_media(Path::new(&tl.voice_path))?;
        ensure!(
            info.has_audio && info.duration_ms.abs_diff(voice.duration_ms) <= 50,
            "Recording differs from reviewed clock"
        );
        recording_plan(tl)?;
    }
    let mut files = BTreeMap::new();
    for (sn, d) in tl.nodes.iter().zip(&report.decisions) {
        let Some(c) = &d.selected else {
            continue;
        };
        let src = &r.brief().sources[&c.source];
        if !files.contains_key(&src.uri) {
            let info = probe_media(Path::new(&r.resolve(&src.uri)?))?;
            files.insert(src.uri.clone(), info);
        }
        let info = &files[&src.uri];
        ensure!(
            info.width > 0 && info.height > 0,
            "Missing picture at beat {}",
            d.beat
        );
        if sn.node.tier == BeatTier::Quote {
            ensure!(info.has_audio, "Missing dialogue stream at beat {}", d.beat);
        }
        if c.kind == "video" {
            let end_us = info.duration_ms.saturating_mul(1000);
            let origin = r.source_origin_ms(c)?;
            ensure!(
                c.source_out_us <= origin.saturating_mul(1000).saturating_add(end_us),
                "Selected trim exceeds actual local file at beat {}",
                d.beat
            );
            if let Some(q) = sn.node.quote_source_ms {
                ensure!(
                    q.saturating_add(sn.node.quote_duration_ms.unwrap_or(sn.node.duration_ms()))
                        <= info.duration_ms,
                    "Quotation exceeds actual local file at beat {}",
                    d.beat
                );
            }
            ensure!(
                info.duration_ms > 0,
                "Unknown source duration at beat {}",
                d.beat
            );
        }
    }
    for cue in &report.score.cues {
        if !files.contains_key(&cue.path) {
            let info = probe_media(Path::new(&r.resolve(&cue.path)?))?;
            files.insert(cue.path.clone(), info);
        }
        let info = &files[&cue.path];
        ensure!(
            info.has_audio && info.duration_ms >= cue.source_ms + cue.duration_ms,
            "Invalid approved cue at beat {}",
            cue.beat
        );
    }
    Ok(())
}

/// Default output is an isolated draft library. Registration requires an explicit request.
pub fn export(
    r: &Release,
    out: &Path,
    drafts_root: Option<&Path>,
    register: bool,
) -> Result<CapCutExportResult> {
    let tl = r.timeline()?;
    ensure!(!out.exists(), "Use a fresh Studio output directory");
    preflight(r, &tl)?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(out)?;
    let mut scenes: Vec<Scene> = r
        .report()
        .decisions
        .iter()
        .filter_map(|d| d.graphic.clone())
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()?;
    let mut gp = MotionGfxPlan {
        project_name: tl.project_name.clone(),
        punch_ins: vec![],
        kinetic_callouts: vec![],
        split_screens: vec![],
        newspaper_cards: vec![],
        html_overlays: vec![],
        stats: cinecore_gfx::GfxStats {
            total_punch_ins: 0,
            total_kinetic_callouts: 0,
            total_split_screens: 0,
            total_newspaper_cards: 0,
            visual_interrupts_per_min: 0.,
        },
    };
    let limit = scenes.len();
    if limit > 0 {
        render_scenes(&mut scenes, &tl, &mut gp, &out.join("cards"), limit)?;
    }
    // A cited card replaces the missing shot on V1. Do not place another copy over V5.
    let cards: BTreeMap<_, _> = gp
        .html_overlays
        .drain(..)
        .map(|x| (x.beat_id, x.rendered_path))
        .collect();
    let vault = r.vault(&cards)?;
    let captions: HashSet<_> = r
        .brief()
        .beats
        .iter()
        .filter(|c| c.on_screen_text)
        .map(|c| c.beat)
        .collect();
    attach_captions(&tl, &mut gp, &[]);
    gp.kinetic_callouts
        .retain(|c| captions.contains(&c.beat_id) && !cards.contains_key(&c.beat_id));
    gp.recompute_stats(tl.nodes.last().context("Empty studio edit")?.node.end_ms);
    let opts = CapCutExportOptions {
        aspect_ratio: tl.aspect_ratio.clone(),
        ..Default::default()
    };
    let local = out.join("drafts");
    let root = drafts_root.or_else(|| (!register).then_some(local.as_path()));
    let mut style = r.style().clone();
    style.show_lower_thirds = false;
    style.show_section_titles = false;
    let result = assemble(
        &tl,
        &vault,
        &style,
        &out.join("overlays"),
        root,
        Some(&tl.project_name),
        register,
        true,
        None,
        Some(&gp),
        &opts,
        Some(r),
    )?;
    xml_export::from_authorized_draft(
        &tl,
        &result.draft_dir,
        &out.join("timeline.xml"),
        &out.join("timeline.otio"),
    )?;
    write_new(&out.join("credits.json"), &r.report().credits)?;
    write_new(&out.join("sound.json"), &r.report().score)?;
    write_new(
        &out.join("release.json"),
        &json!({"revision":r.report().revision,"project_id":r.report().project_id,
        "draft":result.draft_dir,"duration_ms":result.total_duration_ms,"registered":register,
        "status":"editable_export","media_quality_verified":false}),
    )?;
    Ok(result)
}

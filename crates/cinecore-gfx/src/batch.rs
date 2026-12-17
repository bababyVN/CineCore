//! Named scene rendering for export. User data is passed through the template escapers.
use crate::{
    complete_video, render_html_to_video, render_template_html, HtmlGfxCue, HtmlRenderOptions,
    KineticCallout, MotionGfxPlan, WordEvent,
};
use anyhow::{ensure, Context, Result};
use cinecore_ir::{SolvedTimeline, TimelineMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::Path,
};

fn default_fps() -> u32 {
    24
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub template: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// Offsets relative to this scene, never absolute film timestamps.
    #[serde(default)]
    pub word_events: Vec<WordEvent>,
}

fn overlaps(start: u64, dur: u64, s: u64, d: u64) -> bool {
    start < s.saturating_add(d) && s < start.saturating_add(dur)
}

pub fn load_scenes(file: &Path) -> Result<Vec<Scene>> {
    let raw = fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let mut scenes: Vec<Scene> = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    ensure!(!scenes.is_empty(), "Empty GFX batch");
    let base = file.parent().unwrap_or(Path::new("."));
    for scene in &mut scenes {
        for key in [
            "photo_path",
            "left_photo_path",
            "right_photo_path",
            "depth_path",
            "cutout_path",
        ] {
            if let Some(p) = scene.data[key].as_str() {
                let abs = fs::canonicalize(base.join(p))
                    .with_context(|| format!("Missing {key} in beat {}", scene.beat_id))?;
                ensure!(abs.is_file(), "Expected an image in {key}");
                scene.data[key] = json!(abs.to_string_lossy().trim_start_matches(r"\\?\"));
            }
        }
    }
    Ok(scenes)
}

pub fn automatic_scenes(tl: &SolvedTimeline, gp: &MotionGfxPlan, limit: usize) -> Vec<Scene> {
    let mut scenes = Vec::new();
    let mut prev_end = 0;
    for (idx, sn) in tl.nodes.iter().enumerate() {
        if scenes.len() >= limit {
            break;
        }
        let n = &sn.node;
        let title = if idx == 0 {
            &tl.video_title
        } else {
            &n.section_title
        };
        if (idx != 0 && !n.is_section_start)
            || title.trim().is_empty()
            || n.reserves_picture() || n.shot_role()==cinecore_ir::ShotRole::Evidence || sn.needs_refill
            || gp.punch_ins.iter().any(|c|c.beat_id==n.id)
            || n.start_ms < prev_end
            || n.duration_ms() < 1200
        {
            continue;
        }
        let dur = n.duration_ms().min(2400);
        if gp.kinetic_callouts.iter().any(|c|overlaps(n.start_ms,dur,c.start_ms,c.duration_ms))
            || gp.newspaper_cards.iter().any(|c|overlaps(n.start_ms,dur,c.start_ms,c.duration_ms))
            || gp.split_screens.iter().any(|c|overlaps(n.start_ms,dur,c.start_ms,c.duration_ms))
            || gp
            .html_overlays
            .iter()
            .any(|c| overlaps(n.start_ms, dur, c.start_ms, c.duration_ms))
        {
            continue;
        }
        scenes.push(Scene{beat_id:n.id,start_ms:n.start_ms,duration_ms:dur,
             template:"titlecard_reveal".into(),fps:24,transparent:false,word_events:Vec::new(),
             data:json!({"title":title, "kicker":format!("{}   /   {:02}",tl.watermark_label,scenes.len()+1)})});
        prev_end = n.start_ms + dur + 4000;
    }
    scenes
}

fn validate(
    scenes: &[Scene],
    tl: &SolvedTimeline,
    plan: &MotionGfxPlan,
    limit: usize,
) -> Result<()> {
    ensure!(
        scenes.len() <= limit,
        "{} GFX scenes exceed --max-render {limit}",
        scenes.len()
    );
    let total = tl.nodes.last().map_or(0, |s| s.node.end_ms);
    let mut prev = 0;
    for scene in scenes {
        let Scene {
            beat_id,
            start_ms,
            duration_ms,
            fps,
            ..
        } = *scene;
        let shot = tl
            .nodes
            .iter()
            .find(|s| s.node.id == beat_id)
            .context("Unknown GFX beat_id")?;
        ensure!(
            (8..=60).contains(&fps) && (400..=30000).contains(&duration_ms),
            "Invalid GFX frame rate or duration"
        );
        ensure!(
            start_ms >= prev
                && start_ms.saturating_add(duration_ms) <= total
                && start_ms >= shot.node.start_ms
                && start_ms < shot.node.end_ms,
            "GFX beat {beat_id} overlaps or starts outside its shot, or exceeds the timeline"
        );
        ensure!(
            !plan.html_overlays.iter().any(|c| overlaps(
                start_ms,
                duration_ms,
                c.start_ms,
                c.duration_ms
            )),
            "GFX beat {beat_id} overlaps another V5 cue"
        );
        let mut word_start = 0;
        for word in &scene.word_events {
            ensure!(
                word.start_ms >= word_start
                    && word.start_ms < word.end_ms
                    && word.end_ms <= duration_ms,
                "Word timestamps must be sorted and relative to beat {beat_id}"
            );
            word_start = word.start_ms;
        }
        prev = start_ms + duration_ms;
    }
    Ok(())
}

pub fn render_scenes(
    scenes: &mut [Scene],
    tl: &SolvedTimeline,
    plan: &mut MotionGfxPlan,
    dir: &Path,
    limit: usize,
) -> Result<()> {
    scenes.sort_by_key(|s| s.start_ms);
    validate(scenes, tl, plan, limit)?;
    fs::create_dir_all(dir)?;
    for scene in scenes {
        let html = render_template_html(&scene.template, &scene.data, scene.transparent)?;
        let mut hash = DefaultHasher::new();
        html.hash(&mut hash);
        serde_json::to_vec(scene)?.hash(&mut hash);
        std::env::var("CINECORE_FAST_GFX").ok().hash(&mut hash);
        let key = format!("scene_{:04}_{:016x}", scene.beat_id, hash.finish());
        let page = dir.join(format!("{key}.html"));
        let file = dir.join(format!(
            "{key}.{}",
            if scene.transparent { "webm" } else { "mp4" }
        ));
        let duration_s = scene.duration_ms as f64 / 1000.;
        if !complete_video(&file, duration_s, scene.fps)
            || fs::read_to_string(&page).ok().as_ref() != Some(&html)
        {
            fs::write(&page, html)?;
            render_html_to_video(
                &page,
                &file,
                &HtmlRenderOptions {
                    width: 1920,
                    height: 1080,
                    fps: scene.fps,
                    duration_s,
                    transparent: scene.transparent,
                    word_events: scene.word_events.clone(),
                },
            )
            .with_context(|| format!("GFX beat {} ({})", scene.beat_id, scene.template))?;
        }
        let resolve = |p: &Path| -> Result<String> {
            Ok(fs::canonicalize(p)?
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .into())
        };
        plan.html_overlays.push(HtmlGfxCue {
            beat_id: scene.beat_id,
            start_ms: scene.start_ms,
            duration_ms: scene.duration_ms,
            transparent: scene.transparent,
            html_path: resolve(&page)?,
            rendered_path: resolve(&file)?,
        });
    }
    Ok(())
}

/// Convert dialogue or VO to timed, editable text on T3. T3 callouts yield to captions.
pub fn caption_lines(n:&cinecore_ir::StoryNode,montage:bool)->Vec<(u64,u64,String)>{
    if n.is_breather || n.narration.trim().is_empty(){return vec![];}
    let start=if montage {n.start_ms.saturating_sub(n.j_cut_ms)}else{n.start_ms};
    if !n.word_clock_current() || montage || n.tier==cinecore_ir::BeatTier::Quote{
        let line=n.requested_line().unwrap_or(n.narration.trim());
        return vec![(start,n.end_ms,line.into())];
    }
    let mut lines=Vec::new();
    let mut first=0;
    let tokens:Vec<_>=n.narration.split_whitespace().collect();
    if tokens.len()!=n.words.len() || !tokens.iter().zip(&n.words).all(|(a,b)|cinecore_ir::same_label(a,&b.word)){
        return vec![(n.start_ms+n.words[0].start_ms,n.start_ms+n.words.last().unwrap().end_ms,n.narration.trim().into())];
    }
    let mut chars=0;
    for (i,w) in n.words.iter().enumerate(){
        chars+=tokens[i].chars().count()+1;
        if let Some(next)=n.words.get(i+1){
            let pause=next.start_ms.saturating_sub(w.end_ms);
            let dur=w.end_ms.saturating_sub(n.words[first].start_ms);
            let phrase=tokens[i].ends_with(['.','?','!',',','。','！','？','，']);
            if pause<400 && (dur<850 || (!phrase && dur<3000 && chars+tokens[i+1].chars().count()<=55)){continue;}
        }
        let stop=n.words.get(i+1).map_or(n.duration_ms(),|next|next.start_ms);
        let end=w.end_ms.saturating_add(100).min(stop);
        if end>n.words[first].start_ms{
            lines.push((n.start_ms+n.words[first].start_ms,n.start_ms+end,tokens[first..=i].join(" ")));
        }
        first=i+1;
        chars=0;
    }
    lines
}

pub fn attach_captions(tl: &SolvedTimeline, plan: &mut MotionGfxPlan, scenes: &[Scene]) {
    let mut captions: Vec<KineticCallout> = Vec::new();
    for sn in &tl.nodes {
        let n = &sn.node;
        for (start,end,text) in caption_lines(n,tl.timeline_mode==TimelineMode::DialogueMontage) {
        if scenes.iter().any(|s| {
            matches!(
                s.template.to_ascii_lowercase().as_str(),
                "caption_skin" | "karaoke"
            ) && overlaps(s.start_ms, s.duration_ms, start, end - start)
        }) {
            continue;
        }
        if let Some(prev) = captions.last_mut() {
            if prev.text == text && prev.start_ms + prev.duration_ms == start {
                prev.duration_ms = end - prev.start_ms;
                continue;
            }
            prev.duration_ms = prev.duration_ms.min(start.saturating_sub(prev.start_ms));
        }
        captions.push(KineticCallout {
            beat_id: n.id,
            start_ms: start,
            duration_ms: end - start,
            text,
            style: "caption".into(),
            color_rgb: [1., 1., 1.],
            font_size: 6.4,
            pos_x: 0.,
            pos_y: -0.79,
        });
        }
    }
    plan.kinetic_callouts.retain(|c| {
        !captions
            .iter()
            .any(|a| overlaps(a.start_ms, a.duration_ms, c.start_ms, c.duration_ms))
    });
    plan.kinetic_callouts
        .extend(captions.into_iter().filter(|c| c.duration_ms > 0));
    plan.kinetic_callouts.sort_by_key(|c| c.start_ms);
}

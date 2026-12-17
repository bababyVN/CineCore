use anyhow::{Context, Result};
use cinecore_gfx::MotionGfxPlan;
use cinecore_ir::{SolvedTimeline, VaultStore};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const FPS: u64 = 30;

fn ms_to_frames(ms: u64) -> u64 {
    (ms.saturating_mul(FPS) + 500) / 1000
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn path_to_file_url(path: &str) -> String {
    let norm = path.replace('\\', "/");
    let encoded = norm.replace(' ', "%20").replace('#', "%23");
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn resolve_dimensions(aspect: &str) -> (u32, u32) {
    if aspect.trim() == "9:16" {
        (1080, 1920)
    } else {
        (1920, 1080)
    }
}

/// Use absolute endpoints for every lane. Rounding each shot duration
/// independently can move the last cut by seconds on a long program.
#[derive(Clone, Debug)]
struct Item {
    name: String,
    path: String,
    start: u64,
    end: u64,
    src: u64,
    src_len: u64,
    file_len: u64,
    rate: f64,
    gain: f64,
    photo: bool,
}
struct Track {
    name: String,
    audio: bool,
    events: Vec<Item>,
}
struct Edit {
    total: u64,
    width: u32,
    height: u32,
    tracks: Vec<Track>,
}

fn frames(us: u64) -> u64 {
    (us.saturating_mul(FPS) + 500_000) / 1_000_000
}

impl Edit {
    fn add(&mut self, name: &str, audio: bool, mut items: Vec<Item>) {
        items.sort_by_key(|s| s.start);
        // OTIO is sequential inside one track. Simultaneous effects need
        // separate tracks, otherwise the later sound would slide right.
        let mut lanes: Vec<Track> = Vec::new();
        for mut it in items {
            it.end = it.end.min(self.total);
            if it.start >= it.end || (audio && it.gain <= 0.0) {
                continue;
            }
            if let Some(lane) = lanes
                .iter_mut()
                .find(|t| t.events.last().is_none_or(|e| e.end <= it.start))
            {
                lane.events.push(it);
            } else {
                let title = if lanes.is_empty() {
                    name.into()
                } else {
                    format!("{name}_{}", lanes.len() + 1)
                };
                lanes.push(Track {
                    name: title,
                    audio,
                    events: vec![it],
                });
            }
        }
        self.tracks.extend(lanes);
    }

    fn from_draft(draft: &Path) -> Result<Self> {
        let d: Value = serde_json::from_slice(&fs::read(draft.join("draft_content.json"))?)?;
        let mut edit = Self {
            total: frames(d["duration"].as_u64().context("Draft duration")?),
            width: d["canvas_config"]["width"].as_u64().unwrap_or(1920) as u32,
            height: d["canvas_config"]["height"].as_u64().unwrap_or(1080) as u32,
            tracks: Vec::new(),
        };
        let mut media = HashMap::new();
        for k in ["videos", "audios"] {
            for m in d["materials"][k].as_array().context("Draft media")? {
                media.insert(m["id"].as_str().context("Missing media ID")?, m);
            }
        }
        let mut dialogue = vec![];
        for track in d["tracks"].as_array().context("Draft tracks")? {
            let name = track["name"].as_str().context("Missing track name")?;
            let lane = name.split('_').next().unwrap_or_default();
            let audio = track["type"] == "audio";
            // Omit CapCut-only grain, vignette and branding. An editor without
            // their blend mode can replace the whole picture with a solid layer.
            if !audio && !matches!(lane, "V1" | "V5" | "V6") {
                continue;
            }
            let mut items = Vec::new();
            for (index, s) in track["segments"]
                .as_array()
                .context("Track segments")?
                .iter()
                .enumerate()
            {
                if s["visible"] == false {
                    continue;
                }
                let mat = media
                    .get(s["material_id"].as_str().context("Segment media ID")?)
                    .context("Missing draft file")?;
                let t = &s["target_timerange"];
                let r = &s["source_timerange"];
                let at = t["start"].as_u64().context("Clip start")?;
                let dur = t["duration"].as_u64().context("Clip length")?;
                let src = r["start"].as_u64().context("Source start")?;
                let len = r["duration"].as_u64().context("Source length")?;
                anyhow::ensure!(dur > 0 && len > 0, "Empty source or target interval");
                let start = frames(at);
                let end = frames(at + dur);
                let photo = mat["type"] == "photo";
                let rate = if photo { 1.0 } else { len as f64 / dur as f64 };
                let item = Item {
                    name: format!("{}_{:03}", lane, index + 1),
                    path: mat["path"].as_str().context("Missing media path")?.into(),
                    start,
                    end,
                    src: frames(src),
                    src_len: if rate == 1.0 {
                        end - start
                    } else {
                        frames(src + len).saturating_sub(frames(src)).max(1)
                    },
                    file_len: frames(mat["duration"].as_u64().unwrap_or(src + len)),
                    rate,
                    gain: s["volume"].as_f64().unwrap_or(1.0),
                    photo,
                };
                if lane == "V1" && !photo && item.gain > 0.0 && mat["has_audio"] == true {
                    dialogue.push(item.clone());
                }
                items.push(item);
            }
            edit.add(name, audio, items);
        }
        edit.add("A_Dialogue", true, dialogue);
        Ok(edit)
    }

    fn from_solve(
        tl: &SolvedTimeline,
        vault: &VaultStore,
        gfx: Option<&MotionGfxPlan>,
    ) -> Result<Self> {
        let total = ms_to_frames(tl.nodes.last().map_or(0, |sn| sn.node.end_ms));
        let (width, height) = resolve_dimensions(&tl.aspect_ratio);
        let mut edit = Self {
            total,
            width,
            height,
            tracks: Vec::new(),
        };
        let map: HashMap<_, _> = vault.atoms.iter().map(|a| (&a.atom_id, a)).collect();
        let mut v = vec![];
        let mut quotes = vec![];
        for sn in &tl.nodes {
            let aid = sn
                .chosen_atom_id
                .as_ref()
                .context("Cannot interchange an unfilled cut")?;
            let a = map.get(aid).context("Unknown take")?;
            let play = sn.playback(a, None)?;
            let start = ms_to_frames(sn.node.start_ms);
            let end = ms_to_frames(sn.node.end_ms);
            let item = Item {
                name: aid.clone(),
                path: a.uri.clone(),
                start,
                end,
                src: frames(play.start_us),
                src_len: if play.speed == 1.0 {
                    end - start
                } else {
                    frames(play.duration_us).max(1)
                },
                file_len: ms_to_frames(a.end_ms),
                rate: play.speed,
                gain: 1.0,
                photo: a.is_photo(),
            };
            if sn.node.tier == cinecore_ir::BeatTier::Quote {
                quotes.push(item.clone());
            }
            v.push(item);
        }
        edit.add("V1_MainFootage", false, v);
        let plain = |name: &str, path: &str, start: u64, end: u64, src: u64| Item {
            name: name.into(),
            path: path.into(),
            start,
            end,
            src,
            src_len: end - start,
            file_len: src + end - start,
            rate: 1.0,
            gain: 1.0,
            photo: false,
        };
        if let Some(plan) = gfx {
            let mut ovs = vec![];
            for o in &plan.html_overlays {
                if o.rendered_path.is_empty() {
                    continue;
                }
                ovs.push(plain(
                    "GFX",
                    &o.rendered_path,
                    ms_to_frames(o.start_ms),
                    ms_to_frames(o.start_ms + o.duration_ms),
                    0,
                ));
            }
            edit.add("V5_MotionGfxOverlay", false, ovs);
        }
        if !tl.voice_path.trim().is_empty() {
            let p = if Path::new(&tl.voice_path).is_file() {
                crate::recording_plan(tl)?
            } else {
                cinecore_audio::VoicePlan::resolve(
                    tl,
                    tl.nodes.last().context("No beats")?.node.end_ms,
                )?
            };
            let mut voice = vec![];
            for slice in p.slices {
                let mut clip = plain(
                    "A1_Voiceover",
                    &tl.voice_path,
                    ms_to_frames(slice.timeline_start_ms),
                    ms_to_frames(slice.timeline_start_ms + slice.duration_ms),
                    ms_to_frames(slice.source_start_ms),
                );
                clip.file_len = ms_to_frames(p.source_ms);
                voice.push(clip);
            }
            edit.add("A1_Voiceover", true, voice);
        }
        if !tl.premixed && !tl.bgm_path.trim().is_empty() {
            edit.add(
                "A2_BackgroundMusic",
                true,
                vec![plain("A2_BackgroundMusic", &tl.bgm_path, 0, total, 0)],
            );
        }
        edit.add("A_Dialogue", true, quotes);
        Ok(edit)
    }

    fn otio(&self, tl: &SolvedTimeline, path: &Path) -> Result<()> {
        ensure_parent(path)?;
        let rt =
            |f: u64| json!({"OTIO_SCHEMA":"RationalTime.1","rate":FPS as f64,"value":f as f64});
        let range = |s: u64, d: u64| json!({"OTIO_SCHEMA":"TimeRange.1","start_time":rt(s),"duration":rt(d)});
        let mut tracks = Vec::new();
        for t in &self.tracks {
            let mut children = vec![];
            let mut cursor = 0;
            for c in &t.events {
                if cursor < c.start {
                    children.push(
                        json!({"OTIO_SCHEMA":"Gap.1","source_range":range(0,c.start-cursor)}),
                    );
                }
                let effects: Vec<Value> = if (c.rate - 1.0).abs() > 1e-6 {
                    vec![
                        json!({"OTIO_SCHEMA":"LinearTimeWarp.1","name":"Speed","time_scalar":c.rate}),
                    ]
                } else {
                    vec![]
                };
                children.push(json!({"OTIO_SCHEMA":"Clip.1","name":c.name,
                    "source_range":range(c.src,c.end-c.start),"effects":effects,
                    "metadata":{"cinecore":{"target_in":c.start,"target_out":c.end,
                       "source_duration":c.src_len,"volume":c.gain,"still":c.photo}},
                    "media_reference":{"OTIO_SCHEMA":"ExternalReference.1","target_url":path_to_file_url(&c.path),
                        "available_range":range(0,c.file_len.max(c.src+c.src_len))}}));
                cursor = c.end;
            }
            if cursor < self.total {
                children
                    .push(json!({"OTIO_SCHEMA":"Gap.1","source_range":range(0,self.total-cursor)}));
            }
            tracks.push(json!({"OTIO_SCHEMA":"Track.1","name":t.name,
                "kind":if t.audio{"Audio"}else{"Video"},"children":children}));
        }
        let doc = json!({"OTIO_SCHEMA":"Timeline.1","name":title(tl),
            "global_start_time":rt(0),"tracks":{"OTIO_SCHEMA":"Stack.1","name":"tracks","children":tracks}});
        fs::write(path, serde_json::to_string_pretty(&doc)?)
            .with_context(|| format!("Writing {}", path.display()))
    }

    fn xml(&self, tl: &SolvedTimeline, path: &Path) -> Result<()> {
        ensure_parent(path)?;
        let mut x = String::new();
        let rate = format!("<rate><timebase>{FPS}</timebase><ntsc>FALSE</ntsc></rate>");
        writeln!(
            x,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xmeml>
<xmeml version="4"><sequence id="seq_cinecore">
<name>{}</name><duration>{}</duration>{rate}
<media>"#,
            escape_xml(title(tl)),
            self.total
        )?;
        let mut ix = 0;
        for (kind, audio) in [("video", false), ("audio", true)] {
            writeln!(x, "<{kind}>")?;
            if !audio {
                writeln!(x,"<format><samplecharacteristics>{rate}<width>{}</width><height>{}</height><pixelaspectratio>square</pixelaspectratio><fielddominance>none</fielddominance></samplecharacteristics></format>",self.width,self.height)?;
            } else {
                writeln!(x,"<format><samplecharacteristics><depth>16</depth><samplerate>48000</samplerate></samplecharacteristics></format>")?;
            }
            for t in self.tracks.iter().filter(|t| t.audio == audio) {
                writeln!(x, "<track><name>{}</name>", escape_xml(&t.name))?;
                for c in &t.events {
                    ix += 1;
                    let label = escape_xml(&c.name);
                    let uri = escape_xml(&path_to_file_url(&c.path));
                    let length = c.file_len.max(c.src + c.src_len);
                    writeln!(
                        x,
                        r#"<clipitem id="clip-{ix}"><name>{label}</name><enabled>TRUE</enabled><duration>{length}</duration>{rate}
<start>{}</start><end>{}</end><in>{}</in><out>{}</out>"#,
                        c.start,
                        c.end,
                        c.src,
                        c.src + c.src_len
                    )?;
                    if c.photo {
                        writeln!(x, "<stillframe>TRUE</stillframe>")?;
                    }
                    writeln!(
                        x,
                        r#"<file id="file-{ix}"><name>{label}</name><pathurl>{uri}</pathurl>{rate}<duration>{length}</duration><media><{kind}/></media></file>
<sourcetrack><mediatype>{kind}</mediatype><trackindex>1</trackindex></sourcetrack>"#
                    )?;
                    if (c.rate - 1.0).abs() > 1e-6 {
                        writeln!(x,"<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>{kind}</mediatype><parameter><parameterid>speed</parameterid><name>speed</name><value>{:.8}</value></parameter></effect></filter>",100.0*c.rate)?;
                    }
                    if audio && (c.gain - 1.0).abs() > 1e-6 {
                        writeln!(x,"<filter><effect><name>Audio Levels</name><effectid>audiolevels</effectid><effecttype>audiolevels</effecttype><mediatype>audio</mediatype><parameter><parameterid>level</parameterid><name>Level</name><value>{:.9}</value></parameter></effect></filter>",c.gain)?;
                    }
                    writeln!(x, "</clipitem>")?;
                }
                writeln!(x, "</track>")?;
            }
            writeln!(x, "</{kind}>")?;
        }
        writeln!(x, "</media>")?;
        for sn in &tl.nodes {
            let tag = if sn.node.is_hook {
                "HOOK"
            } else if sn.node.tier == cinecore_ir::BeatTier::Hero {
                "HERO"
            } else {
                ""
            };
            if !tag.is_empty() || !sn.node.lower_third_label.is_empty() {
                writeln!(
                    x,
                    "<marker><name>Beat {} {tag}</name><in>{}</in><out>-1</out></marker>",
                    sn.node.id,
                    ms_to_frames(sn.node.start_ms)
                )?;
            }
        }
        writeln!(x, "</sequence></xmeml>")?;
        fs::write(path, x).with_context(|| format!("Writing {}", path.display()))
    }
}

fn title(tl: &SolvedTimeline) -> &str {
    if tl.video_title.trim().is_empty() {
        &tl.project_name
    } else {
        &tl.video_title
    }
}
fn ensure_parent(p: &Path) -> Result<()> {
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

/// Both interchange formats use the same media and absolute cut points as
/// the rendered review, including baked graphics and audio overrides.
pub fn export_interchange_from_draft(
    tl: &SolvedTimeline,
    draft: &Path,
    xml: &Path,
    otio: &Path,
) -> Result<()> {
    anyhow::ensure!(tl.studio.is_none(), "Studio interchange must use studio-export");
    from_authorized_draft(tl,draft,xml,otio)
}

pub(super) fn from_authorized_draft(tl:&SolvedTimeline,draft:&Path,xml:&Path,otio:&Path)->Result<()> {
    let edit = Edit::from_draft(draft)?;
    edit.xml(tl, xml)?;
    edit.otio(tl, otio)
}

pub fn export_fcp7_xml(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    gfx_plan: Option<&MotionGfxPlan>,
    out_xml: &Path,
) -> Result<()> {
    anyhow::ensure!(tl.studio.is_none(), "Studio interchange must use studio-export");
    Edit::from_solve(tl, vault, gfx_plan)?.xml(tl, out_xml)
}

pub fn export_otio_json(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    gfx_plan: Option<&MotionGfxPlan>,
    out_otio: &Path,
) -> Result<()> {
    anyhow::ensure!(tl.studio.is_none(), "Studio interchange must use studio-export");
    Edit::from_solve(tl, vault, gfx_plan)?.otio(tl, out_otio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{MediaAtom, SolvedNode, StoryNode};

    #[test]
    fn fcp7_xml_and_otio_export_valid_tracks_and_clips() {
        let dir = std::env::temp_dir().join("cinecore_xml_otio_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let tl = SolvedTimeline {
            project_name: "Demo & Test".into(),
            voice_path: "C:\\tmp\\voice.wav".into(),
            nodes: vec![SolvedNode {
                node: StoryNode {
                    id: 1,
                    start_ms: 0,
                    end_ms: 3000,
                    is_hook: true,
                    ..Default::default()
                },
                chosen_atom_id: Some("a1".into()),
                best_in_offset_ms: 500,
                ..Default::default()
            }],
            ..Default::default()
        };
        let vault = VaultStore {
            atoms: vec![MediaAtom {
                atom_id: "a1".into(),
                kind: "video".into(),
                uri: "C:\\tmp\\clip 1.mp4".into(),
                start_ms: 1000,
                end_ms: 6000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let xml_p = dir.join("timeline.xml");
        let otio_p = dir.join("timeline.otio");
        export_fcp7_xml(&tl, &vault, None, &xml_p).unwrap();
        export_otio_json(&tl, &vault, None, &otio_p).unwrap();

        let xml_txt = fs::read_to_string(&xml_p).unwrap();
        assert!(xml_txt.contains("<xmeml version=\"4\">"));
        assert!(xml_txt.contains("<in>45</in>")); // (1000 + 500)ms * 30fps = 45
        assert!(xml_txt.contains("Demo &amp; Test"));
        let otio: Value = serde_json::from_str(&fs::read_to_string(&otio_p).unwrap()).unwrap();
        assert_eq!(otio["OTIO_SCHEMA"], "Timeline.1");
        assert_eq!(otio["tracks"]["children"].as_array().unwrap().len(), 2);
    }
}

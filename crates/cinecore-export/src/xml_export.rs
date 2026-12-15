use anyhow::{Context, Result};
use cinecore_gfx::MotionGfxPlan;
use cinecore_ir::{MediaAtom, SolvedTimeline, VaultStore};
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

/// Export a SolvedTimeline into Final Cut Pro 7 / DaVinci Resolve / Premiere Pro XMEML v4 XML.
pub fn export_fcp7_xml(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    gfx_plan: Option<&MotionGfxPlan>,
    out_xml: &Path,
) -> Result<()> {
    if let Some(p) = out_xml.parent() {
        fs::create_dir_all(p)?;
    }
    let amap: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let total_ms = tl.nodes.iter().map(|sn| sn.node.end_ms).max().unwrap_or(1000);
    let total_frames = ms_to_frames(total_ms).max(1);
    let (w, h) = resolve_dimensions(&tl.aspect_ratio);
    let seq_name = if tl.video_title.trim().is_empty() {
        &tl.project_name
    } else {
        &tl.video_title
    };

    let mut xml = String::with_capacity(16 * 1024);
    let _ = writeln!(xml, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(xml, "<!DOCTYPE xmeml>");
    let _ = writeln!(xml, r#"<xmeml version="4">"#);
    let _ = writeln!(xml, r#"  <sequence id="seq_cinecore">"#);
    let _ = writeln!(xml, "    <name>{}</name>", escape_xml(seq_name));
    let _ = writeln!(xml, "    <duration>{total_frames}</duration>");
    let _ = writeln!(xml, "    <rate><timebase>{FPS}</timebase><ntsc>FALSE</ntsc></rate>");
    let _ = writeln!(xml, "    <media>");
    let _ = writeln!(xml, "      <video>");
    let _ = writeln!(
        xml,
        "        <format><samplecharacteristics><width>{w}</width><height>{h}</height><pixelaspectratio>square</pixelaspectratio></samplecharacteristics></format>"
    );
    let _ = writeln!(xml, "        <track>");

    let mut file_ids: HashMap<String, String> = HashMap::new();
    let mut next_fid = 1usize;
    let mut emit_clip = |buf: &mut String, name: &str, path: &str, tl_in: u64, tl_out: u64, src_in: u64, src_dur: u64, idx: usize| {
        let dur = tl_out.saturating_sub(tl_in).max(1);
        let src_out = src_in.saturating_add(dur);
        let first_def = !file_ids.contains_key(path);
        let fid = file_ids
            .entry(path.to_string())
            .or_insert_with(|| {
                let id = format!("file_{next_fid}");
                next_fid += 1;
                id
            })
            .clone();
        let _ = writeln!(buf, r#"          <clipitem id="clip_{idx}">"#);
        let _ = writeln!(buf, "            <name>{}</name>", escape_xml(name));
        let _ = writeln!(buf, "            <duration>{dur}</duration>");
        let _ = writeln!(buf, "            <rate><timebase>{FPS}</timebase><ntsc>FALSE</ntsc></rate>");
        let _ = writeln!(buf, "            <start>{tl_in}</start>");
        let _ = writeln!(buf, "            <end>{tl_out}</end>");
        let _ = writeln!(buf, "            <in>{src_in}</in>");
        let _ = writeln!(buf, "            <out>{src_out}</out>");
        if first_def {
            let _ = writeln!(buf, r#"            <file id="{fid}">"#);
            let _ = writeln!(buf, "              <name>{}</name>", escape_xml(Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(name)));
            let _ = writeln!(buf, "              <pathurl>{}</pathurl>", escape_xml(&path_to_file_url(path)));
            let _ = writeln!(buf, "              <duration>{}</duration>", src_dur.max(src_out));
            let _ = writeln!(buf, "              <rate><timebase>{FPS}</timebase><ntsc>FALSE</ntsc></rate>");
            let _ = writeln!(buf, "            </file>");
        } else {
            let _ = writeln!(buf, r#"            <file id="{fid}"/>"#);
        }
        let _ = writeln!(buf, "          </clipitem>");
    };

    for (i, sn) in tl.nodes.iter().enumerate() {
        let Some(aid) = sn.chosen_atom_id.as_deref() else { continue };
        let Some(atom) = amap.get(aid).copied() else { continue };
        let tl_in = ms_to_frames(sn.node.start_ms);
        let tl_out = ms_to_frames(sn.node.end_ms).max(tl_in + 1);
        let src_in_ms = if atom.kind == "photo" { 0 } else { atom.start_ms.saturating_add(sn.best_in_offset_ms) };
        let src_dur_f = if atom.kind == "photo" {
            tl_out - tl_in
        } else {
            ms_to_frames(atom.end_ms.max(src_in_ms + sn.node.duration_ms()))
        };
        emit_clip(&mut xml, aid, &atom.uri, tl_in, tl_out, ms_to_frames(src_in_ms), src_dur_f, i + 1);
    }
    let _ = writeln!(xml, "        </track>");

    if let Some(gp) = gfx_plan {
        if !gp.html_overlays.is_empty() {
            let _ = writeln!(xml, "        <track>");
            for (j, ov) in gp.html_overlays.iter().enumerate() {
                if ov.rendered_path.is_empty() || !Path::new(&ov.rendered_path).is_file() {
                    continue;
                }
                let s = ms_to_frames(ov.start_ms);
                let d = ms_to_frames(ov.duration_ms).max(1);
                emit_clip(&mut xml, &format!("gfx_b{}", ov.beat_id), &ov.rendered_path, s, s + d, 0, d, 10_000 + j);
            }
            let _ = writeln!(xml, "        </track>");
        }
    }
    let _ = writeln!(xml, "      </video>");

    let _ = writeln!(xml, "      <audio>");
    if !tl.voice_path.trim().is_empty() {
        let _ = writeln!(xml, "        <track>");
        emit_clip(&mut xml, "A1_Voiceover", &tl.voice_path, 0, total_frames, 0, total_frames, 20_001);
        let _ = writeln!(xml, "        </track>");
    }
    if !tl.bgm_path.trim().is_empty() {
        let _ = writeln!(xml, "        <track>");
        emit_clip(&mut xml, "A2_BGM", &tl.bgm_path, 0, total_frames, 0, total_frames, 20_002);
        let _ = writeln!(xml, "        </track>");
    }
    let _ = writeln!(xml, "      </audio>");
    let _ = writeln!(xml, "    </media>");

    for sn in &tl.nodes {
        let tag = if sn.node.is_hook {
            "HOOK"
        } else if sn.node.tier == cinecore_ir::BeatTier::Hero {
            "HERO"
        } else {
            ""
        };
        if !tag.is_empty() || !sn.node.lower_third_label.is_empty() {
            let _ = writeln!(xml, "    <marker>");
            let _ = writeln!(xml, "      <name>{}</name>", escape_xml(&format!("Beat {} {tag}", sn.node.id)));
            let _ = writeln!(xml, "      <in>{}</in>", ms_to_frames(sn.node.start_ms));
            let _ = writeln!(xml, "      <out>-1</out>");
            let _ = writeln!(xml, "    </marker>");
        }
    }
    let _ = writeln!(xml, "  </sequence>");
    let _ = writeln!(xml, "</xmeml>");

    fs::write(out_xml, xml).with_context(|| format!("Failed writing {}", out_xml.display()))
}

/// Export a SolvedTimeline into pure OpenTimelineIO `.otio` JSON (`Timeline.1` schema).
pub fn export_otio_json(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    gfx_plan: Option<&MotionGfxPlan>,
    out_otio: &Path,
) -> Result<()> {
    if let Some(p) = out_otio.parent() {
        fs::create_dir_all(p)?;
    }
    let amap: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let total_ms = tl.nodes.iter().map(|sn| sn.node.end_ms).max().unwrap_or(1000);
    let rt = |frames: u64| json!({"OTIO_SCHEMA": "RationalTime.1", "rate": FPS as f64, "value": frames as f64});
    let range = |start_f: u64, dur_f: u64| {
        json!({
            "OTIO_SCHEMA": "TimeRange.1",
            "start_time": rt(start_f),
            "duration": rt(dur_f.max(1)),
        })
    };

    let mut v1_children: Vec<Value> = Vec::new();
    for sn in &tl.nodes {
        let dur_f = ms_to_frames(sn.node.duration_ms()).max(1);
        if let Some(atom) = sn.chosen_atom_id.as_deref().and_then(|id| amap.get(id).copied()) {
            let src_in_f = if atom.kind == "photo" { 0 } else { ms_to_frames(atom.start_ms.saturating_add(sn.best_in_offset_ms)) };
            v1_children.push(json!({
                "OTIO_SCHEMA": "Clip.1",
                "name": atom.atom_id,
                "source_range": range(src_in_f, dur_f),
                "media_reference": {
                    "OTIO_SCHEMA": "ExternalReference.1",
                    "target_url": path_to_file_url(&atom.uri),
                    "available_range": range(0, ms_to_frames(atom.end_ms).max(src_in_f + dur_f)),
                }
            }));
        } else {
            v1_children.push(json!({
                "OTIO_SCHEMA": "Gap.1",
                "name": format!("gap_b{}", sn.node.id),
                "source_range": range(0, dur_f),
            }));
        }
    }

    let mut tracks = vec![json!({
        "OTIO_SCHEMA": "Track.1",
        "name": "V1_MainFootage",
        "kind": "Video",
        "children": v1_children,
    })];

    if let Some(gp) = gfx_plan {
        let mut v2_children: Vec<Value> = Vec::new();
        for ov in &gp.html_overlays {
            if ov.rendered_path.is_empty() { continue; }
            let d = ms_to_frames(ov.duration_ms).max(1);
            v2_children.push(json!({
                "OTIO_SCHEMA": "Clip.1",
                "name": format!("gfx_b{}", ov.beat_id),
                "source_range": range(0, d),
                "media_reference": {
                    "OTIO_SCHEMA": "ExternalReference.1",
                    "target_url": path_to_file_url(&ov.rendered_path),
                }
            }));
        }
        if !v2_children.is_empty() {
            tracks.push(json!({"OTIO_SCHEMA": "Track.1", "name": "V2_GFX", "kind": "Video", "children": v2_children}));
        }
    }

    let tf = ms_to_frames(total_ms).max(1);
    if !tl.voice_path.trim().is_empty() {
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": "A1_Voiceover",
            "kind": "Audio",
            "children": [{
                "OTIO_SCHEMA": "Clip.1",
                "name": "Voiceover",
                "source_range": range(0, tf),
                "media_reference": {"OTIO_SCHEMA": "ExternalReference.1", "target_url": path_to_file_url(&tl.voice_path)}
            }]
        }));
    }
    if !tl.bgm_path.trim().is_empty() {
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": "A2_BGM",
            "kind": "Audio",
            "children": [{
                "OTIO_SCHEMA": "Clip.1",
                "name": "BGM",
                "source_range": range(0, tf),
                "media_reference": {"OTIO_SCHEMA": "ExternalReference.1", "target_url": path_to_file_url(&tl.bgm_path)}
            }]
        }));
    }

    let doc = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": if tl.video_title.is_empty() { &tl.project_name } else { &tl.video_title },
        "tracks": {
            "OTIO_SCHEMA": "Stack.1",
            "name": "tracks",
            "children": tracks,
        }
    });
    fs::write(out_otio, serde_json::to_string_pretty(&doc)?)
        .with_context(|| format!("Failed writing {}", out_otio.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{SolvedNode, StoryNode};

    #[test]
    fn fcp7_xml_and_otio_export_valid_tracks_and_clips() {
        let dir = std::env::temp_dir().join("cinecore_xml_otio_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let tl = SolvedTimeline {
            project_name: "Demo & Test".into(),
            voice_path: "C:\\tmp\\voice.wav".into(),
            nodes: vec![SolvedNode {
                node: StoryNode { id: 1, start_ms: 0, end_ms: 3000, is_hook: true, ..Default::default() },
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

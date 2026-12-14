use anyhow::Result;
use cinecore_ir::{FilmStoryBible, MediaAtom, VaultStore};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct InventoryStats {
    pub total_clean: usize,
    pub video_atoms: usize,
    pub photo_atoms: usize,
    pub event_arcs: usize,
    pub res_1080p: usize,
    pub res_720p: usize,
    pub res_480p: usize,
    pub scopes: Vec<String>,
}

fn fmt_mm_ss(ms: u64) -> String {
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

fn res_bucket_label(w: u32, h: u32) -> &'static str {
    let s = w.min(h);
    if s >= 1080 {
        "1080p+"
    } else if s >= 720 {
        "720p"
    } else if s >= 480 {
        "480p"
    } else if s > 0 {
        "SD"
    } else {
        "unknown"
    }
}

fn trunc_one_line(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}

/// Generate a compact LLM-readable `vault_inventory.md` summarizing available EventArcs, resolution tiers,
/// speech/audio tags, OCR text, and scope tags so the Director LLM writes Blueprints grounded in real Vault footage.
pub fn generate_vault_inventory_md(
    store: &VaultStore,
    bible: Option<&FilmStoryBible>,
    out_path: &Path,
) -> Result<InventoryStats> {
    let mut stats = InventoryStats::default();
    let mut scope_set: BTreeSet<String> = BTreeSet::new();
    let mut arcs: BTreeMap<(String, String), Vec<&MediaAtom>> = BTreeMap::new();

    for a in &store.atoms {
        if !a.clean {
            continue;
        }
        stats.total_clean += 1;
        if a.is_photo() {
            stats.photo_atoms += 1;
        } else {
            stats.video_atoms += 1;
            let short = a.width.min(a.height);
            if short >= 1080 {
                stats.res_1080p += 1;
            } else if short >= 720 {
                stats.res_720p += 1;
            } else if short >= 480 {
                stats.res_480p += 1;
            }
        }
        for t in &a.tags {
            let tl = t.trim();
            if !tl.is_empty()
                && !matches!(
                    tl,
                    "video"
                        | "photo"
                        | "youtube"
                        | "wikimedia"
                        | "wikipedia"
                        | "openverse"
                        | "mixkit_video"
                        | "archive_org"
                        | "nasa_media"
                        | "verified_entity"
                )
            {
                scope_set.insert(tl.to_string());
            }
        }
        let arc_key = if !a.event_arc_id.trim().is_empty() {
            a.event_arc_id.clone()
        } else if !a.scene_id.trim().is_empty() {
            a.scene_id.clone()
        } else {
            format!("src_{}", a.source_id)
        };
        arcs.entry((a.source_id.clone(), arc_key))
            .or_default()
            .push(a);
    }

    stats.event_arcs = arcs.len();
    stats.scopes = scope_set.into_iter().collect();

    let scene_map: HashMap<&str, &str> = bible
        .map(|b| {
            b.scenes
                .iter()
                .map(|s| (s.scene_id.as_str(), s.summary.as_str()))
                .collect()
        })
        .unwrap_or_default();

    let mut md = String::new();
    md.push_str(&format!(
        "# Vault Inventory ({} Clean Atoms: {} Video, {} Photo, {} EventArcs)\n\n",
        stats.total_clean, stats.video_atoms, stats.photo_atoms, stats.event_arcs
    ));
    md.push_str(&format!(
        "- **Topic**: {}\n",
        if store.topic.trim().is_empty() {
            "(unspecified)"
        } else {
            store.topic.trim()
        }
    ));
    md.push_str(&format!(
        "- **Video Resolution Tiers**: 1080p+ = {}, 720p = {}, 480p = {}\n",
        stats.res_1080p, stats.res_720p, stats.res_480p
    ));
    if !stats.scopes.is_empty() {
        md.push_str(&format!(
            "- **Available `required_scope` tags**: `{}`\n",
            stats.scopes.iter().take(30).cloned().collect::<Vec<_>>().join("`, `")
        ));
    }
    md.push_str("\n## EventArcs & Media Summary\n\n");

    let mut sorted_arcs: Vec<((String, String), Vec<&MediaAtom>)> = arcs.into_iter().collect();
    for (_, group) in &mut sorted_arcs {
        group.sort_by_key(|a| a.start_ms);
    }
    sorted_arcs.sort_by_key(|((src, _), group)| {
        let t0 = group.first().map(|a| a.start_ms).unwrap_or(0);
        (src.clone(), t0)
    });

    for ((src_id, arc_id), group) in sorted_arcs {
        let all_photos = group.iter().all(|a| a.is_photo());
        let min_s = group.iter().map(|a| a.start_ms).min().unwrap_or(0);
        let max_e = group.iter().map(|a| a.end_ms).max().unwrap_or(0);
        let span_label = if all_photos {
            "Photos".to_string()
        } else {
            format!("{}–{}", fmt_mm_ss(min_s), fmt_mm_ss(max_e))
        };

        let rep = group[0];
        let res_lbl = res_bucket_label(rep.width, rep.height);
        let has_speech = group.iter().any(|a| a.has_lip_flap || !a.transcript.trim().is_empty());
        let speech_lbl = if has_speech { "có thoại" } else { "không thoại" };

        let mut audio_set: BTreeSet<String> = BTreeSet::new();
        let mut ocr_snippets: Vec<String> = Vec::new();
        let mut captions: Vec<String> = Vec::new();
        let mut transcripts: Vec<String> = Vec::new();
        let mut arc_tags: BTreeSet<String> = BTreeSet::new();

        for a in &group {
            for t in &a.audio_tags {
                audio_set.insert(t.clone());
            }
            if !a.ocr_text.trim().is_empty() && ocr_snippets.len() < 2 {
                ocr_snippets.push(trunc_one_line(&a.ocr_text, 60));
            }
            let cap = if !a.action_caption.trim().is_empty() {
                a.action_caption.as_str()
            } else if let Some(sc) = &a.scene_card {
                sc.literal_action.as_str()
            } else {
                ""
            };
            if !cap.trim().is_empty() && captions.len() < 2 {
                captions.push(trunc_one_line(cap, 90));
            }
            if !a.transcript.trim().is_empty() && transcripts.len() < 2 {
                transcripts.push(trunc_one_line(&a.transcript, 70));
            }
            for tg in &a.tags {
                arc_tags.insert(tg.clone());
            }
        }

        let bible_sum = group
            .iter()
            .find_map(|a| scene_map.get(a.scene_id.as_str()).copied())
            .filter(|s| !s.trim().is_empty())
            .map(|s| trunc_one_line(s, 110));

        let title_hint = trunc_one_line(&rep.source_title, 70);
        let desc = bible_sum
            .or_else(|| if !captions.is_empty() { Some(captions.join(" ; ")) } else { None })
            .unwrap_or_else(|| title_hint.clone());

        md.push_str(&format!(
            "- **[src: {src_id} | {span_label} | {arc_id}]** ({} shots, {res_lbl}, {speech_lbl}): {desc}",
            group.len()
        ));
        if !audio_set.is_empty() {
            md.push_str(&format!(
                " | audio: `[{}]`",
                audio_set.into_iter().collect::<Vec<_>>().join("`, `")
            ));
        }
        if !ocr_snippets.is_empty() {
            md.push_str(&format!(" | OCR: \"{}\"", ocr_snippets.join("; ")));
        }
        if !transcripts.is_empty() {
            md.push_str(&format!(" | thoại: \"{}\"", transcripts.join(" / ")));
        }
        if !arc_tags.is_empty() {
            md.push_str(&format!(
                " | tags: `{}`",
                arc_tags.into_iter().take(6).collect::<Vec<_>>().join("`, `")
            ));
        }
        md.push('\n');
    }

    if let Some(p) = out_path.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(out_path, md)?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::ShotSize;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn generates_markdown_inventory_with_resolution_tiers_and_arcs() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let out_md = std::env::temp_dir().join(format!("cc_inv_test_{uniq}.md"));

        let mut a1 = MediaAtom {
            atom_id: "a1".into(),
            source_id: "src_aoe".into(),
            source_title: "Age of Empires 1997 Gameplay".into(),
            uri: "aoe.mp4".into(),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: 10_000,
            end_ms: 15_000,
            width: 854,
            height: 480,
            shot_size: ShotSize::WS,
            clean: true,
            tags: vec!["aoe1".into()],
            event_arc_id: "arc_01".into(),
            action_caption: "Villager chopping wood in Stone Age".into(),
            ocr_text: "WOOD 120".into(),
            audio_tags: vec!["music_swell".into()],
            ..Default::default()
        };
        let a2 = MediaAtom {
            atom_id: "a2".into(),
            source_id: "src_doc".into(),
            source_title: "Developer Interview".into(),
            uri: "int.mp4".into(),
            kind: "video".into(),
            phase: "interview".into(),
            start_ms: 65_000,
            end_ms: 72_000,
            width: 1920,
            height: 1080,
            has_lip_flap: true,
            transcript: "We built Genie Engine in 1997".into(),
            clean: true,
            tags: vec!["bruce_shelley".into()],
            event_arc_id: "arc_02".into(),
            ..Default::default()
        };
        a1.motion_direction = "pan_right".into();

        let store = VaultStore {
            topic: "Age of Empires history".into(),
            model_id: "siglip2".into(),
            atoms: vec![a1, a2],
            ..Default::default()
        };

        let stats = generate_vault_inventory_md(&store, None, &out_md).unwrap();
        assert_eq!(stats.total_clean, 2);
        assert_eq!(stats.video_atoms, 2);
        assert_eq!(stats.event_arcs, 2);
        assert_eq!(stats.res_1080p, 1);
        assert_eq!(stats.res_480p, 1);
        assert!(stats.scopes.contains(&"aoe1".to_string()));

        let content = fs::read_to_string(&out_md).unwrap();
        assert!(content.contains("src_aoe | 00:10–00:15 | arc_01"));
        assert!(content.contains("WOOD 120"));
        assert!(content.contains("music_swell"));
        assert!(content.contains("có thoại"));
        let _ = fs::remove_file(&out_md);
    }
}

use super::*;
use anyhow::ensure;
use cinecore_ir::{BreatherBlock, Energy, MusicStructureMap, SrtCue, StoryNode, TimelineMode};

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    source: PathBuf,
    #[arg(long)]
    srt: PathBuf,
    #[arg(long)]
    music_map: PathBuf,
    #[arg(long)]
    bgm: Option<PathBuf>,
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long, default_value = "tstudio_tribute")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long, default_value = "Dialogue montage")]
    title: String,
    /// Optional director/LLM shortlist, using the original SRT cue numbers.
    #[arg(long, value_delimiter = ',')]
    cue_ids: Vec<usize>,
    #[arg(long, default_value_t = 16)]
    quotes: usize,
}

fn local_path(p: &Path) -> Result<String> {
    Ok(std::fs::canonicalize(p)?
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned())
}

#[derive(Debug)]
struct Slot {
    start: u64,
    end: u64,
    line: Option<SrtCue>,
    silence: bool,
}

fn plan(map: &MusicStructureMap, lines: &[SrtCue], limit: usize) -> Result<Vec<Slot>> {
    let total = map.duration_ms;
    ensure!(
        total >= 4000 && (1..=20).contains(&limit),
        "Expected at least 4 s of music and 1–20 quotes"
    );
    // Place the strongest lines immediately before a stop, then in quieter phrases.
    let mut anchors: Vec<u64> = map.hard_stops.iter().map(|s| s.start_ms).collect();
    if let Some(drop) = map.drop_ms {
        anchors.push(drop);
    }
    for p in &map.energy_phases {
        if p.level == Energy::Low {
            let mut t = p.end_ms.min(total.saturating_sub(1200));
            while t > p.start_ms + 1800 {
                anchors.push(t);
                t = t.saturating_sub(6500);
            }
        }
    }
    if anchors.is_empty() {
        anchors.push(total / 2);
    }
    let mut chosen = Vec::<Slot>::new();
    let mut used = std::collections::HashSet::new();
    for end in anchors {
        if chosen.len() >= limit {
            break;
        }
        let mut candidates: Vec<_> = lines
            .iter()
            .filter(|l| {
                let length = l.end_ms - l.start_ms;
                if used.contains(&l.index)
                    || !(1300..=7500).contains(&length)
                    || length + 650 > end
                    || end + 1200 > total
                {
                    return false;
                }
                let start = end - length;
                !map.hard_stops
                    .iter()
                    .any(|s| start < s.end_ms && end > s.start_ms)
                    && !chosen
                        .iter()
                        .any(|s| start < s.end + 1500 && end + 1500 > s.start)
            })
            .collect();
        candidates.sort_by_key(|l| {
            let len = l.text.chars().count();
            (len.abs_diff(42), l.index)
        });
        if let Some(line) = candidates.first() {
            used.insert(line.index);
            chosen.push(Slot {
                start: end - (line.end_ms - line.start_ms) + 600,
                end,
                line: Some((*line).clone()),
                silence: false,
            });
        }
    }
    ensure!(
        !chosen.is_empty(),
        "No usable quote window. Choose a longer quiet phrase or another SRT cue (1.3–7.5s)"
    );
    chosen.sort_by_key(|s| s.start);
    // Keep source dialogue chronological even when it was ranked for emotional weight.
    let mut selected: Vec<_> = chosen.iter().filter_map(|s| s.line.clone()).collect();
    selected.sort_by_key(|l| l.start_ms);
    let reordered: Vec<_> = chosen
        .iter()
        .zip(&selected)
        .map(|(s, l)| s.end.checked_sub(l.end_ms - l.start_ms))
        .collect();
    if reordered.iter().enumerate().all(|(i, t)| {
        t.is_some_and(|start| {
            start
                >= if i == 0 {
                    650
                } else {
                    chosen[i - 1].end + 1500
                }
                && !map
                    .hard_stops
                    .iter()
                    .any(|s| start < s.end_ms && chosen[i].end > s.start_ms)
        })
    }) {
        for (slot, line) in chosen.iter_mut().zip(selected) {
            slot.start = slot.end - (line.end_ms - line.start_ms) + 600;
            slot.line = Some(line);
        }
    }
    for stop in &map.hard_stops {
        if (1000..=7500).contains(&(stop.end_ms - stop.start_ms))
            && !chosen
                .iter()
                .any(|s| s.start < stop.end_ms && stop.start_ms < s.end)
        {
            chosen.push(Slot {
                start: stop.start_ms,
                end: stop.end_ms,
                line: None,
                silence: true,
            });
        }
    }
    chosen.sort_by_key(|s| s.start);
    chosen.push(Slot {
        start: total,
        end: total,
        line: None,
        silence: false,
    });
    let mut result = vec![];
    let mut cur = 0;
    for slot in chosen {
        while cur < slot.start {
            let phase = map.at(cur);
            let cap = phase
                .map(|p| p.end_ms)
                .unwrap_or(slot.start)
                .min(slot.start);
            let max = phase.map(|p| p.target_shot_ms[1]).unwrap_or(4000).max(1000);
            let mut end = cur + (cap - cur) / (cap - cur).div_ceil(max);
            if end - cur < 500 {
                end = (cur + 1000).min(slot.start);
            }
            if slot.start - end < 500 {
                end = slot.start;
            }
            if end - cur < 500 {
                if let Some(prev) = result.last_mut() {
                    let prev: &mut Slot = prev;
                    if prev.line.is_none() && !prev.silence {
                        prev.end = end;
                        cur = end;
                        continue;
                    }
                }
            }
            result.push(Slot {
                start: cur,
                end,
                line: None,
                silence: false,
            });
            cur = end;
        }
        cur = slot.end;
        if slot.end > slot.start {
            result.push(slot);
        }
    }
    Ok(result)
}

pub(super) fn run(a: Options) -> Result<()> {
    let map = MusicStructureMap::load(&a.music_map)?;
    let info = cinecore_vault::probe_media(&a.source)?;
    ensure!(
        info.has_audio && info.width > 0,
        "Source must contain video and audio"
    );
    let film = local_path(&a.source)?;
    let music = local_path(a.bgm.as_deref().unwrap_or_else(|| Path::new(&map.path)))?;
    let mut cues = cinecore_ir::parse_srt(&std::fs::read_to_string(&a.srt)?)?;
    cues.retain(|l| {
        l.end_ms <= info.duration_ms && (a.cue_ids.is_empty() || a.cue_ids.contains(&l.index))
    });
    let slots = plan(&map, &cues, a.quotes)?;
    let mut reserved: Vec<_> = slots
        .iter()
        .filter_map(|s| s.line.as_ref().map(|l| (l.start_ms, l.end_ms)))
        .collect();
    reserved.sort();
    let quotes = reserved.len();
    let mut source_cursor = 0;
    let mut bp = DirectorBlueprint {
        project_name: a
            .project_dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        video_title: a.title,
        timeline_mode: TimelineMode::DialogueMontage,
        bgm_path: music,
        srt_path: local_path(&a.srt)?,
        music_structure: Some(map.clone()),
        watermark_label: "CINECORE".into(),
        ..Default::default()
    };
    let mut vault = VaultStore {
        topic: bp.video_title.clone(),
        model_id: "local-srt".into(),
        ..Default::default()
    };
    let mut last_act = 0;
    for slot in slots {
        let id = bp.nodes.len() + 1;
        let length = slot.end - slot.start;
        let aid = format!("montage_{id:04}");
        let act = (slot.start * 4 / map.duration_ms).min(3) as u32 + 1;
        let mut n = StoryNode {
            id,
            start_ms: slot.start,
            end_ms: slot.end,
            media_mode: MediaMode::Film,
            pinned_atom_id: Some(aid.clone()),
            is_breather: slot.silence,
            is_hook: id == 1,
            section_number: Some(act),
            is_section_start: last_act != act,
            narrative_arc: Some(format!("act_{act}")),
            ..Default::default()
        };
        last_act = act;
        let source_start = if let Some(q) = slot.line {
            n.tier = BeatTier::Quote;
            n.narration = q.text;
            n.quote_source_ms = Some(q.start_ms);
            n.quote_duration_ms = Some(q.end_ms - q.start_ms);
            n.j_cut_ms = 600;
            q.start_ms + 600
        } else {
            if slot.silence {
                bp.breather_blocks.push(BreatherBlock {
                    start_ms: slot.start,
                    end_ms: slot.end,
                    reason: "music hard stop".into(),
                });
            }
            for &(a, b) in &reserved {
                if source_cursor < b && source_cursor + length > a {
                    source_cursor = b;
                }
            }
            let pos = source_cursor;
            source_cursor += length;
            ensure!(
                source_cursor <= info.duration_ms,
                "Not enough unused footage for shot {id}"
            );
            pos
        };
        vault.atoms.push(MediaAtom {
            atom_id: aid,
            source_id: "film".into(),
            source_title: bp.video_title.clone(),
            uri: film.clone(),
            kind: "video".into(),
            phase: "then".into(),
            width: info.width,
            height: info.height,
            start_ms: source_start,
            end_ms: source_start + length,
            clean: true,
            has_lip_flap: n.tier == BeatTier::Quote,
            transcript: n.narration.clone(),
            crop_zoom: 1.0,
            focal_x: 0.5,
            focal_y: 0.5,
            ..Default::default()
        });
        bp.nodes.push(n);
    }
    cinecore_ir::pacing::arrange(&mut bp)?;
    let spec = resolve_cartridge_or_plugin(None, Some(a.plugin), &a.plugins_dir)?;
    let solved = solve_sequence(&bp, &vault, &spec, None, 8)?;
    validate_solved_timeline(&solved, &vault, true)?;
    std::fs::create_dir_all(&a.project_dir)?;
    for name in ["blueprint.json", "vault.json", "solved.json"] {
        ensure!(
            !a.project_dir.join(name).exists(),
            "Project already contains {name}. Choose another project directory"
        );
    }
    bp.save(&a.project_dir.join("blueprint.json"))?;
    vault.save(&a.project_dir.join("vault.json"))?;
    solved.save(&a.project_dir.join("solved.json"))?;
    println!(
        "Montage: {quotes} quotes, {} shots, {} ms, no external voiceover",
        bp.nodes.len(),
        map.duration_ms
    );
    Ok(())
}

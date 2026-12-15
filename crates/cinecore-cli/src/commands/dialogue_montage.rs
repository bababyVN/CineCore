use super::*;
use anyhow::ensure;
use cinecore_ir::{
    BreatherBlock, Energy, Mood, MusicStructureMap, ShotSize, SrtCue, StoryNode, TimelineMode,
};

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
    /// Optional pre-ingested Vault JSON to avoid re-scanning the source film
    #[arg(long)]
    vault: Option<PathBuf>,
}

fn score_dialogue_quote(cue: &SrtCue) -> i64 {
    let len_ms = cue.end_ms.saturating_sub(cue.start_ms);
    let txt = cue.text.trim();
    let low = txt.to_lowercase();
    let words = txt.split_whitespace().count();
    let mut score = 0i64;
    if (2000..=5800).contains(&len_ms) {
        score += 20;
    } else if (1400..=7000).contains(&len_ms) {
        score += 8;
    }
    if txt.contains('?') || txt.contains('!') || txt.contains("...") || txt.contains('…') {
        score += 16;
    }
    if words >= 4 && words <= 18 {
        score += 10;
    } else if words <= 2 {
        score -= 15;
    }
    const THEME_WORDS: &[&str] = &[
        "never", "remember", "why", "believe", "dream", "world", "death", "love", "truth",
        "fate", "hope", "lost", "fear", "time", "soul", "home", "everything", "nothing",
        "không", "tại sao", "thế giới", "hy vọng", "sự thật", "nhớ", "định mệnh", "mất",
    ];
    let mut hits = 0i64;
    for tw in THEME_WORDS {
        if low.contains(tw) {
            hits += 8;
        }
    }
    score + hits.min(24)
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
            let sal = score_dialogue_quote(l);
            (-sal, l.text.chars().count().abs_diff(48), l.index)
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

    std::fs::create_dir_all(&a.project_dir)?;
    for name in ["blueprint.json", "vault.json", "solved.json"] {
        ensure!(
            !a.project_dir.join(name).exists(),
            "Project already contains {name}. Choose another project directory"
        );
    }

    // Build or reuse real Vault with natural scdet shots so B-roll beats use Solve + lip-flap guardrails
    let mut vault = if let Some(vp) = a.vault.filter(|p| p.is_file()) {
        VaultStore::load(&vp)?
    } else {
        let windows = cinecore_vault::detect_shot_windows(&a.source, info, 96);
        let mut scdet_atoms = Vec::new();
        for (i, (ws, we)) in windows.into_iter().enumerate() {
            let overlaps_quote = reserved.iter().any(|&(qa, qb)| ws < qb && qa < we);
            let approx_center = (ws + we) as f64 / 2.0 / info.duration_ms.max(1) as f64;
            scdet_atoms.push(MediaAtom {
                atom_id: format!("film_s{:03}", i + 1),
                source_id: "film".into(),
                source_title: bp.video_title.clone(),
                uri: film.clone(),
                kind: "video".into(),
                phase: "then".into(),
                width: info.width,
                height: info.height,
                start_ms: ws,
                end_ms: we,
                motion_energy: if (0.25..=0.80).contains(&approx_center) { 0.11 } else { 0.05 },
                shot_size: [ShotSize::WS, ShotSize::MS, ShotSize::CU][i % 3],
                clean: true,
                has_lip_flap: overlaps_quote,
                crop_zoom: 1.0,
                focal_x: 0.5,
                focal_y: 0.5,
                ..Default::default()
            });
        }
        VaultStore {
            topic: bp.video_title.clone(),
            model_id: "scdet-montage".into(),
            atoms: scdet_atoms,
            ..Default::default()
        }
    };

    let broll_pool_len = vault.atoms.iter().filter(|at| at.clean && !at.has_lip_flap).count();
    let mut fallback_cursor = 0u64;
    let mut last_act = 0;
    for slot in slots {
        let id = bp.nodes.len() + 1;
        let length = slot.end - slot.start;
        let act = (slot.start * 4 / map.duration_ms).min(3) as u32 + 1;
        let phase_lvl = map.at(slot.start).map(|p| p.level).unwrap_or(Energy::Low);
        let mut n = StoryNode {
            id,
            start_ms: slot.start,
            end_ms: slot.end,
            media_mode: MediaMode::Film,
            mood: match phase_lvl {
                Energy::Climax => Mood::Action,
                Energy::Rolling => Mood::Tense,
                Energy::HardStop | Energy::Low => Mood::Reflective,
            },
            is_breather: slot.silence,
            is_hook: id == 1,
            section_number: Some(act),
            is_section_start: last_act != act,
            narrative_arc: Some(format!("act_{act}")),
            ..Default::default()
        };
        last_act = act;
        if let Some(q) = slot.line {
            let aid = format!("montage_q_{id:04}");
            let source_start = q.start_ms + 600;
            n.tier = BeatTier::Quote;
            n.narration = q.text;
            n.pinned_atom_id = Some(aid.clone());
            n.quote_source_ms = Some(q.start_ms);
            n.quote_duration_ms = Some(q.end_ms - q.start_ms);
            n.j_cut_ms = 600;
            vault.atoms.push(MediaAtom {
                atom_id: aid,
                source_id: "film_quote".into(),
                source_title: bp.video_title.clone(),
                uri: film.clone(),
                kind: "video".into(),
                phase: "then".into(),
                width: info.width,
                height: info.height,
                start_ms: source_start,
                end_ms: source_start + length,
                clean: true,
                has_lip_flap: true,
                transcript: n.narration.clone(),
                crop_zoom: 1.0,
                focal_x: 0.5,
                focal_y: 0.5,
                ..Default::default()
            });
        } else {
            if slot.silence {
                bp.breather_blocks.push(BreatherBlock {
                    start_ms: slot.start,
                    end_ms: slot.end,
                    reason: "music hard stop".into(),
                });
            }
            if broll_pool_len == 0 {
                // Emergency sequential fallback only if source had 0 scdet B-roll shots
                let aid = format!("montage_{id:04}");
                for &(ra, rb) in &reserved {
                    if fallback_cursor < rb && fallback_cursor + length > ra {
                        fallback_cursor = rb;
                    }
                }
                let pos = fallback_cursor;
                fallback_cursor += length;
                ensure!(fallback_cursor <= info.duration_ms, "Not enough unused footage for shot {id}");
                n.pinned_atom_id = Some(aid.clone());
                vault.atoms.push(MediaAtom {
                    atom_id: aid,
                    source_id: "film".into(),
                    source_title: bp.video_title.clone(),
                    uri: film.clone(),
                    kind: "video".into(),
                    phase: "then".into(),
                    width: info.width,
                    height: info.height,
                    start_ms: pos,
                    end_ms: pos + length,
                    clean: true,
                    has_lip_flap: false,
                    crop_zoom: 1.0,
                    focal_x: 0.5,
                    focal_y: 0.5,
                    ..Default::default()
                });
            }
        }
        bp.nodes.push(n);
    }
    cinecore_ir::pacing::arrange(&mut bp)?;
    let spec = resolve_cartridge_or_plugin(None, Some(a.plugin), &a.plugins_dir)?;
    let solved = solve_sequence(&bp, &vault, &spec, None, 8)?;
    validate_solved_timeline(&solved, &vault, true)?;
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

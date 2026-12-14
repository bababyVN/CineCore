use crate::beats::{snap_time_to_downbeat, BgmBeatGrid};
use crate::foley::{match_diegetic_foley, FoleyCue};
use crate::prosody::VoiceProsodyProfile;
use crate::sfx_pack::SfxKind;
use anyhow::{Context, Result};
use cinecore_ir::{
    BeatTier, CartridgeSpec, DirectorIntent, MediaAtom, Mood, SolvedTimeline, StoryNode, VaultStore,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BgmCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub volume: f64,
    pub reason: String,
    #[serde(default)]
    pub mood_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicDrop {
    pub start_ms: u64,
    pub end_ms: u64,
    pub target_beat_id: usize,
    pub trigger_reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SfxCue {
    pub track: String, // "A3_TransitionSFX" | "A4_ImpactAndRiserSFX"
    pub kind: SfxKind,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub volume: f64,
    pub beat_id: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioMixStats {
    pub total_duration_ms: u64,
    pub bgm_segments: usize,
    pub music_drops: usize,
    pub a3_micro_sfx: usize,
    pub a4_impact_risers: usize,
    pub sfx_per_minute: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundDesignPlan {
    pub project_name: String,
    #[serde(default)]
    pub bgm_segments: Vec<BgmCue>,
    #[serde(default)]
    pub music_drops: Vec<MusicDrop>,
    #[serde(default)]
    pub sfx_cues: Vec<SfxCue>,
    #[serde(default)]
    pub foley_cues: Vec<FoleyCue>,
    #[serde(default)]
    pub ambience_volume: f64,
    pub stats: AudioMixStats,
}

impl SoundDesignPlan {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read SoundDesignPlan: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid SoundDesignPlan JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

pub fn is_twist_or_reveal_beat(
    node: &StoryNode,
    prev: Option<&StoryNode>,
    prosody: Option<&VoiceProsodyProfile>,
) -> Option<String> {
    if node.start_ms < 2_500 {
        return None;
    }
    let low = node.narration.to_ascii_lowercase();
    let twist_kw = [
        "however",
        "until",
        "suddenly",
        "shocking",
        "tragedy",
        "revealed",
        "arrested",
        "the truth",
        "plot twist",
        "secret",
        "disappeared",
        "never returned",
        "nhưng",
        "bất ngờ",
        "sự thật",
        "bi kịch",
        "chấn động",
        "không ngờ",
    ]
    .iter()
    .find(|kw| low.contains(**kw))
    .copied();

    if let Some(kw) = twist_kw {
        if node.tier == BeatTier::Hero || matches!(node.mood, Mood::Tense | Mood::Action) || node.is_section_start {
            return Some(format!("twist_keyword:{kw}"));
        }
    }

    if let Some(p) = prev {
        let prev_calm = matches!(
            p.mood,
            Mood::Reflective | Mood::Nostalgic | Mood::Warm | Mood::Neutral
        );
        let cur_high = node.tier == BeatTier::Hero && matches!(node.mood, Mood::Tense | Mood::Action);
        if prev_calm && cur_high {
            let prosody_boost = prosody
                .map(|pr| {
                    pr.emphasis_peaks
                        .iter()
                        .any(|pk| pk.time_ms >= node.start_ms && pk.time_ms <= node.start_ms + 1500)
                })
                .unwrap_or(true);
            if prosody_boost {
                return Some("hero_tense_shift".to_string());
            }
        }
    }

    None
}

fn node_bgm_volume(node: &StoryNode, cartridge: &CartridgeSpec) -> f64 {
    if node.tier == BeatTier::Quote {
        (cartridge.bgm_volume * 0.40).max(0.03)
    } else if node.narration.trim().is_empty() || node.is_title_card {
        (cartridge.bgm_volume * 1.35).min(0.32)
    } else {
        let mult = match node.mood {
            Mood::Tense | Mood::Action | Mood::Upbeat => 1.08,
            Mood::Reflective | Mood::Nostalgic | Mood::Sad => 0.92,
            Mood::Warm | Mood::Neutral | Mood::Funny | Mood::Curious => 1.0,
        };
        (cartridge.bgm_volume * mult).clamp(0.04, 0.30)
    }
}

pub fn build_sound_design_plan(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    prosody: Option<&VoiceProsodyProfile>,
) -> SoundDesignPlan {
    build_sound_design_plan_with_grid(tl, vault, cartridge, prosody, None)
}

pub fn build_sound_design_plan_with_grid(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    prosody: Option<&VoiceProsodyProfile>,
    bgm_grid: Option<&BgmBeatGrid>,
) -> SoundDesignPlan {
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();

    let mut music_drops: Vec<MusicDrop> = Vec::new();
    let mut sfx_cues: Vec<SfxCue> = Vec::new();
    let mut foley_cues: Vec<FoleyCue> = Vec::new();
    let mut drop_by_prev_idx: HashMap<usize, MusicDrop> = HashMap::new();

    let mut last_drop_ms: Option<u64> = None;
    let mut last_a3_ms: Option<u64> = None;
    let mut last_a4_ms: Option<u64> = None;
    let mut last_foley_ms: Option<u64> = None;

    let mut prev_node: Option<&StoryNode> = None;
    let mut prev_is_photo = false;
    let mut prev_phase = String::new();

    for (idx, sn) in tl.nodes.iter().enumerate() {
        let n = &sn.node;
        let atom_opt = sn.chosen_atom_id.as_deref().and_then(|id| atom_map.get(id).copied());
        let is_photo = atom_opt.map(|a| a.is_photo()).unwrap_or(false);
        let cur_phase = atom_opt.map(|a| a.phase.as_str()).unwrap_or("");
        let dur_ms = n.duration_ms().max(300);

        let is_breathe = n.intent == DirectorIntent::EmotionalBreathe;
        let is_comedy = n.intent == DirectorIntent::ComedyPunchline || n.comedy_silence_ms > 0;

        // 1. Check Comedy Silence Drop OR Twist / Reveal Music Drop + Riser + SubBoom
        let mut fired_impact_at_beat = false;
        if idx > 0 && is_comedy {
            let prev_dur = tl.nodes[idx - 1].node.duration_ms();
            let target_silence = if n.comedy_silence_ms > 0 {
                n.comedy_silence_ms
            } else {
                450
            };
            let drop_len = target_silence.min(prev_dur.max(450)).max(250);
            let drop_start = n.start_ms.saturating_sub(drop_len);
            let drop = MusicDrop {
                start_ms: drop_start,
                end_ms: n.start_ms,
                target_beat_id: n.id,
                trigger_reason: "comedy_punchline_silence".into(),
            };
            drop_by_prev_idx.insert(idx - 1, drop.clone());
            music_drops.push(drop);
            last_drop_ms = Some(n.start_ms);

            let cue_kind = if n.comedy_silence_ms >= 500 {
                SfxKind::RecordScratch
            } else {
                SfxKind::ComedyPop
            };
            sfx_cues.push(SfxCue {
                track: "A3_TransitionSFX".into(),
                kind: cue_kind,
                start_ms: n.start_ms,
                duration_ms: cue_kind.default_duration_ms().min(dur_ms.max(160)),
                volume: 0.42,
                beat_id: n.id,
                reason: "comedy_punchline_cue".into(),
            });
            last_a3_ms = Some(n.start_ms);
            fired_impact_at_beat = true;
        } else if idx > 0 && !is_breathe {
            let cooldown_ok = last_drop_ms
                .map(|prev_t| n.start_ms >= prev_t + 18_000)
                .unwrap_or(true);
            let prev_dur = tl.nodes[idx - 1].node.duration_ms();
            if cooldown_ok && prev_dur >= 900 {
                if let Some(reason) = is_twist_or_reveal_beat(n, prev_node, prosody) {
                    let drop_len = (prev_dur / 2).clamp(500, 820);
                    let drop_start = n.start_ms.saturating_sub(drop_len);
                    let drop = MusicDrop {
                        start_ms: drop_start,
                        end_ms: n.start_ms,
                        target_beat_id: n.id,
                        trigger_reason: reason.clone(),
                    };
                    drop_by_prev_idx.insert(idx - 1, drop.clone());
                    music_drops.push(drop);
                    last_drop_ms = Some(n.start_ms);

                    // Pre-impact Riser ending cleanly at beat.start_ms
                    let riser_dur = SfxKind::RiserTension.default_duration_ms().min(n.start_ms.max(400));
                    let riser_start = n.start_ms.saturating_sub(riser_dur);
                    sfx_cues.push(SfxCue {
                        track: "A4_ImpactAndRiserSFX".into(),
                        kind: SfxKind::RiserTension,
                        start_ms: riser_start,
                        duration_ms: riser_dur,
                        volume: 0.34,
                        beat_id: n.id,
                        reason: format!("pre_reveal_riser ({reason})"),
                    });

                    // Impact SubBoom landing right on beat.start_ms
                    let boom_dur = SfxKind::SubBoom.default_duration_ms().min(dur_ms.max(400));
                    sfx_cues.push(SfxCue {
                        track: "A4_ImpactAndRiserSFX".into(),
                        kind: SfxKind::SubBoom,
                        start_ms: n.start_ms,
                        duration_ms: boom_dur,
                        volume: 0.50,
                        beat_id: n.id,
                        reason: format!("reveal_impact_boom ({reason})"),
                    });
                    last_a4_ms = Some(n.start_ms);
                    fired_impact_at_beat = true;
                }
            }
        }

        // 2. Title Card Opening SubBoom on A4
        if !is_breathe && n.is_title_card && cartridge.show_section_titles && !fired_impact_at_beat {
            let a4_ok = last_a4_ms.map(|t| n.start_ms >= t + 8_000).unwrap_or(true);
            if a4_ok {
                sfx_cues.push(SfxCue {
                    track: "A4_ImpactAndRiserSFX".into(),
                    kind: SfxKind::SubBoom,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::SubBoom.default_duration_ms().min(dur_ms.max(350)),
                    volume: 0.48,
                    beat_id: n.id,
                    reason: "title_card_boom".into(),
                });
                last_a4_ms = Some(n.start_ms);
                fired_impact_at_beat = true;
            }
        }

        // 3. A3 Micro-SFX Layer (strict >= 2200ms cooldown; skipped on EmotionalBreathe)
        let a3_ok = last_a3_ms.map(|t| n.start_ms >= t + 2_200).unwrap_or(true);
        if !is_breathe && a3_ok && !fired_impact_at_beat {
            if matches!(
                n.intent,
                DirectorIntent::HookCuriosity | DirectorIntent::ExplainerStory
            ) {
                sfx_cues.push(SfxCue {
                    track: "A3_TransitionSFX".into(),
                    kind: SfxKind::CuriosityDing,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::CuriosityDing.default_duration_ms().min(dur_ms.max(250)),
                    volume: 0.28,
                    beat_id: n.id,
                    reason: "curiosity_or_explainer_ding".into(),
                });
                last_a3_ms = Some(n.start_ms);
            } else if n.is_section_start && cartridge.show_section_titles {
                sfx_cues.push(SfxCue {
                    track: "A3_TransitionSFX".into(),
                    kind: SfxKind::WhooshDeep,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::WhooshDeep.default_duration_ms().min(dur_ms.max(300)),
                    volume: 0.36,
                    beat_id: n.id,
                    reason: "section_start_whoosh".into(),
                });
                last_a3_ms = Some(n.start_ms);
            } else if idx > 0
                && ((is_photo && !prev_is_photo)
                    || (is_photo && prev_phase == "then" && cur_phase == "now"))
            {
                sfx_cues.push(SfxCue {
                    track: "A3_TransitionSFX".into(),
                    kind: SfxKind::CameraShutter,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::CameraShutter.default_duration_ms().min(dur_ms.max(180)),
                    volume: 0.32,
                    beat_id: n.id,
                    reason: "photo_or_now_shift_shutter".into(),
                });
                last_a3_ms = Some(n.start_ms);
            } else if cartridge.show_lower_thirds && !n.lower_third_label.is_empty() && !n.is_section_start {
                sfx_cues.push(SfxCue {
                    track: "A3_TransitionSFX".into(),
                    kind: SfxKind::PopTick,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::PopTick.default_duration_ms().min(dur_ms.max(120)),
                    volume: 0.24,
                    beat_id: n.id,
                    reason: "lower_third_pop".into(),
                });
                last_a3_ms = Some(n.start_ms);
            } else if let Some(prev) = prev_node {
                let prev_calm = !matches!(prev.mood, Mood::Tense | Mood::Action);
                let cur_action = matches!(n.mood, Mood::Tense | Mood::Action);
                if prev_calm && cur_action {
                    sfx_cues.push(SfxCue {
                        track: "A3_TransitionSFX".into(),
                        kind: SfxKind::WhooshFast,
                        start_ms: n.start_ms,
                        duration_ms: SfxKind::WhooshFast.default_duration_ms().min(dur_ms.max(250)),
                        volume: 0.26,
                        beat_id: n.id,
                        reason: "pace_acceleration_whoosh".into(),
                    });
                    last_a3_ms = Some(n.start_ms);
                }
            }
        }

        // 4. Diegetic Foley Soundscape Layer (>= 4500ms cooldown; skipped on Quote or EmotionalBreathe)
        let foley_ok = last_foley_ms
            .map(|t| n.start_ms >= t + 4_500)
            .unwrap_or(true);
        if !is_breathe && foley_ok && dur_ms >= 1_200 {
            if let Some((fkind, fvol, freason)) = match_diegetic_foley(n, atom_opt) {
                let fdur = dur_ms.clamp(1_500, 4_500);
                foley_cues.push(FoleyCue {
                    kind: fkind,
                    start_ms: n.start_ms,
                    duration_ms: fdur,
                    volume: fvol as f64,
                    beat_id: n.id,
                    reason: freason,
                });
                last_foley_ms = Some(n.start_ms + fdur);
            }
        }

        prev_node = Some(n);
        prev_is_photo = is_photo;
        prev_phase = cur_phase.to_string();
    }

    // Build Dynamic BGM Arc with Silence Gaps on Music Drops
    let mut bgm_segments: Vec<BgmCue> = Vec::new();
    let mut total_duration_ms = 0u64;
    let mut cursor_ms = 0u64;
    let swell_vol = (cartridge.bgm_volume * 1.35).min(0.32);

    for (idx, sn) in tl.nodes.iter().enumerate() {
        let n = &sn.node;
        let ns = n.start_ms;
        let ne = n.end_ms;
        total_duration_ms = total_duration_ms.max(ne);

        if ns > cursor_ms {
            let mk = serde_json::to_value(n.mood)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "neutral".to_string());
            bgm_segments.push(BgmCue {
                start_ms: cursor_ms,
                end_ms: ns,
                volume: swell_vol,
                reason: "gap_music_swell".into(),
                mood_key: mk,
            });
        }

        let vol = node_bgm_volume(n, cartridge);
        let mk = serde_json::to_value(n.mood)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "neutral".to_string());
        if let Some(drop) = drop_by_prev_idx.get(&idx) {
            if drop.start_ms > ns {
                bgm_segments.push(BgmCue {
                    start_ms: ns,
                    end_ms: drop.start_ms,
                    volume: vol,
                    reason: format!("beat_{}_pre_drop", n.id),
                    mood_key: mk.clone(),
                });
            }
            bgm_segments.push(BgmCue {
                start_ms: drop.start_ms,
                end_ms: ne,
                volume: 0.0,
                reason: format!("music_drop_before_beat_{}", drop.target_beat_id),
                mood_key: mk,
            });
        } else {
            bgm_segments.push(BgmCue {
                start_ms: ns,
                end_ms: ne,
                volume: vol,
                reason: if n.tier == BeatTier::Quote {
                    format!("beat_{}_quote_duck", n.id)
                } else {
                    format!("beat_{}", n.id)
                },
                mood_key: mk,
            });
        }
        cursor_ms = cursor_ms.max(ne);
    }

    if let Some(grid) = bgm_grid {
        for md in &mut music_drops {
            if let Some(snapped) = snap_time_to_downbeat(md.start_ms, grid, 180) {
                if snapped < md.end_ms.saturating_sub(250) {
                    md.start_ms = snapped;
                }
            }
        }
        for sc in &mut sfx_cues {
            if sc.track == "A4_ImpactAndRiserSFX" && sc.kind != SfxKind::RiserTension {
                if let Some(snapped) = snap_time_to_downbeat(sc.start_ms, grid, 180) {
                    sc.start_ms = snapped;
                }
            }
        }
    }

    if let Some(map) = &tl.music_structure {
        // Split the bed at exact millisecond boundaries. Silence must be an explicit
        // zero-volume clip, otherwise CapCut's gap-filler will restore the music.
        for stop in &map.hard_stops {
            if stop.start_ms >= total_duration_ms { continue; }
            let mut split = Vec::new();
            for cue in bgm_segments.drain(..) {
                if cue.end_ms <= stop.start_ms || cue.start_ms >= stop.end_ms {
                    split.push(cue);
                    continue;
                }
                if cue.start_ms < stop.start_ms {
                    split.push(BgmCue{end_ms:stop.start_ms,..cue.clone()});
                }
                split.push(BgmCue{start_ms:cue.start_ms.max(stop.start_ms),end_ms:cue.end_ms.min(stop.end_ms),
                        volume:0.0,reason:"music_map_hard_stop".into(), ..cue.clone()});
                if cue.end_ms > stop.end_ms {
                    split.push(BgmCue{start_ms:stop.end_ms,..cue});
                }
            }
            bgm_segments=split;
            let id=tl.nodes.iter().find(|n|n.node.end_ms>stop.start_ms).map_or(0,|s|s.node.id);
            music_drops.push(MusicDrop{start_ms:stop.start_ms,end_ms:stop.end_ms.min(total_duration_ms),
                target_beat_id:id,trigger_reason:"music_map_hard_stop".into()});
            sfx_cues.retain(|s|s.start_ms < stop.start_ms || s.start_ms>=stop.end_ms);
            foley_cues.retain(|s|s.start_ms < stop.start_ms || s.start_ms>=stop.end_ms);
        }
        if let Some(drop) = map.drop_ms.filter(|&d|d>0 && d<total_duration_ms) {
            let id=tl.nodes.iter().find(|n|n.node.end_ms>drop).map_or(0,|s|s.node.id);
            let length = SfxKind::RiserTension.default_duration_ms().min(drop);
            sfx_cues.retain(|s|s.track!="A4_ImpactAndRiserSFX" ||
                             s.start_ms+s.duration_ms <= drop-length || s.start_ms>=drop+1350);
            for (kind, start_ms, duration_ms) in [(SfxKind::RiserTension,drop-length,length),
                    (SfxKind::SubBoom,drop,1350.min(total_duration_ms-drop))] {
                sfx_cues.push(SfxCue{track:"A4_ImpactAndRiserSFX".into(), kind, start_ms,duration_ms,
                    volume:0.35,beat_id:id,reason:"audiomap_drop".into()});
            }
        }
    }
    sfx_cues.sort_by_key(|c| (c.start_ms, if c.track == "A3_TransitionSFX" { 0 } else { 1 }));

    let a3_micro_sfx = sfx_cues.iter().filter(|c| c.track == "A3_TransitionSFX").count();
    let a4_impact_risers = sfx_cues.iter().filter(|c| c.track == "A4_ImpactAndRiserSFX").count();
    let mins = (total_duration_ms as f64 / 60_000.0).max(0.01);
    let sfx_per_minute = (sfx_cues.len() as f64) / mins;
    let ambience_volume = 0.04; // approximately -28 dB

    let stats = AudioMixStats {
        total_duration_ms,
        bgm_segments: bgm_segments.len(),
        music_drops: music_drops.len(),
        a3_micro_sfx,
        a4_impact_risers,
        sfx_per_minute,
    };

    SoundDesignPlan {
        project_name: tl.project_name.clone(),
        bgm_segments,
        music_drops,
        sfx_cues,
        foley_cues,
        ambience_volume,
        stats,
    }
}

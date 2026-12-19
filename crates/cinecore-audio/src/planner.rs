use crate::beats::{snap_time_to_downbeat, BgmBeatGrid};
use crate::foley::{match_window_foley, FoleyCue};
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AudioMixStats {
    pub total_duration_ms: u64,
    pub bgm_segments: usize,
    pub music_drops: usize,
    pub a3_micro_sfx: usize,
    pub a4_impact_risers: usize,
    pub sfx_per_minute: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    let low = format!(" {} ",node.narration.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" "));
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
    .find(|kw| low.contains(&format!(" {kw} ")))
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

fn reveal_anchor(n:&StoryNode,reason:&str,recorded:bool,prosody:Option<&VoiceProsodyProfile>)->Option<u64>{
    if !recorded {return Some(n.start_ms);}
    if n.direction.sync.is_some() || n.important_audio() {return None;}
    if let Some(key)=reason.strip_prefix("twist_keyword:"){
        return n.phrase_ms(key,None).map(|t|n.start_ms+t);
    }
    prosody?.emphasis_peaks.iter().filter(|p|p.time_ms>=n.start_ms && p.time_ms<n.end_ms && p.delta_db>=6.0)
        .max_by(|a,b|a.delta_db.total_cmp(&b.delta_db)).map(|p|p.time_ms)
}

/// Lower only the intended spans. A reveal can be in the middle of a beat,
/// and its approach can cross an edit. Keep the rest of the music continuous.
fn silence_spans(cues:Vec<BgmCue>,drops:&[MusicDrop])->Vec<BgmCue> {
    let mut out=Vec::with_capacity(cues.len()+2*drops.len());
    for cue in cues{
        let mut cursor=cue.start_ms;
        for drop in drops{
            let a=cursor.max(drop.start_ms);
            let b=cue.end_ms.min(drop.end_ms);
            if b<=a {continue;}
            if cursor<a{out.push(BgmCue{start_ms:cursor,end_ms:a,..cue.clone()});}
            out.push(BgmCue{start_ms:a,end_ms:b,volume:0.0,reason:format!("music_drop_before_beat_{}",drop.target_beat_id),..cue.clone()});
            cursor=b;
        }
        if cursor<cue.end_ms{out.push(BgmCue{start_ms:cursor,..cue});}
    }
    out
}

// Split only where gain must fall. A J-cut begins before the incoming
// picture. Never raise a mute, hard stop, or a lower editor-specified level.
fn protect_music(mut bed:Vec<BgmCue>,tl:&SolvedTimeline,edits:&[cinecore_ir::EditDecision],base:f64)->Vec<BgmCue>{
    let mut limits=Vec::new();
    for (shot,edit) in tl.nodes.iter().zip(edits){
        let n=&shot.node;
        if let Some(cap)=edit.music_ceiling{
            let lead=if n.tier==BeatTier::Quote{n.j_cut_ms.saturating_add(120)}else{0};
            let tail=if n.tier==BeatTier::Quote{220}else{0};
            limits.push((n.start_ms.saturating_sub(lead),n.end_ms.saturating_add(tail),cap,"dialogue_or_breath"));
        }
        if let Some(at)=edit.action_ms{
            limits.push((at.saturating_sub(140).max(n.start_ms),at.saturating_add(360).min(n.end_ms),0.55,"action_detail"));
        }
    }
    limits.sort_by_key(|l|l.0);
    let mut out=Vec::new();
    let mut first=0;
    for c in bed.drain(..){
        while first<limits.len() && limits[first].1<=c.start_ms{first+=1;}
        let active:Vec<_>=limits[first..].iter().take_while(|l|l.0<c.end_ms).filter(|l|l.1>c.start_ms).collect();
        if active.is_empty() || c.volume<=0. {out.push(c);continue;}
        let mut edges=vec![c.start_ms,c.end_ms];
        for l in &active{edges.extend([l.0.max(c.start_ms),l.1.min(c.end_ms)]);}
        edges.sort_unstable();
        edges.dedup();
        for span in edges.windows(2){
            let mut part=BgmCue{start_ms:span[0],end_ms:span[1],..c.clone()};
            for l in &active{
                if l.0<=span[0] && span[0]<l.1 && part.volume>base.max(0.)*l.2{
                    part.volume=base.max(0.)*l.2;
                    part.reason=l.3.into();
                }
            }
            out.push(part);
        }
    }
    out
}

fn node_bgm_volume(node: &StoryNode, cartridge: &CartridgeSpec) -> f64 {
    if cartridge.bgm_volume<=0.0 {return 0.0;}
    if node.tier == BeatTier::Quote {
        cartridge.bgm_volume * 0.40
    } else if node.narration.trim().is_empty() {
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

/// All automatic effects compete for a single emphasis at a time. A cue
/// stays attached to its cause. Remove it if the interval is already owned.
fn reserve_speech(
    tl:&SolvedTimeline, prosody:Option<&VoiceProsodyProfile>, drops:&[MusicDrop],
    sfx:&mut Vec<SfxCue>, foley:&mut Vec<FoleyCue>
) {
    let total=tl.nodes.last().map_or(0,|sn|sn.node.end_ms);
    let narration=!tl.voice_path.trim().is_empty();
    let measured=prosody.filter(|p|p.duration_ms.abs_diff(total)<=50);
    let overlaps=|a:u64,b:u64,c:u64,d:u64| a<d && c<b;
    let protected:Vec<_>=tl.nodes.iter().filter_map(|sn|{
        let n=&sn.node;
        let protected=n.tier==BeatTier::Quote || n.is_breather || n.intent==DirectorIntent::EmotionalBreathe
            || n.direction.role==cinecore_ir::ShotRole::Reaction || n.shot_role()==cinecore_ir::ShotRole::Pause;
        protected.then(||(n.start_ms.saturating_sub(n.j_cut_ms),n.end_ms))
    }).chain(drops.iter().filter(|m|m.trigger_reason=="music_map_hard_stop")
            .map(|m|(m.start_ms,m.end_ms))).collect();
    let occupied=|start:u64,end:u64|protected.iter().any(|&(a,b)|overlaps(start,end,a,b));
    let mut booked=Vec::new();
    foley.retain_mut(|c|{
        let Some(sn)=tl.nodes.iter().find(|s|s.node.id==c.beat_id) else{return false;};
        let n=&sn.node;
        if sn.chosen_atom_id.is_none() || sn.needs_refill {return false;}
        match n.action_ms(){
            Ok(Some(at))=>c.start_ms=n.start_ms+at,
            Err(_)=>return false,
            Ok(None) if narration && !matches!(c.kind,crate::foley::FoleyKind::OceanWind |
                crate::foley::FoleyKind::CityTraffic | crate::foley::FoleyKind::CrowdAmbience)=>return false,
            Ok(None)=>{}
        }
        c.duration_ms=c.duration_ms.min(n.end_ms.saturating_sub(c.start_ms));
        if c.duration_ms<100 || occupied(c.start_ms,c.start_ms+c.duration_ms){return false;}
        if narration {c.volume=c.volume.min(0.065);}
        if booked.iter().any(|&(a,b)|overlaps(c.start_ms,c.start_ms+c.duration_ms,a,b)){return false;}
        if n.direction.sync.is_some(){booked.push((c.start_ms,c.start_ms+c.duration_ms));}
        true
    });
    sfx.sort_by_key(|c|(if c.kind==SfxKind::RiserTension {2} else if c.kind==SfxKind::SubBoom {0} else {1}, c.start_ms));
    let mut impacts=Vec::new();
    sfx.retain_mut(|c|{
        let Some(sn)=tl.nodes.iter().find(|s|s.node.id==c.beat_id) else{return false;};
        let n=&sn.node;
        if sn.needs_refill || n.direction.sync.is_some(){return false;}
        let riser=c.kind==SfxKind::RiserTension;
        let end_limit=if riser{total}else{n.end_ms.min(total)};
        c.duration_ms=c.duration_ms.min(end_limit.saturating_sub(c.start_ms));
        let end=c.start_ms+c.duration_ms;
        if c.duration_ms<80 || occupied(c.start_ms,end)
            || booked.iter().any(|&(a,b)|overlaps(c.start_ms,end,a,b)){return false;}
        if riser && !impacts.contains(&end){return false;}
        if narration {
            // A chart's downbeat is not proof of a reveal in spoken narration.
            if c.reason=="audiomap_drop" && !(n.is_section_start || n.intent==DirectorIntent::DramaticAction) {return false;}
            let on_voice=tl.nodes.iter().any(|s|{
                let t=&s.node;
                if t.start_ms>=end || t.end_ms<=c.start_ms || t.narration.trim().is_empty(){return false;}
                if t.word_clock_current(){return t.words.iter().any(|w|overlaps(
                    c.start_ms,end,t.start_ms+w.start_ms,t.start_ms+w.end_ms));}
                !measured.is_some_and(|p|p.pauses.iter().any(|gap|gap.start_ms<=c.start_ms && gap.end_ms>=end))
            });
            if on_voice {
                if !matches!(c.kind,SfxKind::SubBoom|SfxKind::RiserTension){return false;}
                c.volume=c.volume.min(0.09);
            } else {c.volume=c.volume.min(0.18);}
        }
        if c.kind==SfxKind::SubBoom {impacts.push(c.start_ms);}
        booked.push((c.start_ms,end));
        true
    });
    foley.retain(|f|!sfx.iter().any(|s|overlaps(f.start_ms,f.start_ms+f.duration_ms,s.start_ms,s.start_ms+s.duration_ms)));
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
    if tl.premixed {
        return SoundDesignPlan {
            project_name: tl.project_name.clone(),
            stats: AudioMixStats {
                total_duration_ms: tl.nodes.last().map_or(0, |sn| sn.node.end_ms),
                ..Default::default()
            },
            ..Default::default()
        };
    }
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();

    let mut music_drops: Vec<MusicDrop> = Vec::new();
    let mut sfx_cues: Vec<SfxCue> = Vec::new();
    let mut foley_cues: Vec<FoleyCue> = Vec::new();
    let edits=cinecore_ir::edit_decisions(tl,vault,cartridge);
    let recorded=!tl.voice_path.trim().is_empty();
    let timeline_end=tl.nodes.last().map_or(0,|s|s.node.end_ms);
    let prosody=prosody.filter(|p|p.duration_ms.abs_diff(timeline_end)<=50 && (p.voice_path.is_empty() || p.voice_path==tl.voice_path));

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

        let allow_accent=edits[idx].allow_accent;
        let is_breathe = n.is_breather || n.tier == BeatTier::Quote || sn.needs_refill
            || n.shot_role()==cinecore_ir::ShotRole::Pause || n.direction.role==cinecore_ir::ShotRole::Reaction;
        let is_comedy = n.intent == DirectorIntent::ComedyPunchline || n.comedy_silence_ms > 0;

        // 1. Check Comedy Silence Drop OR Twist / Reveal Music Drop + Riser + SubBoom
        let mut fired_impact_at_beat = false;
        if idx > 0 && is_comedy && !is_breathe && allow_accent && !tl.nodes[idx-1].node.important_audio() {
            let prev_dur = tl.nodes[idx - 1].node.duration_ms();
            let target_silence = if n.comedy_silence_ms > 0 {
                n.comedy_silence_ms
            } else {
                450
            };
            let drop_len = target_silence.max(250).min(prev_dur);
            let drop_start = n.start_ms.saturating_sub(drop_len);
            let drop = MusicDrop {
                start_ms: drop_start,
                end_ms: n.start_ms,
                target_beat_id: n.id,
                trigger_reason: "comedy_punchline_silence".into(),
            };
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
        } else if idx > 0 && !is_breathe && allow_accent {
            let cooldown_ok = last_drop_ms
                .map(|prev_t| n.start_ms >= prev_t + 18_000)
                .unwrap_or(true);
            let prev_dur = tl.nodes[idx - 1].node.duration_ms();
            if cooldown_ok && prev_dur >= 900 {
                if let Some((reason,anchor))=is_twist_or_reveal_beat(n,prev_node,prosody)
                    .and_then(|reason|reveal_anchor(n,&reason,recorded,prosody).map(|t|(reason,t)))
                    .filter(|(_,at)|at.saturating_add(180)<=n.end_ms && !tl.nodes[idx-1].node.important_audio()) {
                    let drop_len = (prev_dur / 2).clamp(500, 820);
                    let drop_start = anchor.saturating_sub(drop_len);
                    let drop = MusicDrop {
                        start_ms: drop_start,
                        end_ms: anchor,
                        target_beat_id: n.id,
                        trigger_reason: reason.clone(),
                    };
                    music_drops.push(drop);
                    last_drop_ms = Some(anchor);
                    let riser_dur = SfxKind::RiserTension.default_duration_ms().min(anchor);
                    let riser_start = anchor-riser_dur;
                    sfx_cues.push(SfxCue {
                        track: "A4_ImpactAndRiserSFX".into(),
                        kind: SfxKind::RiserTension,
                        start_ms: riser_start,
                        duration_ms: riser_dur,
                        volume: 0.34,
                        beat_id: n.id,
                        reason: format!("pre_reveal_riser ({reason})"),
                    });

                    // The word owns the impact time.
                    let boom_dur = SfxKind::SubBoom.default_duration_ms().min(dur_ms.max(400));
                    sfx_cues.push(SfxCue {
                        track: "A4_ImpactAndRiserSFX".into(),
                        kind: SfxKind::SubBoom,
                        start_ms: anchor,
                        duration_ms: boom_dur,
                        volume: 0.50,
                        beat_id: n.id,
                        reason: format!("reveal_impact_boom ({reason})"),
                    });
                    last_a4_ms = Some(anchor);
                    fired_impact_at_beat = true;
                }
            }
        }

        // 2. Title Card Opening SubBoom on A4
        if allow_accent && !recorded && !is_breathe && n.is_title_card && cartridge.show_section_titles && !fired_impact_at_beat {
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

        // 3. A3 Micro-SFX Layer (strict >= 5000ms cooldown; skipped on EmotionalBreathe)
        let a3_ok = last_a3_ms.map(|t| n.start_ms >= t + 5_000).unwrap_or(true);
        if allow_accent && !is_breathe && a3_ok && !fired_impact_at_beat {
            if (idx == 0 && n.intent == DirectorIntent::HookCuriosity)
                || (!n.overlay_elements.is_empty()
                    && matches!(
                        n.intent,
                        DirectorIntent::HookCuriosity | DirectorIntent::ExplainerStory
                    ))
            {
                sfx_cues.push(SfxCue {
                    track: "A3_TransitionSFX".into(),
                    kind: SfxKind::CuriosityDing,
                    start_ms: n.start_ms,
                    duration_ms: SfxKind::CuriosityDing.default_duration_ms().min(dur_ms.max(250)),
                    volume: 0.18,
                    beat_id: n.id,
                    reason: if idx == 0 {
                        "opening_hook_ding".into()
                    } else {
                        "overlay_emphasis_ding".into()
                    },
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
            } else if idx > 0 && tl.voice_path.is_empty()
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
                if prev_calm && cur_action && tl.voice_path.is_empty() && atom_opt.is_some_and(|a|!a.is_photo() && a.motion_energy>=0.18) {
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
        if !is_breathe && atom_opt.is_some() && foley_ok && dur_ms >= 1_200 {
            let range=atom_opt.and_then(|a|sn.playback(a,None).ok().map(|p|{
                let start=(p.start_us/1000).saturating_sub(a.start_ms);
                (start,start.saturating_add(p.duration_us.div_ceil(1000)))
            }));
            if let Some((fkind, fvol, freason)) = range.and_then(|r|match_window_foley(n,atom_opt,Some(r))) {
                let fdur = dur_ms.min(4_500);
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

    // Snap the leading edge once, before splitting A2. Hits remain attached
    // to the picture and to the end of their riser.
    if let Some(grid) = bgm_grid.filter(|_|tl.bgm_by_mood.is_empty()) {
        for md in &mut music_drops {
            if let Some(t)=snap_time_to_downbeat(md.start_ms,grid,180){
                if t<md.end_ms.saturating_sub(250){md.start_ms=t;}
            }
        }
    }
    music_drops.sort_by_key(|m|m.start_ms);

    // Stabilize BGM mood per section (or >=45s window on long single-section edits) so A2 does
    // not channel-surf across unrelated tracks every 3-7s beat. Keep short <=20s timelines responsive.
    let timeline_span_ms = tl.nodes.last().map_or(0, |sn| sn.node.end_ms);
    let mut node_mood_keys: Vec<String> = Vec::with_capacity(tl.nodes.len());
    let mood_to_key = |m: Mood| -> String {
        serde_json::to_value(m)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "neutral".to_string())
    };
    let has_named_sections = tl.nodes.iter().any(|sn| sn.node.section_number.unwrap_or(0) > 0);
    if (has_named_sections || timeline_span_ms >= 20_000) && !tl.nodes.is_empty() {
        let mut group_start = 0usize;
        while group_start < tl.nodes.len() {
            let start_sec = tl.nodes[group_start].node.section_number;
            let group_t0 = tl.nodes[group_start].node.start_ms;
            let mut group_end = group_start + 1;
            while group_end < tl.nodes.len() {
                let cur = &tl.nodes[group_end].node;
                if has_named_sections {
                    if cur.section_number != start_sec {
                        break;
                    }
                } else if cur.end_ms.saturating_sub(group_t0) > 45_000 {
                    break;
                }
                group_end += 1;
            }
            let mut dur_by_mood: HashMap<String, u64> = HashMap::new();
            let mut best_key = mood_to_key(tl.nodes[group_start].node.mood);
            let mut best_dur = 0u64;
            for sn in &tl.nodes[group_start..group_end] {
                let mk = mood_to_key(sn.node.mood);
                let acc = dur_by_mood.entry(mk.clone()).or_insert(0);
                *acc = acc.saturating_add(sn.node.duration_ms().max(1));
                if *acc > best_dur {
                    best_dur = *acc;
                    best_key = mk;
                }
            }
            for _ in group_start..group_end {
                node_mood_keys.push(best_key.clone());
            }
            group_start = group_end;
        }
    } else {
        for sn in &tl.nodes {
            node_mood_keys.push(mood_to_key(sn.node.mood));
        }
    }

    // A change of cue should outlast a passing reaction. Retain the bed
    // through incoming dialogue, even when the chapter changes underneath.
    let mut i=0;
    while i<tl.nodes.len(){
        let n=&tl.nodes[i].node;
        let mut j=i+1;
        while j<tl.nodes.len() && tl.nodes[j].node.mood==n.mood &&
            !tl.nodes[j].node.is_section_start && tl.nodes[j].node.section_number==n.section_number {j+=1;}
        let span=tl.nodes[j-1].node.end_ms.saturating_sub(n.start_ms);
        let key=mood_to_key(n.mood);
        // A deliberate incoming-sound edit on a hero beat can mark a short
        // story turn. A mood tag alone must not churn the music every cut.
        let marked_turn = n.tier == BeatTier::Hero && n.j_cut_ms > 0
            && n.j_cut_ms <= n.start_ms && tl.voice_path.trim().is_empty()
            && !n.important_audio();
        if (marked_turn || (span >= 12000 && !has_named_sections))
            && tl.bgm_by_mood.get(&key).is_some_and(|p|!p.trim().is_empty()){
            node_mood_keys[i..j].fill(key);
        }else if i>0 && span<6000 && !n.is_section_start && n.section_number==tl.nodes[i-1].node.section_number{
            let keep=node_mood_keys[i-1].clone();
            node_mood_keys[i..j].fill(keep);
        }
        i=j;
    }
    for i in 1..tl.nodes.len(){
        if tl.nodes[i].node.important_audio(){node_mood_keys[i]=node_mood_keys[i-1].clone();}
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
        let mk = node_mood_keys[idx].clone();

        if ns > cursor_ms {
            bgm_segments.push(BgmCue {
                start_ms: cursor_ms,
                end_ms: ns,
                volume: swell_vol,
                reason: "gap_music_swell".into(),
                mood_key: mk.clone(),
            });
        }

        let mut vol = node_bgm_volume(n, cartridge);
        if let Some(factor)=edits[idx].music_ceiling{vol=vol.min(cartridge.bgm_volume.max(0.)*factor);}
        if !tl.voice_path.trim().is_empty() && !n.narration.trim().is_empty() {vol=vol.min(cartridge.bgm_volume).min(0.14);}
        bgm_segments.push(BgmCue {
            start_ms:ns, end_ms:ne, volume:vol,
            reason:if n.tier==BeatTier::Quote {format!("beat_{}_quote_duck",n.id)}else{format!("beat_{}",n.id)},
            mood_key:mk,
        });
        cursor_ms = cursor_ms.max(ne);
    }

    bgm_segments=silence_spans(bgm_segments,&music_drops);
    // Coalesce contiguous BGM segments sharing the same resolved song & similar gain
    // so A2 stays a smooth bed rather than chopping every 3-7s beat boundary.
    let mut coalesced_bgm: Vec<BgmCue> = Vec::with_capacity(bgm_segments.len());
    for cue in bgm_segments {
        let resolved_cur = tl
            .bgm_by_mood
            .get(&cue.mood_key)
            .filter(|p| !p.trim().is_empty())
            .map(|s| s.trim().replace('\\', "/").to_ascii_lowercase())
            .unwrap_or_default();
        if let Some(prev) = coalesced_bgm.last_mut() {
            let resolved_prev = tl
                .bgm_by_mood
                .get(&prev.mood_key)
                .filter(|p| !p.trim().is_empty())
                .map(|s| s.trim().replace('\\', "/").to_ascii_lowercase())
                .unwrap_or_default();
            let same_song = prev.mood_key == cue.mood_key || (!resolved_cur.is_empty() && resolved_cur == resolved_prev);
            let same_silence = (prev.volume == 0.0) && (cue.volume == 0.0);
            let both_audible = prev.volume > 0.0 && cue.volume > 0.0 && (prev.volume - cue.volume).abs() < 0.025;
            if prev.end_ms == cue.start_ms && same_song && (same_silence || both_audible) {
                let d_prev = (prev.end_ms - prev.start_ms) as f64;
                let d_cur = (cue.end_ms.saturating_sub(cue.start_ms)) as f64;
                if d_prev + d_cur > 0.0 && both_audible {
                    prev.volume = (prev.volume * d_prev + cue.volume * d_cur) / (d_prev + d_cur);
                }
                prev.end_ms = cue.end_ms;
                continue;
            }
        }
        coalesced_bgm.push(cue);
    }
    bgm_segments = coalesced_bgm;

    if let Some(map) = &tl.music_structure {
        let norm_path = |p: &str| p.trim().replace('\\', "/").to_ascii_lowercase();
        let cue_matches_map = |mood_key: &str| -> bool {
            if map.path.trim().is_empty() {
                return true;
            }
            let resolved = tl
                .bgm_by_mood
                .get(mood_key)
                .filter(|p| !p.trim().is_empty())
                .map(String::as_str)
                .unwrap_or(tl.bgm_path.as_str());
            if resolved.trim().is_empty() {
                return true;
            }
            norm_path(resolved) == norm_path(&map.path)
        };

        // Split the bed at exact millisecond boundaries ONLY for cues whose song matches map.path.
        // Silence must be an explicit zero-volume clip, otherwise CapCut's gap-filler restores the music.
        for stop in &map.hard_stops {
            if stop.start_ms >= total_duration_ms { continue; }
            let mut split = Vec::new();
            let mut applied_any = false;
            for cue in bgm_segments.drain(..) {
                if cue.end_ms <= stop.start_ms || cue.start_ms >= stop.end_ms || !cue_matches_map(&cue.mood_key) {
                    split.push(cue);
                    continue;
                }
                applied_any = true;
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
            if applied_any {
                let id=tl.nodes.iter().find(|n|n.node.end_ms>stop.start_ms).map_or(0,|s|s.node.id);
                music_drops.push(MusicDrop{start_ms:stop.start_ms,end_ms:stop.end_ms.min(total_duration_ms),
                    target_beat_id:id,trigger_reason:"music_map_hard_stop".into()});
                sfx_cues.retain(|s|s.start_ms < stop.start_ms || s.start_ms>=stop.end_ms);
                foley_cues.retain(|s|s.start_ms < stop.start_ms || s.start_ms>=stop.end_ms);
            }
        }
        if let Some(drop) = map.drop_ms.filter(|&d|!recorded && d>0 && d<total_duration_ms) {
            let drop_matches = bgm_segments
                .iter()
                .find(|c| c.start_ms <= drop && c.end_ms > drop)
                .map(|c| cue_matches_map(&c.mood_key))
                .unwrap_or_else(|| tl.bgm_by_mood.is_empty());
            if drop_matches && edits.iter().zip(&tl.nodes).any(|(edit,s)|edit.allow_accent &&
                s.node.start_ms<=drop && drop<s.node.end_ms &&
                (s.chosen_atom_id.is_none() || s.node.is_section_start || s.node.tier==BeatTier::Hero || s.node.shot_role()==cinecore_ir::ShotRole::Action)) {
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
    }
    bgm_segments=protect_music(bgm_segments,tl,&edits,cartridge.bgm_volume);
    reserve_speech(tl,prosody,&music_drops,&mut sfx_cues,&mut foley_cues);
    sfx_cues.sort_by_key(|c| (c.start_ms, if c.track == "A3_TransitionSFX" { 0 } else { 1 }));

    let a3_micro_sfx = sfx_cues.iter().filter(|c| c.track == "A3_TransitionSFX").count();
    let a4_impact_risers = sfx_cues.iter().filter(|c| c.track == "A4_ImpactAndRiserSFX").count();
    let mins = (total_duration_ms as f64 / 60_000.0).max(0.01);
    let sfx_per_minute = (sfx_cues.len() as f64) / mins;
    let ambience_volume = if tl.voice_path.is_empty() { 0.04 } else { 0.0 };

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

#[cfg(test)]
mod editorial_tests {
    use super::*;
    use cinecore_ir::{SolvedNode,WordTiming};

    fn effect(kind:SfxKind,beat_id:usize,start_ms:u64,duration_ms:u64)->SfxCue{
        SfxCue{kind,beat_id,start_ms,duration_ms,volume:0.5,track:String::new(),reason:"editorial".into()}
    }
    fn script()->SolvedTimeline{
        let words=[("Đến",0),("đây",400),("bất",1200),("ngờ",1600)].into_iter()
            .map(|(word,t)|WordTiming{word:word.into(),start_ms:t,end_ms:t+250}).collect();
        SolvedTimeline{voice_path:"recording".into(),nodes:vec![
            SolvedNode{node:StoryNode{id:1,end_ms:3000,narration:"Đầu".into(),..Default::default()},chosen_atom_id:Some("a".into()),..Default::default()},
            SolvedNode{node:StoryNode{id:2,start_ms:3000,end_ms:6500,mood:Mood::Tense,narration:"Đến đây bất ngờ".into(),words,..Default::default()},
                chosen_atom_id:Some("b".into()),..Default::default()}],..Default::default()}
    }
    #[test]
    fn short_mood_change_needs_a_cue_and_must_preserve_dialogue() {
        let mut tl = script();
        tl.voice_path.clear();
        tl.bgm_by_mood.insert("neutral".into(), "a.wav".into());
        tl.bgm_by_mood.insert("tense".into(), "b.wav".into());
        tl.nodes[1].node.tier = BeatTier::Hero;
        let spec: CartridgeSpec = serde_json::from_str(r#"{"name":"test"}"#).unwrap();
        let music = |t: &SolvedTimeline| build_sound_design_plan(t, &VaultStore::default(), &spec, None)
            .bgm_segments.last().unwrap().mood_key.clone();
        assert_eq!(music(&tl), "neutral");
        tl.nodes[1].node.j_cut_ms = 500;
        assert_eq!(music(&tl), "tense");
        tl.nodes[1].node.tier = BeatTier::Quote;
        assert_eq!(music(&tl), "neutral");
    }
    #[test]
    fn editorial_music_ducks_before_dialogue_and_preserves_mutes(){
        let mut tl=script();
        tl.nodes[1].node.tier=BeatTier::Quote;
        tl.nodes[1].node.j_cut_ms=400;
        let spec:CartridgeSpec=serde_json::from_str(r#"{"name":"test"}"#).unwrap();
        let edits=cinecore_ir::edit_decisions(&tl,&VaultStore::default(),&spec);
        let cues=protect_music(vec![BgmCue{start_ms:0,end_ms:3000,volume:0.2,..Default::default()},
            BgmCue{start_ms:3000,end_ms:6600,volume:0.,..Default::default()}],&tl,&edits,0.2);
        assert_eq!(cues[0].end_ms,2480);
        assert!((cues[1].volume-0.08).abs()<1e-6);
        assert_eq!(cues[2].volume,0.);
        assert!(cues.windows(2).all(|p|p[0].end_ms==p[1].start_ms));
    }
    #[test]
    fn editorial_reveal_is_bound_to_the_word_and_the_music_recovers_after_it(){
        let mut tl=script();
        let reason=is_twist_or_reveal_beat(&tl.nodes[1].node,None,None).unwrap();
        let at=reveal_anchor(&tl.nodes[1].node,&reason,true,None);
        assert_eq!(at,Some(4200));
        let drop=MusicDrop{start_ms:3400,end_ms:4200,target_beat_id:2,trigger_reason:reason.clone()};
        let spans=silence_spans(vec![BgmCue{start_ms:3000,end_ms:6500,volume:0.12,..Default::default()}],&[drop]);
        assert_eq!(spans.iter().map(|s|(s.start_ms,s.end_ms,s.volume)).collect::<Vec<_>>(),
            vec![(3000,3400,0.12),(3400,4200,0.0),(4200,6500,0.12)]);
        tl.nodes[1].node.words.clear();
        assert_eq!(reveal_anchor(&tl.nodes[1].node,&reason,true,None),None);
    }

    #[test]
    fn editorial_j_cut_protects_speech_including_effect_tails_and_unpaired_risers(){
        let mut tl=script();
        tl.nodes[1].node.tier=BeatTier::Quote;
        tl.nodes[1].node.j_cut_ms=350;
        let mut sfx=vec![effect(SfxKind::SubBoom,1,2540,380),effect(SfxKind::RiserTension,1,1740,800),
            effect(SfxKind::SubBoom,2,3200,300),effect(SfxKind::WhooshFast,1,100,300)];
        let mut foley=vec![FoleyCue{kind:crate::foley::FoleyKind::OceanWind,start_ms:2500,
            duration_ms:700,volume:0.1,beat_id:1,reason:"ambient".into()}];
        reserve_speech(&tl,None,&[],&mut sfx,&mut foley);
        assert!(sfx.is_empty() && foley.is_empty());
    }

    #[test]
    fn editorial_emphases_do_not_stack_or_override_a_mute(){
        let tl=script();
        let mut sfx=vec![effect(SfxKind::WhooshDeep,2,3800,540),effect(SfxKind::SubBoom,2,4200,750),
            effect(SfxKind::SubBoom,2,4250,500),effect(SfxKind::RiserTension,2,3400,800)];
        reserve_speech(&tl,None,&[],&mut sfx,&mut Vec::new());
        assert_eq!(sfx.len(),2);
        assert_eq!(sfx[0].start_ms,sfx[1].start_ms+sfx[1].duration_ms);
        assert!(sfx[0].volume<=0.09);
        let spec:CartridgeSpec=serde_json::from_str(r#"{"name":"mute","bgm_volume":0}"#).unwrap();
        assert_eq!(node_bgm_volume(&tl.nodes[1].node,&spec),0.0);
    }
}

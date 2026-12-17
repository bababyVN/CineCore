//! Opt-in timing changes preserve total narration duration and author locks.
use crate::{BeatTier, DirectorBlueprint, Energy, StoryNode, TimelineMode};
use anyhow::{ensure, Result};

fn flexible(n: &StoryNode) -> bool {
    n.tier == BeatTier::Broll
        && n.direction.is_empty()
        && n.pinned_atom_id.is_none()
        && n.words.is_empty()
        && n.overlay_elements.is_empty()
        && !n.is_breather
        && n.required_source_id.is_none()
        && n.required_scene_id.is_none()
        && !n.is_title_card
        && n.channel != "gfx"
        && n.gfx_html_path.is_empty()
        && n.pre_pause_ms == 0
        && n.post_pause_ms == 0
        && n.j_cut_ms == 0
}

fn compatible_cues(a: &StoryNode, b: &StoryNode) -> bool {
    a.visual_cue.trim() == b.visual_cue.trim()
        && a.visual_subtext.trim() == b.visual_subtext.trim()
        && a.search_queries.is_empty() && b.search_queries.is_empty()
        && a.required_phase == b.required_phase
        && a.required_characters == b.required_characters
        && a.visual_block_id == b.visual_block_id
}

/// With no measured timings, partition whole words using the same rounded
/// boundary on both sides. Avoid repeating the entire search text on each cut.
fn assign_phrase(shot: &mut StoryNode, original: &StoryNode) {
    if original.duration_ms() == 0 || shot.duration_ms() == original.duration_ms() {
        return;
    }
    let words: Vec<_> = original.narration.split_whitespace().collect();
    let index = |t: u64| {
        let len = original.duration_ms();
        ((t.saturating_sub(original.start_ms) * words.len() as u64 + len / 2) / len) as usize
    };
    shot.narration = words[index(shot.start_ms)..index(shot.end_ms)].join(" ");
    if shot.effective_cue().trim().is_empty() {
        shot.visual_cue = original.effective_cue();
    }
}

/// Materialize declared VO gaps as picture holds with room for room tone.
/// Never accept an undeclared gap or overlap as a breather.
pub fn arrange(bp: &mut DirectorBlueprint) -> Result<()> {
    arrange_with_options(bp, false)
}

/// Arrange timeline pacing with optional music-free idea pacing (merges tiny <1.1s fragments & splits >6.5s narration beats).
pub fn arrange_with_options(bp: &mut DirectorBlueprint, auto_pace: bool) -> Result<()> {
    let protected:std::collections::HashSet<_>=bp.nodes.iter().filter_map(|n|n.direction.cause_beat).collect();
    let flexible=|n:&StoryNode| !protected.contains(&n.id) && flexible(n);
    if let Some(map) = &bp.music_structure {
        map.validate()?;
    }
    let mut previous = 0;
    for b in &bp.breather_blocks {
        ensure!(
            b.start_ms >= previous && (1000..=7500).contains(&b.end_ms.saturating_sub(b.start_ms)),
            "Breathers must be sorted, disjoint and 1000..7500 ms"
        );
        previous = b.end_ms;
        if bp.timeline_mode == TimelineMode::DialogueMontage {
            ensure!(
                bp.nodes
                    .iter()
                    .any(|n| n.is_breather && n.start_ms == b.start_ms && n.end_ms == b.end_ms),
                "Unmatched montage breather"
            );
            continue;
        }
        let i = bp
            .nodes
            .windows(2)
            .position(|p| p[0].end_ms == b.start_ms && p[1].start_ms == b.end_ms)
            .ok_or_else(|| {
                anyhow::anyhow!("Breather must match a gap between adjacent VO nodes")
            })?;
        bp.nodes[i].end_ms = b.end_ms;
        bp.nodes[i].post_pause_ms += b.end_ms - b.start_ms;
    }
    if bp.timeline_mode!=TimelineMode::DialogueMontage && (!bp.voice_path.trim().is_empty() || bp.premixed) {
        if auto_pace {pace_recording(bp,&protected)?;}
        return Ok(());
    }
    let Some(map) = bp.music_structure.clone() else {
        if auto_pace && bp.timeline_mode != TimelineMode::DialogueMontage {
            apply_idea_auto_pace(bp,&protected)?;
        }
        return Ok(());
    };
    let map = &map;
    if bp.timeline_mode == TimelineMode::DialogueMontage {
        return Ok(());
    }
    let mut next_id = bp.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    let total = bp.nodes.last().map(|n| n.end_ms).unwrap_or_default();
    let mut chapter = 1u32;
    let mut result: Vec<StoryNode> = Vec::new();
    for mut n in bp.nodes.drain(..) {
        if total >= 1_200_000
            && n.start_ms >= chapter as u64 * 360_000
            && n.section_number.is_none()
        {
            chapter += 1;
            n.is_section_start = true;
            n.section_number = Some(chapter);
            n.section_title = format!("Chapter {chapter}");
        }
        if flexible(&n) && !n.is_section_start {
            if let Some(p) = result.last_mut() {
                let same_idea =
                    p.visual_block_id.is_some() && p.visual_block_id == n.visual_block_id;
                if flexible(p)
                    && same_idea
                    && compatible_cues(p, &n)
                    && p.end_ms == n.start_ms
                    && p.media_mode == n.media_mode
                    && p.required_scope == n.required_scope
                    && p.required_phase == n.required_phase
                    && p.required_characters == n.required_characters
                    && p.search_queries.is_empty()
                    && n.search_queries.is_empty()
                    && p.visual_subtext.is_empty()
                    && n.visual_subtext.is_empty()
                    && map.at(p.start_ms).is_some_and(|phase| {
                        phase.level == Energy::Low
                            && n.end_ms <= phase.end_ms
                            && n.end_ms - p.start_ms <= phase.target_shot_ms[1]
                    })
                {
                    p.end_ms = n.end_ms;
                    p.narration.push(' ');
                    p.narration.push_str(&n.narration);
                    continue;
                }
            }
        }
        if !flexible(&n) {
            result.push(n);
            continue;
        }
        let original_end = n.end_ms;
        let mut cursor = n.start_ms;
        while cursor < original_end {
            let mut end = original_end;
            if let Some(phase) = map.at(cursor) {
                let [min, max] = phase.target_shot_ms;
                let limit = original_end.min(phase.end_ms);
                if matches!(phase.level, Energy::Climax | Energy::Rolling) && limit - cursor > max {
                    let count = (limit - cursor).div_ceil(max.max(700));
                    let target = cursor + (limit - cursor) / count;
                    end = map
                        .beats_ms
                        .iter()
                        .copied()
                        .filter(|b| {
                            *b >= cursor + min.max(700)
                                && *b <= cursor + max
                                && *b + min.max(700) <= limit
                        })
                        .min_by_key(|b| b.abs_diff(target))
                        .unwrap_or(target);
                } else {
                    end = limit;
                }
            }
            if end - cursor < 500 || original_end - end < 500 {
                end = original_end;
            }
            let mut shot = n.clone();
            shot.start_ms = cursor;
            shot.end_ms = end;
            if cursor != n.start_ms {
                next_id = next_id
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("Beat ID overflow"))?;
                shot.id = next_id;
                shot.is_section_start = false;
                shot.is_hook = false;
                shot.lower_third_label.clear();
            }
            assign_phrase(&mut shot, &n);
            result.push(shot);
            cursor = end;
        }
    }
    bp.nodes = result;
    Ok(())
}

// Keep absolute speech timestamps. Consider only real markers inside a
// measured pause. A marker belonging to another music bed is irrelevant.
fn phrase_cut(bp:&DirectorBlueprint,n:&StoryNode,left:u64,right:u64)->(u64,u64){
    let middle=left+(right-left)/2;
    let fallback=(middle,180);
    let Some(map)=bp.music_structure.as_ref() else{return fallback;};
    let key=|p:&str|p.trim().replace('\\',"/").to_lowercase();
    if bp.premixed || !map.is_rhythmic || right-left<100 || !bp.bgm_by_mood.is_empty()
        || (!map.path.is_empty() && key(&map.path)!=key(&bp.bgm_path)){return fallback;}
    let lo=n.start_ms+(left+40).max(middle.saturating_sub(160));
    let hi=n.start_ms+(right-40).min(middle.saturating_add(160));
    for (grid,cost) in [(&map.phrases_ms,0),(&map.downbeats_ms,35),(&map.beats_ms,95)]{
        let i=grid.partition_point(|&v|v<lo);
        if let Some(&at)=grid[i..].iter().take_while(|&&v|v<=hi)
            .filter(|&&v|!map.hard_stops.iter().any(|s|s.start_ms<=v && v<s.end_ms))
            .min_by_key(|&&v|v.abs_diff(n.start_ms+middle)){
            return (at-n.start_ms,cost);
        }
    }
    fallback
}

/// A fixed recording is partitioned only at measured gaps between phrases.
/// Music may favor one admissible boundary without moving the spoken word.
fn pace_recording(bp:&mut DirectorBlueprint,protected:&std::collections::HashSet<usize>)->Result<()> {
    let mut next=bp.nodes.iter().map(|n|n.id).max().unwrap_or(0);
    let mut result=Vec::with_capacity(bp.nodes.len());
    for original in &bp.nodes {
        let n=original;
        let fixed=protected.contains(&n.id) || n.tier!=BeatTier::Broll || !n.direction.is_empty() || n.pinned_atom_id.is_some()
            || n.is_section_start || n.is_title_card || n.is_breather || n.j_cut_ms>0 || n.speed>0.05
            || n.pre_pause_ms>0 || n.post_pause_ms>0 || n.required_source_id.is_some() || n.required_scene_id.is_some()
            || !n.required_characters.is_empty() || n.required_scope.is_some() || n.required_phase.is_some()
            || n.channel.eq_ignore_ascii_case("gfx") || !n.overlay_elements.is_empty() || !n.gfx_html_path.is_empty()
            || !n.search_queries.is_empty() || !n.visual_subtext.trim().is_empty()
            || (!n.visual_cue.trim().is_empty() && n.visual_cue.trim()!=n.narration.trim());
        let text:Vec<_>=n.narration.split_whitespace().collect();
        let (target,max_hold)=match n.mood{
            crate::Mood::Action|crate::Mood::Upbeat=>(2900,4800),
            crate::Mood::Tense=>(3350,5500),
            crate::Mood::Reflective|crate::Mood::Nostalgic|crate::Mood::Sad=>(5400,7800),
            _=>(4100,6500),
        };
        if fixed || n.important_audio() || n.duration_ms()<=max_hold || !n.word_clock_current() || text.len()!=n.words.len()
            || !text.iter().zip(&n.words).all(|(w,t)|crate::same_label(w,&t.word)) {
            result.push(n.clone());continue;
        }
        let mut cursor=0u64;
        let mut first=0;
        while first<text.len(){
            let mut boundary=None;
            if n.duration_ms()-cursor>max_hold {
                for i in first+1..text.len() {
                    let left=&n.words[i-1];let right=&n.words[i];
                    if right.start_ms<left.end_ms {continue;}
                    let pause=right.start_ms-left.end_ms;
                    let punct=text[i-1].trim_end_matches(['"','”','»','\'']).ends_with(['.','?','!','。','！','？',';',':']);
                    if !punct && pause<240{continue;}
                    let (cut,music_cost)=phrase_cut(bp,n,left.end_ms,right.start_ms);
                    if cut<cursor+1700 || n.duration_ms()-cut<1700 {continue;}
                    // No overlapping word elsewhere in the phrase may span the cut.
                    if n.words[first..i].iter().any(|w|w.end_ms>cut){continue;}
                    let cost=(cut-cursor).abs_diff(target) + if punct {0}else{600} + music_cost;
                    if boundary.is_none_or(|(best,_,_)| cost<best){boundary=Some((cost,i,cut));}
                }
            }
            let (_,last,end)=boundary.unwrap_or((0,text.len(),n.duration_ms()));
            let mut part=n.clone();
            if first>0 {
                next=next.checked_add(1).ok_or_else(||anyhow::anyhow!("Beat ID overflow"))?;
                part.id=next;
                part.is_hook=false;
                part.lower_third_label.clear();
            }
            if first>0 || last<text.len() {
                part.start_ms=n.start_ms+cursor;
                part.end_ms=n.start_ms+end;
                part.narration=text[first..last].join(" ");
                part.visual_cue=part.narration.clone();
                part.words=n.words[first..last].to_vec();
                for w in &mut part.words{w.start_ms-=cursor;w.end_ms-=cursor;}
            }
            result.push(part);
            cursor=end;
            first=last;
        }
    }
    bp.nodes=result;
    Ok(())
}

fn apply_idea_auto_pace(bp: &mut DirectorBlueprint, protected:&std::collections::HashSet<usize>) -> Result<()> {
    let flexible=|n:&StoryNode| !protected.contains(&n.id) && flexible(n);
    let mut next_id = bp.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    let mut merged: Vec<StoryNode> = Vec::with_capacity(bp.nodes.len());
    for n in bp.nodes.drain(..) {
        if flexible(&n) && !n.is_section_start && n.duration_ms() < 1100 {
            if let Some(prev) = merged.last_mut() {
                let same_idea = prev.visual_block_id.is_some()
                    && prev.visual_block_id == n.visual_block_id;
                if flexible(prev)
                    && (same_idea || prev.mood == n.mood)
                    && compatible_cues(prev, &n)
                    && prev.end_ms == n.start_ms
                    && prev.media_mode == n.media_mode
                    && prev.required_scope == n.required_scope
                    && n.end_ms.saturating_sub(prev.start_ms) <= 4200
                {
                    prev.end_ms = n.end_ms;
                    if !n.narration.trim().is_empty() {
                        if !prev.narration.is_empty() {
                            prev.narration.push(' ');
                        }
                        prev.narration.push_str(n.narration.trim());
                    }
                    continue;
                }
            }
        }
        merged.push(n);
    }

    let mut out: Vec<StoryNode> = Vec::with_capacity(merged.len() + 8);
    for n in merged {
        let dur = n.duration_ms();
        if flexible(&n) && dur > 6500 {
            let parts = dur.div_ceil(3800).clamp(2, 4);
            let step = dur / parts;
            let mut cur = n.start_ms;
            for i in 0..parts {
                let end = if i + 1 == parts { n.end_ms } else { cur + step };
                let mut shot = n.clone();
                shot.start_ms = cur;
                shot.end_ms = end;
                if i > 0 {
                    next_id = next_id.saturating_add(1);
                    shot.id = next_id;
                    shot.is_section_start = false;
                    shot.is_hook = false;
                    shot.lower_third_label.clear();
                }
                assign_phrase(&mut shot, &n);
                out.push(shot);
                cur = end;
            }
        } else {
            out.push(n);
        }
    }
    bp.nodes = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BreatherBlock, MusicStructureMap};
    #[test]
    fn editorial_downbeat_fits_between_words_and_respects_the_music_source(){
        let mut bp=DirectorBlueprint{bgm_path:"score".into(),music_structure:Some(MusicStructureMap{
            path:"score".into(),is_rhythmic:true,downbeats_ms:vec![4000,4210,4510],beats_ms:vec![4250],..Default::default()
        }),..Default::default()};
        let n=StoryNode{start_ms:1000,..Default::default()};
        assert_eq!(phrase_cut(&bp,&n,3000,3500).0,3210);
        bp.bgm_path="another".into();
        assert_eq!(phrase_cut(&bp,&n,3000,3500).0,3250);
        bp.bgm_path="score".into();
        assert_eq!(phrase_cut(&bp,&n,3190,3230).0,3210);
    }

    #[test]
    fn editorial_measured_pacing_carries_every_word_and_never_cuts_inside_speech() {
        let mut bp=DirectorBlueprint{voice_path:"recording".into(),nodes:vec![StoryNode{id:12,end_ms:8500,
            narration:"Chờ đợi. Đi thôi.".into(),..Default::default()}],..Default::default()};
        arrange_with_options(&mut bp,true).unwrap();
        assert_eq!(bp.nodes.len(),1);
        let times=vec![("Chờ",200,2100),("đợi.",2150,3800),("Đi",4300,6200),("thôi.",6300,8000)];
        bp.nodes[0].words=times.iter().map(|&(word,start_ms,end_ms)|crate::WordTiming{word:word.into(),start_ms,end_ms}).collect();
        arrange_with_options(&mut bp,true).unwrap();
        assert_eq!(bp.nodes.len(),2);
        assert_eq!((bp.nodes[0].end_ms,bp.nodes[1].start_ms),(4050,4050));
        assert_eq!(bp.nodes[1].visual_cue,"Đi thôi.");
        let after:Vec<_>=bp.nodes.iter().flat_map(|n|n.words.iter().map(|w|(w.word.as_str(),n.start_ms+w.start_ms,n.start_ms+w.end_ms))).collect();
        assert_eq!(after,times);
        assert!(bp.nodes.iter().all(|n|n.word_clock_current()));
    }

    #[test]
    fn explicit_silence_extends_only_picture() {
        let mut bp = DirectorBlueprint {
            nodes: vec![
                StoryNode {
                    id: 1,
                    end_ms: 2000,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    start_ms: 3500,
                    end_ms: 4800,
                    ..Default::default()
                },
            ],
            breather_blocks: vec![BreatherBlock {
                start_ms: 2000,
                end_ms: 3500,
                reason: "turn".into(),
            }],
            ..Default::default()
        };
        arrange(&mut bp).unwrap();
        assert_eq!(bp.nodes[0].post_pause_ms, 1500);
        assert_eq!(bp.nodes[0].end_ms, bp.nodes[1].start_ms);
        bp.breather_blocks[0].end_ms = 2950;
        assert!(arrange(&mut bp).is_err());
    }
    #[test]
    fn splits_climax_and_preserves_quote_and_duration() {
        let map: MusicStructureMap = serde_json::from_str(
            r#"{"duration_ms":9000,"energy_phases":[
            {"start_ms":0,"end_ms":9000,"level":"climax","target_shot_ms":[700,1400]}]}"#,
        )
        .unwrap();
        let mut bp = DirectorBlueprint {
            music_structure: Some(map),
            nodes: vec![
                StoryNode {
                    id: 1,
                    end_ms: 4200,
                    ..Default::default()
                },
                StoryNode {
                    id: 2,
                    tier: BeatTier::Quote,
                    start_ms: 4200,
                    end_ms: 9000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        arrange(&mut bp).unwrap();
        assert_eq!(bp.nodes.len(), 4);
        assert_eq!(bp.nodes[0].duration_ms(), 1400);
        assert_eq!(bp.nodes[3].duration_ms(), 4800);
    }
    #[test]
    fn idea_auto_pace_splits_long_and_merges_tiny_broll() {
        let mut bp = DirectorBlueprint {
            nodes: vec![
                StoryNode { id: 1, start_ms: 0, end_ms: 900, narration: "Tiny one".into(), ..Default::default() },
                StoryNode { id: 2, start_ms: 900, end_ms: 1700, narration: "Tiny two".into(), ..Default::default() },
                StoryNode { id: 3, start_ms: 1700, end_ms: 9500, narration: "Long narration explaining an investigative timeline".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        arrange_with_options(&mut bp, true).unwrap();
        assert_eq!(bp.nodes[0].start_ms, 0);
        assert_eq!(bp.nodes[0].end_ms, 1700);
        assert_eq!(bp.nodes.last().unwrap().end_ms, 9500);
        assert!(bp.nodes.len() >= 3);
    }
}

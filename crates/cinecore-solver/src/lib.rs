mod coverage;
mod placement;
use placement::Placement;
pub mod rerank;
pub mod subshot_trim;
pub use rerank::{collect_diverse_top_candidates, compute_visual_subtext_bonus};
pub use subshot_trim::{compute_sliding_in_offset_ms, refine_solved_cuts_with_video_read};

use anyhow::Result;
use cinecore_ir::{
    BeatTier, CartridgeSpec, DirectorBlueprint, DirectorIntent, MediaAtom, MediaMode, Mood,
    ShotSize, SolvedNode, SolvedTimeline, SpeedProfile, StoryNode, VaultStore, VideoDigest,
    VisualStrategy,
};
use std::collections::HashSet;

pub fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn phash_hamming(a: &str, b: &str) -> u32 {
    if a.is_empty() || b.is_empty() {
        return 64;
    }
    match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
        (Ok(va), Ok(vb)) => (va ^ vb).count_ones(),
        _ => 64,
    }
}

fn word_set(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect()
}

fn motion_mood_score(mood: Mood, motion: f32) -> f64 {
    match mood {
        Mood::Reflective | Mood::Nostalgic | Mood::Warm | Mood::Sad => {
            (1.0 - (motion as f64 * 4.5).min(1.0)).max(0.0)
        }
        Mood::Tense | Mood::Action | Mood::Upbeat => (motion as f64 * 5.0).min(1.0),
        Mood::Neutral | Mood::Funny | Mood::Curious => 0.4,
    }
}

fn mood_vibe_affinity(mood: Mood, vibes: &[String]) -> f64 {
    if vibes.is_empty() {
        return 0.0;
    }
    let has = |keys: &[&str]| {
        vibes.iter().any(|v| {
            let vl = v.to_ascii_lowercase();
            keys.iter().any(|k| vl.contains(k))
        })
    };
    match mood {
        Mood::Tense => {
            if has(&["tense", "suspense", "shock", "horror", "dramatic"]) {
                4.5
            } else if has(&["funny", "joyful", "absurd"]) {
                -4.0
            } else {
                0.0
            }
        }
        Mood::Sad => {
            if has(&["sad", "melancholic", "calm", "reflective"]) {
                4.5
            } else if has(&["funny", "joyful", "absurd"]) {
                -4.0
            } else {
                0.0
            }
        }
        Mood::Funny => {
            if has(&["funny", "absurd", "joyful"]) {
                4.5
            } else if has(&["sad", "horror", "melancholic", "tense"]) {
                -4.0
            } else {
                0.0
            }
        }
        Mood::Curious => {
            if has(&["curious", "mysterious", "informative", "tense"]) {
                4.5
            } else {
                0.0
            }
        }
        Mood::Upbeat | Mood::Warm => {
            if has(&["joyful", "warm", "funny", "calm"]) {
                4.5
            } else if has(&["horror", "shock", "sad", "melancholic"]) {
                -4.0
            } else {
                0.0
            }
        }
        Mood::Action => {
            if has(&["epic", "dramatic", "tense", "shock"]) {
                4.5
            } else if has(&["calm", "sad"]) {
                -2.5
            } else {
                0.0
            }
        }
        Mood::Reflective | Mood::Nostalgic => {
            if has(&["calm", "reflective", "sad", "warm"]) {
                4.5
            } else if has(&["shock", "horror", "funny"]) {
                -3.5
            } else {
                0.0
            }
        }
        Mood::Neutral => 0.0,
    }
}

/// Score one StoryNode against one MediaAtom using CartridgeSpec rules + optional Whole-Video Digest.
pub fn score_unary(
    node: &StoryNode,
    node_emb: Option<&[f32]>,
    atom: &MediaAtom,
    cartridge: &CartridgeSpec,
) -> Option<(f64, String)> {
    score_unary_with_digest(node, node_emb, atom, None, cartridge)
}

/// Full 5D scoring combining SigLIP2 visual similarity, SRT/transcript overlap, VideoDigest whole-source context,
/// Emotion/Vibe alignment, Footage-Type editorial guardrails, and Camera/Aesthetic quality.
pub fn score_unary_with_digest(
    node: &StoryNode,
    node_emb: Option<&[f32]>,
    atom: &MediaAtom,
    digest: Option<&VideoDigest>,
    cartridge: &CartridgeSpec,
) -> Option<(f64, String)> {
    let evidence=coverage::measure(node,node_emb,atom);
    score_with_evidence(node,node_emb,atom,digest,cartridge,&evidence)
}

fn score_with_evidence(
    node: &StoryNode,
    node_emb: Option<&[f32]>,
    atom: &MediaAtom,
    digest: Option<&VideoDigest>,
    cartridge: &CartridgeSpec,
    evidence: &coverage::Evidence,
) -> Option<(f64, String)> {
    if !node.accepts_take(atom) || !node.cast_matches(atom) {
        return None;
    }
    if node.pinned_atom_id.as_ref().is_some_and(|pin|pin!=&atom.atom_id) { return None; }
    if !atom.is_photo() && atom.width > 0 && atom.height > 0 && atom.width.min(atom.height) < 240 {
        return None;
    }

    let mut score = 0.0f64;

    // 1. 3-Vector Hybrid Recall: v_visual + neighbor v_temporal + calibrated v_story
    let vis_sim = evidence.similarity.unwrap_or(0.0);
    let sim = vis_sim;
    let has_emb = evidence.similarity.is_some();
    // Style can sort an offline shortlist. Only measured evidence can clear review.
    let style_eligible = !has_emb || node.explicit_evidence() || vis_sim>=0.065;
    let temp_sim = if has_emb && !atom.temporal_embedding.is_empty() {
        node_emb.map(|ne| cosine_sim(ne, &atom.temporal_embedding) as f64).unwrap_or(vis_sim)
    } else {
        vis_sim
    };
    let visual_temporal_sim = 0.70 * vis_sim + 0.30 * temp_sim;
    let story_bonus = if has_emb && style_eligible && !atom.story_embedding.is_empty() {
        let story_raw = node_emb.map(|ne| cosine_sim(ne, &atom.story_embedding) as f64).unwrap_or(0.0);
        let story_aligned = ((story_raw - 0.55) / 0.35).clamp(0.0, 1.0) * 0.14;
        story_aligned * (cartridge.semantic_weight * 0.65)
    } else {
        0.0
    };
    score += visual_temporal_sim * (cartridge.semantic_weight * 1.5) + story_bonus;
    if has_emb && node.required_scene_id.is_none() && node.required_source_id.is_none() {
        if vis_sim < 0.02 {
            score -= 22.0;
        } else if vis_sim < 0.05 {
            score -= 12.0;
        } else if vis_sim < 0.08 {
            score -= 5.0;
        }
    }

    // 1b. Soft Scene & Character affinity (soft guide, never a visual prison)
    if !node.preferred_scene_ids.is_empty() {
        if !atom.scene_id.is_empty() && node.preferred_scene_ids.iter().any(|s| s == &atom.scene_id) {
            if style_eligible || sim >= 0.055 {
                score += 6.5;
            } else {
                score += 1.0;
            }
        } else {
            score -= 2.0;
        }
    }
    if !node.required_characters.is_empty() {

        let ch_hits = node
            .required_characters
            .iter()
            .filter(|rc| {
                atom.characters.iter().any(|c| cinecore_ir::same_label(c,rc)) || atom.observed_throughout(rc)
            })
            .count();
        if ch_hits > 0 {
            score += (ch_hits as f64 * 8.0).min(16.0);
        } else {
            score -= 4.0;
        }
    }

    // 2. Whisper/SRT per-atom transcript + audio tags + OCR + capped scene-level caption overlap
    let cue_text_for_strategy = if node.visual_strategy != VisualStrategy::Literal {
        let cue = if !node.visual_subtext.trim().is_empty() {
            node.visual_subtext.trim()
        } else {
            node.visual_cue.trim()
        };
        if cue.is_empty() {
            String::new()
        } else {
            format!("{} {}", cue, node.quote_keywords.join(" "))
        }
    } else {
        format!("{} {}", node.effective_cue(), node.quote_keywords.join(" "))
    };
    let cue_words = word_set(&cue_text_for_strategy);
    let local_read=if atom.story_samples.is_empty(){None}else{
        let p=Placement::for_take(node,atom,evidence.window.as_ref().map(|w|w.offset_ms)).ok()?;
        let r=node.read_range(atom,p.offset_ms,p.offset_ms.saturating_add((p.end_us-p.start_us).div_ceil(1000)));
        if r.tone.is_some() || r.performance.is_some(){Some(r)}else{None}
    };
    if let Some(r)=&local_read{
        if r.adjustment<0. || (has_emb && vis_sim>=node.similarity_floor()) || node.explicit_evidence(){score+=r.adjustment;}
    }
    let sound=if atom.is_photo() || (atom.audio_spans.is_empty() && atom.dialogue_spans.is_empty() && atom.audio_tags.is_empty() && atom.transcript.is_empty()) {
        cinecore_ir::SoundWindow::default()
    }else{
    let placement=Placement::for_take(node,atom,evidence.window.as_ref().map(|w|w.offset_ms)).ok()?;
    let length=(placement.end_us-placement.start_us).div_ceil(1000);
    let sound=atom.sound_window(placement.offset_ms,placement.offset_ms.saturating_add(length));
    if node.tier==BeatTier::Quote && sound.measured_ms>0 {
        if (sound.measured_ms>=length && sound.quiet_ms==sound.measured_ms) ||
            atom.silent_line(placement.offset_ms,placement.offset_ms.saturating_add(length)){return None;}
        score-=3.0*sound.clipped_ms as f64/sound.measured_ms as f64;
    }
    sound
    };
    let spoken_words = word_set(&format!(
        "{} {} {} {}",
        sound.transcript,
        atom.dense_labels.join(" "),
        atom.ocr_text,
        sound.tags.join(" "),
    ));
    let transcript_overlap = cue_words.intersection(&spoken_words).count() as f64;
    score += (transcript_overlap * cartridge.transcript_weight).min(6.0);

    let caption_words = word_set(&format!("{} {}", atom.action_caption, atom.ocr_text));
    let caption_overlap = cue_words.intersection(&caption_words).count() as f64;
    score += (caption_overlap * (cartridge.transcript_weight * 0.45)).min(3.0);

    let meta_words = word_set(&format!("{} {}", atom.source_title, atom.tags.join(" ")));
    let meta_overlap = (cue_words.intersection(&meta_words).count() as f64).min(2.0);
    score += meta_overlap * (cartridge.transcript_weight * 0.25);

    // 2c. Pool-then-Bind PackAffinityBonus (+1.5) & Object-Level Vision Match (GroundingDINO detected_objects)
    let mut pack_obj_tag = String::new();
    if let Some(pid) = &node.pack_id {
        if !pid.trim().is_empty()
            && atom
                .origin_packs
                .iter()
                .any(|p| p.eq_ignore_ascii_case(pid))
        {
            score += 1.5;
            pack_obj_tag.push_str(" | PackFit");
        }
    }
    if style_eligible && !atom.detected_objects.is_empty() && !cue_words.is_empty() {
        let mut matched_labels: HashSet<String> = HashSet::new();
        for obj in &atom.detected_objects {
            if obj.score < 0.25 {
                continue;
            }
            let lbl_low = obj.label.trim().to_ascii_lowercase();
            if lbl_low.is_empty() {
                continue;
            }
            if word_set(&lbl_low).intersection(&cue_words).next().is_some() {
                matched_labels.insert(lbl_low);
            }
        }
        if !matched_labels.is_empty() {
            let bonus = (matched_labels.len() as f64 * 1.5).min(3.0);
            score += bonus;
            pack_obj_tag.push_str(" | ObjMatch");
        }
    }

    // 3. Motion energy vs Mood alignment (respect visual_mood override for Metaphor / IronicContrast)
    let eff_mood = if node.visual_strategy != VisualStrategy::Literal {
        node.visual_mood.unwrap_or(node.mood)
    } else {
        node.mood
    };
    let m_fit = motion_mood_score(eff_mood, atom.motion_energy);
    score += m_fit * cartridge.motion_match_weight;
    score += rerank::compute_visual_subtext_bonus(node, atom);

    // 4. Lip-flap rule: avoid talking heads on B-roll when clean non-talking visuals exist
    match node.tier {
        BeatTier::Broll if cartridge.forbid_lip_flap_on_broll && atom.has_lip_flap => {
            score -= 4.2;
        }
        BeatTier::Quote if sound.speech_ms>0 || sound.tags.contains(&"dialogue_active") => {
            score += 5.0;
        }
        _ => {}
    }

    // 5. Phase affinity (explicit THEN vs NOW phase lock + Photo bonus)
    if let Some(req_phase) = &node.required_phase {
        if &atom.phase == req_phase {
            score += 8.0;
        } else {
            score -= 12.0;
        }
    } else if node.media_mode == MediaMode::Photo && atom.phase == "now" {
        score += 2.0;
    }

    // 6. Clean frame & moving footage preference
    if atom.has_corner_bug {
        score -= if atom.crop_zoom > 1.01 { 0.15 } else { 0.35 };
    }
    if atom.overlay_cropped_out {
        // Smart Safe-Zoom + Directional Pan cleanly pushes edge overlays off-frame;
        // apply only a subtle tie-breaker so uncropped native footage still wins ties.
        score -= 0.25 * (atom.crop_zoom as f64 - 1.0).clamp(0.0, 0.85);
    } else {
        if atom.has_burned_subs {
            score -= 4.5;
        }
        if atom.has_streamer_pip {
            score -= 5.5;
        }
    }
    if node.media_mode == MediaMode::Auto {
        if !atom.is_photo() {
            score += 2.2;
        } else if node.duration_ms() > 7500 {
            score -= 3.0;
        } else if node.duration_ms() > 5000 {
            score -= 1.8;
        }
    }
    if !atom.is_photo() && atom.width > 0 && atom.height > 0 {
        let short_side = atom.width.min(atom.height);
        let res_pen = if short_side >= 1080 {
            0.0
        } else if short_side >= 720 {
            -0.35
        } else if short_side >= 480 {
            -0.90
        } else if short_side >= 360 {
            -1.80
        } else {
            -3.00
        };
        score += res_pen;
    }

    // 7. CineCore 5.0 5-Dimensional SceneCard + Whole-Video Digest + Emotion + Footage-Type Scoring
    let mut intent_tag = String::new();
    let mut ctx_blob = String::new();
    if let Some(dg) = digest {
        ctx_blob.push_str(&dg.title);
        ctx_blob.push(' ');
        ctx_blob.push_str(&dg.summary_transcript);
        ctx_blob.push(' ');
        ctx_blob.push_str(&dg.key_topics.join(" "));
        ctx_blob.push(' ');
    }
    if let Some(card) = &atom.scene_card {
        ctx_blob.push_str(&card.literal_action);
        ctx_blob.push(' ');
        ctx_blob.push_str(&card.composition);
        ctx_blob.push(' ');
        ctx_blob.push_str(&card.lighting_mood);

        if node.intent != DirectorIntent::StandardBroll
            && card.best_for_intents.contains(&node.intent)
        {
            intent_tag = " | IntentMatch".to_string();
            if style_eligible {
                score += if card.auto_inferred { 2.0 } else { 12.0 };
            }
        }
        if !node.target_color_mood.is_empty()
            && card.color_mood.eq_ignore_ascii_case(&node.target_color_mood)
            && style_eligible
        {
            score += if card.auto_inferred { 1.5 } else { 5.0 };
        }
        if card.vlm_verified_clean && !card.auto_inferred && style_eligible {
            score += 6.0;
        }
        if style_eligible && card.aesthetic_score > 0.0 {
            let aes_w = if card.auto_inferred { 0.15 } else { 0.60 };
            score += (card.aesthetic_score.clamp(0.0, 10.0) as f64) * aes_w;
        }

        // 7b. Emotion / Vibe alignment (penalties always active, positive bonus gated on visual grounding)
        let emo_w = if card.auto_inferred { 0.30 } else { 1.0 };
        let raw_emo = mood_vibe_affinity(eff_mood, &card.vibes);
        if local_read.is_none() && (raw_emo < 0.0 || style_eligible) {
            score += raw_emo * emo_w;
        }

        // 7c. Footage-Type editorial guardrails
        let ft = card.footage_type.as_str();
        match ft {
            "behind_the_scenes" => {
                let wants_bts = ["behind", "making", "crew", "filming"]
                    .iter()
                    .any(|w| cue_words.contains(*w));
                if !wants_bts {
                    score -= 6.0;
                }
            }
            "gameplay_or_cgi" => {
                let wants_game = ["game", "cgi", "3d", "animation"]
                    .iter()
                    .any(|w| cue_words.contains(*w));
                if !wants_game {
                    score -= 8.0;
                }
            }
            "text_heavy_slide" => {
                if node.intent != DirectorIntent::ExplainerStory {
                    score -= 4.5;
                }
            }
            "cinematic_film" | "documentary_real" => {
                if style_eligible {
                    score += 1.0;
                }
            }
            "interview_talking" if node.tier == BeatTier::Quote => {
                score += 3.0;
            }
            _ => {}
        }

        if let Some(pv) = card.vibes.first() {
            intent_tag.push_str(&format!(" | {pv}"));
        }
        if !ft.is_empty() {
            intent_tag.push_str(&format!(" | {ft}"));
        }
    }
    if style_eligible && !ctx_blob.trim().is_empty() {
        let ctx_words = word_set(&ctx_blob);
        let ctx_overlap = cue_words.intersection(&ctx_words).count() as f64;
        score += (ctx_overlap * 0.65).min(2.5);
    }

    // Penalize short atoms that would bleed heavily past shot boundaries into adjacent clips
    if !atom.is_photo() && atom.duration_ms() > 0 && atom.duration_ms() + 400 < node.duration_ms() {
        if atom.duration_ms() * 2 < node.duration_ms() {
            score -= 2.4;
        } else if atom.duration_ms() * 10 < node.duration_ms() * 7 {
            score -= 1.2;
        }
    }

    let scene_tag = if atom.scene_id.is_empty() {
        String::new()
    } else {
        format!(" | {}", atom.scene_id)
    };
    let mut artifact_tag = String::new();
    if atom.overlay_cropped_out {
        artifact_tag.push_str(&format!(" | SAFE-CROP({:.2}x)", atom.crop_zoom));
    } else {
        if atom.has_burned_subs {
            artifact_tag.push_str(" | SUB!");
        }
        if atom.has_streamer_pip {
            artifact_tag.push_str(" | PIP!");
        }
    }
    if let Some(w)=&evidence.window {
        artifact_tag.push_str(&format!(" | range={}+{}ms support={}/{}",w.offset_ms,w.source_length_ms,w.consecutive_matches,w.samples));
    }
    if sound.measured_ms>0 || sound.speech_ms>0 {
        artifact_tag.push_str(&format!(" | local_audio={}ms speech={}ms clipped={}ms",sound.measured_ms,sound.speech_ms,sound.clipped_ms));
    }
    if let Some(r)=local_read{artifact_tag.push_str(&format!(" | local_tone={} support={}",r.tone.unwrap_or_default(),r.support));}
    if node.pinned_atom_id.is_some() {artifact_tag.push_str(" | PINNED");}
    if node.explicit_evidence() {artifact_tag.push_str(" | OBSERVED");}
    score += node.framing_fit(atom.shot_size);
    let semantic = if has_emb { format!("SigLIP={sim:.4}") } else { "visual=unmeasured".into() };
    let reason = format!(
        "{} | {:?} | motion={:.3}{} | {}{}{}{}{}",
        semantic,
        atom.shot_size,
        atom.motion_energy,
        if atom.has_lip_flap { " | speech" } else { " | no-speech" },
        atom.source_id,
        scene_tag,
        intent_tag,
        pack_obj_tag,
        artifact_tag
    );
    Some((score, reason))
}

// Only compare numbered parts of the same film. A UUID, stock ID or
// provider's filename has no narrative ordering relative to another one.
fn numbered_part(id: &str) -> Option<(&str, u32)> {
    let pos = id.rfind(['_', '-', ' '])?;
    let part = id.get(pos+1..)?;
    if !part.get(..4)?.eq_ignore_ascii_case("part") { return None; }
    let index = part[4..].parse().ok()?;
    Some((&id[..pos], index))
}

fn transition_penalty(
    prev_node: Option<&StoryNode>,
    cur_node: &StoryNode,
    prev: &MediaAtom,
    cur: &MediaAtom,
    cartridge: &CartridgeSpec,
) -> f64 {
    let mut pen = 0.0f64;
    // Penalize consecutive same shot size (especially CU -> CU)
    if prev.shot_size != ShotSize::Unknown && prev.shot_size == cur.shot_size {
        pen += if cur.shot_size == ShotSize::CU {
            cartridge.shot_variety_penalty * 1.4
        } else {
            cartridge.shot_variety_penalty * 0.8
        };
    }

    let same_scene = prev.source_id == cur.source_id && !prev.scene_id.is_empty() && prev.scene_id == cur.scene_id;
    let same_block = match (
        prev_node.and_then(|n| n.visual_block_id.as_deref()),
        cur_node.visual_block_id.as_deref(),
    ) {
        (Some(a), Some(b)) if !a.is_empty() && a == b => true,
        _ => false,
    };
    let same_arc = match (
        prev_node.and_then(|n| n.narrative_arc.as_deref()),
        cur_node.narrative_arc.as_deref(),
    ) {
        (Some(a), Some(b)) if !a.is_empty() && a == b => true,
        _ => false,
    };

    if same_scene {
        // Inside a locked narrative scene: reward chronological progression & WS->MS->CU cinema grammar
        if cur.start_ms >= prev.start_ms {
            pen -= 2.5;
        } else {
            pen += 10.0;
        }
        if same_block {
            pen -= 1.5;
        }
        match (prev.shot_size, cur.shot_size) {
            (ShotSize::WS, ShotSize::MS) | (ShotSize::MS, ShotSize::CU) => pen -= 1.5,
            _ => {}
        }
    } else {
        if same_block
            && cur_node.required_source_id.is_none()
            && cur_node.required_scene_id.is_none()
        {
            // Gentle continuity guide without overpowering strong visual matches
            if cur.source_id == prev.source_id {
                if cur.start_ms >= prev.start_ms {
                    pen -= 1.5;
                } else {
                    pen += 8.0;
                }
            } else {
                pen += 3.2;
            }
        }
        if same_arc && cur_node.required_scene_id.is_none() {
            // Opt-in sequential storytelling arc: prefer forward movement, penalize jumping backward in plot time
            if cur.source_id == prev.source_id {
                if cur.start_ms >= prev.start_ms {
                    pen -= 3.0;
                } else {
                    pen += 12.0;
                }
            } else if let (Some((left, p)), Some((right, c))) =
                (numbered_part(&prev.source_id), numbered_part(&cur.source_id)) {
                if left == right && !left.is_empty() && p != c {
                    pen += if c < p { 16.0 } else { -1.5 };
                }
            }
        }
        if prev.source_id == cur.source_id {
            // Outside locked scenes/visual blocks, penalize consecutive shots from the same source video within 15s
            if !same_arc && !same_block {
                if prev.is_photo() || prev.start_ms.abs_diff(cur.start_ms) < 15_000 {
                    pen += cartridge.same_source_penalty;
                } else {
                    pen += cartridge.same_source_penalty * 0.35;
                }
            }
            if !same_arc && !prev.is_photo() && !cur.is_photo() && cur.start_ms < prev.start_ms {
                let rewind_ms = prev.start_ms.saturating_sub(cur.start_ms);
                pen += if rewind_ms < 45_000 { 7.5 } else { 4.5 };
            }
            if cartridge.chronological_weight > 0.0 && !same_arc {
                if cur.start_ms >= prev.start_ms {
                    pen -= cartridge.chronological_weight;
                } else {
                    pen += cartridge.chronological_weight * 1.5;
                }
            }
        }
    }

    // Penalize jarring brightness jump
    if (prev.luma - cur.luma).abs() > 0.35 {
        pen += cartridge.luma_jump_penalty;
    }

    // CineCore 4.0: SceneCard Color Continuity + 5D Framing Flow
    if let (Some(pc), Some(cc)) = (&prev.scene_card, &cur.scene_card) {
        if matches!(pc.composition.as_str(), "aerial_drone" | "wide_establishing")
            && matches!(cc.composition.as_str(), "medium_shot" | "portrait_closeup")
        {
            pen -= 1.0;
        }
        if matches!(pc.footage_type.as_str(), "screen_graphic" | "behind_the_scenes")
            && pc.footage_type == cc.footage_type
        {
            pen += 2.0;
        }
    }
    let same_section = cur_node.section_number.is_some()
        && prev_node.and_then(|p| p.section_number) == cur_node.section_number;
    if same_section {
        if let (Some(pc), Some(cc)) = (&prev.scene_card, &cur.scene_card) {
            if !pc.color_mood.is_empty() && !cc.color_mood.is_empty() {
                if pc.color_mood.eq_ignore_ascii_case(&cc.color_mood) {
                    pen -= 3.0;
                } else {
                    let clash = (pc.color_mood.eq_ignore_ascii_case("moody_dark")
                        && cc.color_mood.eq_ignore_ascii_case("vibrant_bright"))
                        || (pc.color_mood.eq_ignore_ascii_case("vibrant_bright")
                            && cc.color_mood.eq_ignore_ascii_case("moody_dark"));
                    if clash && cur_node.intent != DirectorIntent::ComedyPunchline {
                        pen += 2.5;
                    }
                }
            }
        }
    }

    // CineCore 7.0-beta: Eye-Trace Continuity (prev.eye_end -> cur.eye_start)
    let eye_is_set = |xy: [f32; 2]| -> bool {
        let is_center = (xy[0] - 0.5).abs() < 1e-4 && (xy[1] - 0.45).abs() < 1e-4;
        let is_zero = xy[0].abs() < 1e-4 && xy[1].abs() < 1e-4;
        !is_center && !is_zero
    };
    if eye_is_set(prev.eye_end) && eye_is_set(cur.eye_start) {
        let dx = (prev.eye_end[0] - cur.eye_start[0]) as f64;
        let dy = (prev.eye_end[1] - cur.eye_start[1]) as f64;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist <= 0.22 {
            pen -= 1.4;
        } else if dist >= 0.52 {
            pen += 1.2;
        }
    }

    // CineCore 7.0-beta: Directional Match Cut (optical flow vector alignment)
    let norm3 = |v: [f32; 3]| -> f64 {
        ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt()
    };
    let n1 = norm3(prev.cam_vec);
    let n2 = norm3(cur.cam_vec);
    if n1 > 0.15 && n2 > 0.15 {
        let dot = (prev.cam_vec[0] * cur.cam_vec[0]
            + prev.cam_vec[1] * cur.cam_vec[1]
            + prev.cam_vec[2] * cur.cam_vec[2]) as f64;
        let align = dot / (n1 * n2);
        if align > 0.70 {
            pen -= 1.5;
        } else if align < -0.70 {
            pen += 1.3;
        }
    }

    pen
}

/// Find the optimal in-point offset (`ms`) inside a video atom so a beat cuts ~200ms before peak action onset.
pub fn compute_cut_on_action_offset_ms(atom: &MediaAtom, beat_dur_ms: u64) -> u64 {
    subshot_trim::compute_sliding_in_offset_ms(atom, beat_dur_ms, BeatTier::Broll)
}

/// Target shot cadence across narrative arc: fast Hook (2.2s) -> Setup (3.6s) -> Climax acceleration (3.4s->1.5s) -> Resolution (4.5s).
pub fn macro_pacing_target_ms(beat_idx: usize, total_beats: usize, cart: &CartridgeSpec) -> u64 {
    let r = beat_idx as f64 / (total_beats.max(1) as f64);
    let raw_ms = if r < 0.12 {
        2200.0
    } else if r < 0.60 {
        3600.0
    } else if r < 0.85 {
        let t = (r - 0.60) / 0.25;
        3400.0 - t * (3400.0 - 1500.0)
    } else {
        4500.0
    };
    let lo = cart.min_clip_ms.max(800);
    let hi = cart.max_clip_ms.max(2500).max(lo);
    (raw_ms.round() as u64).clamp(lo, hi)
}

fn macro_pacing_affinity(
    beat_idx: usize,
    total_beats: usize,
    atom: &MediaAtom,
    cart: &CartridgeSpec,
) -> f64 {
    if !cart.enable_macro_pacing {
        return 0.0;
    }
    let target_ms = macro_pacing_target_ms(beat_idx, total_beats, cart);
    if target_ms < 2400 {
        if atom.motion_energy >= 0.10 {
            1.0
        } else if atom.is_photo() {
            -0.8
        } else {
            0.0
        }
    } else if target_ms > 4000 {
        if atom.motion_energy <= 0.08 {
            0.8
        } else {
            0.0
        }
    } else {
        0.0
    }
}

#[derive(Clone)]
struct BeamState {
    score: f64,
    picks: Vec<Option<usize>>,
    used_atoms: HashSet<usize>,
    used_ranges: Vec<(usize, Placement)>,
    last_source_id: Option<String>,
    consecutive_source_ms: u64,
}

fn content_id_penalty(
    state: &BeamState,
    cur_node: &StoryNode,
    atom: &MediaAtom,
    cartridge: &CartridgeSpec,
) -> f64 {
    if cartridge.max_continuous_source_ms == 0 || atom.is_photo() {
        return 0.0;
    }
    if state.last_source_id.as_deref() == Some(atom.source_id.as_str())
        && state.consecutive_source_ms.saturating_add(cur_node.duration_ms())
            > cartridge.max_continuous_source_ms
    {
        24.0
    } else {
        0.0
    }
}

/// Reserve a distinct workable take for beats with few choices. Without this
/// look-ahead a broad early cue can consume a later scene's only camera angle.
fn scarce_owners(candidates: &[Vec<(usize, f64, String)>], count: usize) -> Vec<Option<usize>> {
    let mut owners = vec![None; count];
    let mut order: Vec<_> = (0..candidates.len()).filter(|&i| (1..=12).contains(&candidates[i].len())).collect();
    order.sort_by_key(|&i| candidates[i].len());
    fn assign(i: usize, candidates: &[Vec<(usize, f64, String)>], owners: &mut [Option<usize>],
              seen: &mut HashSet<usize>) -> bool {
        // Try unclaimed footage before moving an existing reservation.
        for &(a, _, _) in &candidates[i] {
            if owners[a].is_none() {
                owners[a] = Some(i);
                return true;
            }
        }
        for &(a, _, _) in &candidates[i] {
            if seen.insert(a) && assign(owners[a].unwrap(), candidates, owners, seen) {
                owners[a] = Some(i);
                return true;
            }
        }
        false
    }
    for i in order {
        assign(i, candidates, &mut owners, &mut HashSet::new());
    }
    owners
}

/// Global Beam Search Sequence Solver over StoryNodes (enforces ZeroRepeat, Hero strictness, and smooth continuity).
pub fn solve_sequence(
    bp: &DirectorBlueprint,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    node_embeddings: Option<&[Vec<f32>]>,
    beam_width: usize,
) -> Result<SolvedTimeline> {
    if bp.premixed {
        anyhow::ensure!(!bp.voice_path.trim().is_empty() && !bp.nodes.iter().any(|n|n.tier==BeatTier::Quote),
            "A premixed project needs one program recording without source dialogue");
    }
    let k_beam = beam_width.max(1);
    let mut seen=HashSet::new();
    for n in &bp.nodes {
        anyhow::ensure!(seen.insert(n.id),"Duplicate beat id {}",n.id);
        n.validate_direction()?;
    }
    let mut ids=HashSet::new();
    for a in &vault.atoms {
        anyhow::ensure!(ids.insert(&a.atom_id),"Duplicate atom id {}",a.atom_id);
        a.validate_observations()?;
    }
    if let Some(rows)=node_embeddings {
        anyhow::ensure!(rows.len()==bp.nodes.len(),"Expected one cue vector per beat");
    }
    let mut node_cands: Vec<Vec<(usize, f64, String)>> = Vec::with_capacity(bp.nodes.len());
    let mut below_floor = vec![false; bp.nodes.len()];
    let mut placements=Vec::with_capacity(bp.nodes.len());
    let reserved: HashSet<_> = bp.nodes.iter().filter_map(|n| n.pinned_atom_id.as_deref()).collect();

    for (n_idx, node) in bp.nodes.iter().enumerate() {
        let emb = node_embeddings.and_then(|v| v.get(n_idx)).map(Vec::as_slice);
        let mut similarities=vec![None;vault.atoms.len()];
        let mut sampled_offsets=vec![None;vault.atoms.len()];
        let mut cands: Vec<(usize, f64, String)> = vault
            .atoms
            .iter()
            .enumerate()
            .filter_map(|(a_idx, atom)| {
                if node.pinned_atom_id.is_none() && reserved.contains(atom.atom_id.as_str()) {
                    return None;
                }
                if !atom.clean || atom.has_unremoved_overlay() || node.pinned_atom_id.as_ref().is_some_and(|id|id!=&atom.atom_id) {return None;}
                if node.tier==BeatTier::Quote && !node.has_requested_dialogue() && !atom.has_lip_flap &&
                    atom.transcript.trim().is_empty() && !atom.audio_tags.iter().any(|t|t=="dialogue_active"){return None;}
                if cartridge.forbid_lip_flap_on_broll && node.spoken_conflict(atom) {
                    return None;
                }
                if !atom.is_photo() && atom.duration_ms() > 0 {
                    let min_ms = if node.tier == BeatTier::Quote {
                        node.duration_ms()
                    } else if node.pinned_atom_id.is_some() {
                        node.duration_ms().div_ceil(4)
                    } else {
                        // Avoid obvious slow motion or a bleed into the next scene.
                        (node.duration_ms() * 3).div_ceil(4)
                    };
                    if atom.duration_ms() < min_ms { return None; }
                }
                let dg = vault.video_digests.get(&atom.source_id);
                let evidence=coverage::measure(node,emb,atom);
                similarities[a_idx]=evidence.similarity;
                sampled_offsets[a_idx]=evidence.window.as_ref().map(|w|w.offset_ms);
                score_with_evidence(node, emb, atom, dg, cartridge,&evidence).map(|(sc, r)| (a_idx, sc, r))
            })
            .collect();
        // Remove mismatches before beam search, not after a weak winner
        // has consumed another beat's only usable take.
        if let Some(_) = emb.filter(|_| node.pinned_atom_id.is_none() && !node.explicit_evidence() && !node.has_requested_dialogue() && !node.channel.eq_ignore_ascii_case("gfx")) {
            cands.retain(|(idx, _, _)| {
                let pass = similarities[*idx].is_some_and(|s|s>=node.similarity_floor());
                below_floor[n_idx] |= !pass;
                pass
            });
            // Formal metadata and transitions may break a near tie. A large
            // visual mismatch should not win on mood, resolution or an arc.
            let best_visual = cands.iter().filter_map(|(i, _, _)| similarities[*i])
                .fold(0.0_f64, f64::max);
            for (i, score, _) in &mut cands {
                let gap = best_visual - similarities[*i].unwrap_or_default();
                // Keep style from buying its way past substantially stronger
                // picture evidence. Retain distant alternatives for scarcity.
                if gap>0.035 && node.visual_strategy==VisualStrategy::Literal {
                    let ceiling = best_visual*cartridge.semantic_weight*1.5 - 8.0;
                    *score=score.min(ceiling);
                }
                *score -= (gap - 0.020).max(0.0) * cartridge.semantic_weight * 1.5;
            }
        }
        cands.retain(|c|c.1.is_finite());
        cands.sort_by(|a,b|b.1.total_cmp(&a.1).then_with(||vault.atoms[a.0].atom_id.cmp(&vault.atoms[b.0].atom_id)));
        let cand_cap = bp.nodes.len().clamp(80, 384);
        let mut ranges=std::collections::HashMap::with_capacity(cand_cap.min(cands.len()));
        cands.retain(|&(id,_,_)|{
            if ranges.len()==cand_cap{return false;}
            if let Ok(range)=Placement::for_take(node,&vault.atoms[id],sampled_offsets[id]){
                ranges.insert(id,range);true
            }else{false}
        });
        placements.push(ranges);
        node_cands.push(cands);
    }

    // Protect the actual source interval of future director locks, even
    // against another atom that happens to cover it under a different id.
    let locked:Vec<_>=bp.nodes.iter().enumerate().filter(|(_,n)|n.pinned_atom_id.is_some())
        .filter_map(|(i,_)|node_cands[i].first().map(|&(a,_,_)|(i,a,placements[i][&a]))).collect();
    let owners = scarce_owners(&node_cands, vault.atoms.len());
    let mut beam = vec![BeamState {
        score: 0.0,
        picks: Vec::with_capacity(bp.nodes.len()),
        used_atoms: HashSet::new(),
        used_ranges: Vec::new(),
        last_source_id: None,
        consecutive_source_ms: 0,
    }];

    let script:Vec<_>=bp.nodes.iter().collect();
    for (n_idx, cands) in node_cands.iter().enumerate() {
        let cause=cinecore_ir::cause_index(&script,n_idx).map_err(anyhow::Error::msg)?;
        let prev_node = n_idx.checked_sub(1).and_then(|pi| bp.nodes.get(pi));
        let cur_node = &bp.nodes[n_idx];
        // Only clone the histories which survive pruning. Long scripts can
        // have hundreds of candidates per beat but only a few live paths.
        let mut branches:Vec<(f64,usize,Option<usize>)>=Vec::new();
        for (parent,state) in beam.iter().enumerate() {
            let prev_atom = state.picks.last().and_then(|o| o.map(|i| &vault.atoms[i]));
            let before=branches.len();
            for relax in [false,true] {
                for &(a_idx, u_score, _) in cands {
                    let atom=&vault.atoms[a_idx];
                    if state.used_atoms.contains(&a_idx) || owners[a_idx].is_some_and(|owner|
                        owner>n_idx && node_cands[owner].len()<cands.len()){continue;}
                    if !relax && !atom.phash.is_empty() && state.used_atoms.iter()
                        .any(|&used|phash_hamming(&vault.atoms[used].phash,&atom.phash)<=3){continue;}
                    let placement=placements[n_idx][&a_idx];
                    let mut story_fit=0.;
                    if let Some(j)=cause.filter(|_|cur_node.visual_strategy==VisualStrategy::Literal){
                        if let Some(id)=state.picks[j]{
                            use cinecore_ir::Continuity::*;
                            let link=cinecore_ir::continuity(&vault.atoms[id],placements[j][&id].end_us,atom,placement.start_us);
                            story_fit=match link{
                                Reversed if cur_node.direction.cause_beat.is_some() && cur_node.pinned_atom_id.is_none()=>continue,
                                Reversed=>-4.,OtherScene=>-1.2,SameEvent=>1.2,SameSource=>0.2,Unknown=>0.,
                            };
                        }else if cur_node.direction.cause_beat.is_some(){continue;}
                    }
                    if !atom.is_photo() {
                        let margin=if relax{0}else{250_000};
                        if state.used_ranges.iter().any(|(used,range)|atom.same_source(&vault.atoms[*used])
                            && placement.intersects(range,margin)) {continue;}
                        if cur_node.pinned_atom_id.is_none() && locked.iter().any(|&(beat,id,range)|
                            beat>n_idx && !vault.atoms[id].is_photo() && atom.same_source(&vault.atoms[id])
                                && placement.intersects(&range,0)) {continue;}
                    }
                    let macro_bonus=match bp.music_structure.as_ref().and_then(|m|m.at(cur_node.start_ms)){
                        Some(_) if cur_node.tier!=BeatTier::Quote => {
                            // A music change can favor a fitting handle, not an arbitrary shot size.
                            if atom.duration_ms()>=cur_node.duration_ms() || atom.is_photo(){0.18}else{-0.6}
                        }
                        _=>macro_pacing_affinity(n_idx,bp.nodes.len(),atom,cartridge),
                    };
                    let penalty=prev_atom.map_or(0.0,|prev|transition_penalty(prev_node,cur_node,prev,atom,cartridge))
                        +content_id_penalty(state,cur_node,atom,cartridge);
                    branches.push((state.score+u_score+macro_bonus+story_fit-penalty,parent,Some(a_idx)));
                }
                if branches.len()>before {break;}
            }
            if branches.len()==before {branches.push((state.score-100.0,parent,None));}
        }
        branches.sort_by(|a,b|b.0.total_cmp(&a.0));
        branches.truncate(k_beam);
        beam=branches.into_iter().map(|(score,parent,pick)|{
            let mut next=beam[parent].clone();
            next.score=score;
            next.picks.push(pick);
            if let Some(id)=pick{next.used_atoms.insert(id);}
            if let Some(id)=pick.filter(|&id|!vault.atoms[id].is_photo()) {
                next.used_ranges.push((id,placements[n_idx][&id]));
                let source=&vault.atoms[id].source_id;
                if next.last_source_id.as_ref()==Some(source){
                    next.consecutive_source_ms=next.consecutive_source_ms.saturating_add(cur_node.duration_ms());
                }else{
                    next.last_source_id=Some(source.clone());
                    next.consecutive_source_ms=cur_node.duration_ms();
                }
            }else{
                next.last_source_id=None;
                next.consecutive_source_ms=0;
            }
            next
        }).collect();
    }

    let best = beam.into_iter().next().unwrap();
    let mut solved_nodes = Vec::with_capacity(bp.nodes.len());

    for (idx, node) in bp.nodes.iter().enumerate() {
        let chosen_idx = best.picks[idx];
        let chosen_id = chosen_idx.map(|i| vault.atoms[i].atom_id.clone());

        let node_emb = node_embeddings.and_then(|v| v.get(idx)).map(Vec::as_slice);
        let top3 = rerank::collect_diverse_top_candidates(
            node,
            node_emb,
            chosen_idx,
            &node_cands[idx],
            vault,
            cartridge,
            5,
        );

        let choice = top3.iter().find(|pick|Some(&pick.atom_id)==chosen_id.as_ref());
        let view=choice.and_then(|c|c.window.as_ref());
        let mut needs_refill = false;
        let mut refill_reason = String::new();
        if node.channel.eq_ignore_ascii_case("gfx") && chosen_idx.is_some() {
            needs_refill = false;
            refill_reason = "channel=gfx".to_string();
        } else if chosen_idx.is_some() {
            let pinned = node.pinned_atom_id.is_some();
            if pinned {refill_reason="llm_pinned".into();}
            if node.has_requested_dialogue(){
                refill_reason="source_dialogue".into();
            }else if node.explicit_evidence() {
                refill_reason="observed_requirements".into();
            } else if node_emb.is_some() {
                let csim=choice.and_then(|c|c.visual_similarity);
                if let Some(sim)=csim {
                    if sim<0.105 {
                        needs_refill=true;
                        refill_reason=format!("below_match_floor (SigLIP={sim:.4} < 0.105)");
                    } else if view.is_some_and(|w|w.consecutive_matches<2) {
                        needs_refill=true;
                        refill_reason="single_sample_only".into();
                    }
                } else {
                    needs_refill=true;
                    refill_reason="unmeasured_choice".into();
                }
            }
        } else {
            needs_refill = true;
            refill_reason = if node.pinned_atom_id.is_some() {
                "conflicting_or_unusable_pin".into()
            } else if !node_cands[idx].is_empty() {
                "source_already_used".into()
            } else if node.explicit_evidence() {
                "no_matching_observation_window".into()
            } else if node.tier==BeatTier::Quote {
                "no_complete_dialogue_window".into()
            } else if below_floor[idx] && node_cands[idx].is_empty() {
                "below_match_floor".into()
            } else {
                "no_clean_candidate".into()
            };
        }

        let (best_in_offset_ms,speed_profile)=chosen_idx.map(|ci|{
            let p=placements[idx][&ci];
            (p.offset_ms,p.profile)
        }).unwrap_or((0,SpeedProfile::Normal));

        let selected=SolvedNode {
            node: node.clone(),
            chosen_atom_id: chosen_id,
            top_candidates: top3,
            needs_refill,
            refill_reason,
            speed_profile,
            best_in_offset_ms,
        };
        solved_nodes.push(selected);
    }

    Ok(SolvedTimeline {
        studio: None,
        premixed: bp.premixed,
        timeline_mode: bp.timeline_mode,
        breather_blocks: bp.breather_blocks.clone(),
        music_structure: if bp.premixed {None} else {bp.music_structure.clone()},
        project_name: bp.project_name.clone(),
        video_title: bp.video_title.clone(),
        cartridge_name: cartridge.name.clone(),
        voice_path: bp.voice_path.clone(),
        srt_path: bp.srt_path.clone(),
        bgm_path: if bp.premixed {String::new()} else {bp.bgm_path.clone()},
        bgm_by_mood: if bp.premixed {Default::default()} else {bp.bgm_by_mood.clone()},
        watermark_label: bp.watermark_label.clone(),
        aspect_ratio: bp.aspect_ratio.clone(),
        nodes: solved_nodes,
    })
}

#[derive(Debug, Clone)]
pub struct ShotChainSuggestion {
    pub start_beat_id: usize,
    pub beat_ids: Vec<usize>,
    pub atom_ids: Vec<String>,
    pub event_arc_id: String,
    pub source_id: String,
    pub summary: String,
}

/// Detect contiguous Shot-Chains (a_0 -> next_atom_id -> a_1...) across consecutive beats
/// so the Director LLM can lock multi-beat continuous event sequences inside the same EventArc.
pub fn detect_shot_chains(
    beats: &[SolvedNode],
    vault: &VaultStore,
    min_len: usize,
) -> Vec<ShotChainSuggestion> {
    use std::collections::HashMap;
    let atom_map: HashMap<&str, &MediaAtom> =
        vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let req_len = min_len.max(2);
    let mut chains = Vec::new();
    let mut i = 0usize;

    while i + 1 < beats.len() {
        if beats[i].node.channel.eq_ignore_ascii_case("gfx") {
            i += 1;
            continue;
        }
        let mut best_chain: Option<(Vec<usize>, Vec<String>, String, String, String)> = None;
        for cand in beats[i].top_candidates.iter().take(5) {
            let Some(&start_atom) = atom_map.get(cand.atom_id.as_str()) else {
                continue;
            };
            if start_atom.event_arc_id.is_empty() || start_atom.is_photo() {
                continue;
            }
            let mut beat_ids = vec![beats[i].node.id];
            let mut atom_ids = vec![start_atom.atom_id.clone()];
            let mut cur_atom = start_atom;
            let mut j = i + 1;

            while j < beats.len() {
                if beats[j].node.channel.eq_ignore_ascii_case("gfx") {
                    break;
                }
                let next_cands: HashSet<&str> = beats[j]
                    .top_candidates
                    .iter()
                    .take(5)
                    .map(|c| c.atom_id.as_str())
                    .collect();

                let mut matched_next: Option<&MediaAtom> = None;
                if let Some(nxt_id) = cur_atom.next_atom_id.as_deref() {
                    if let Some(&na) = atom_map.get(nxt_id) {
                        if next_cands.contains(nxt_id)
                            || na.event_arc_id == cur_atom.event_arc_id
                                && (cur_atom.next_atom_id.as_deref() == Some(nxt_id))
                                && beats[j].top_candidates.iter().take(5).any(|c| {
                                    atom_map
                                        .get(c.atom_id.as_str())
                                        .map(|a| {
                                            a.source_id == cur_atom.source_id
                                                && a.event_arc_id == cur_atom.event_arc_id
                                                && a.start_ms >= cur_atom.start_ms
                                        })
                                        .unwrap_or(false)
                                })
                        {
                            // Prefer exact candidate if inside top-5, otherwise exact forward atom in same arc
                            matched_next = beats[j]
                                .top_candidates
                                .iter()
                                .take(5)
                                .filter_map(|c| atom_map.get(c.atom_id.as_str()).copied())
                                .find(|a| {
                                    a.atom_id == nxt_id
                                        || (a.source_id == cur_atom.source_id
                                            && a.event_arc_id == cur_atom.event_arc_id
                                            && a.start_ms > cur_atom.start_ms
                                            && a.start_ms.saturating_sub(cur_atom.end_ms) <= 12_000)
                                })
                                .or(Some(na));
                        }
                    }
                }

                if let Some(mn) = matched_next {
                    beat_ids.push(beats[j].node.id);
                    atom_ids.push(mn.atom_id.clone());
                    cur_atom = mn;
                    j += 1;
                } else {
                    break;
                }
            }

            if beat_ids.len() >= req_len {
                let replace = best_chain
                    .as_ref()
                    .map(|b| beat_ids.len() > b.0.len())
                    .unwrap_or(true);
                if replace {
                    let sum = if !start_atom.context_text.is_empty() {
                        start_atom.context_text.chars().take(100).collect()
                    } else {
                        start_atom.source_title.chars().take(100).collect()
                    };
                    best_chain = Some((
                        beat_ids,
                        atom_ids,
                        start_atom.event_arc_id.clone(),
                        start_atom.source_id.clone(),
                        sum,
                    ));
                }
            }
        }

        if let Some((beat_ids, atom_ids, event_arc_id, source_id, summary)) = best_chain {
            let adv = beat_ids.len();
            chains.push(ShotChainSuggestion {
                start_beat_id: beat_ids[0],
                beat_ids,
                atom_ids,
                event_arc_id,
                source_id,
                summary,
            });
            i += adv;
        } else {
            i += 1;
        }
    }
    chains
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_atom(id: &str, src: &str, scene: &str, start: u64, end: u64, shot: ShotSize, chars: &[&str]) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(),
            source_id: src.into(),
            source_title: src.into(),
            uri: format!("{id}.mp4"),
            kind: "video".into(),
            phase: "then".into(),
            start_ms: start,
            end_ms: end,
            width: 1920,
            height: 1080,
            luma: 0.45,
            motion_energy: 0.15,
            shot_size: shot,
            has_lip_flap: false,
            transcript: String::new(),
            action_caption: String::new(),
            phash: String::new(),
            clean: true,
            tags: vec!["film_nmb".into()],
            embedding: vec![1.0, 0.0],
            thumb_path: String::new(),
            crop_zoom: 1.0,
            has_corner_bug: false,
            letterbox_ratio: 0.0,
            scene_id: scene.into(),
            characters: chars.iter().map(|s| s.to_string()).collect(),
            dense_labels: vec![],
            virtual_url: None,
            scene_card: None,
            ..Default::default()
        }
    }

    fn mk_cartridge() -> CartridgeSpec {
        CartridgeSpec {
            name: "test".into(),
            narration_media: MediaMode::Film,
            description: String::new(),
            min_width: 640,
            min_clip_ms: 1800,
            max_clip_ms: 4500,
            hero_max_clip_ms: 6500,
            forbid_lip_flap_on_broll: true,
            chronological_weight: 0.0,
            semantic_weight: 30.0,
            transcript_weight: 1.5,
            motion_match_weight: 4.0,
            shot_variety_penalty: 2.5,
            luma_jump_penalty: 2.0,
            same_source_penalty: 2.2,
            dissolve_on_section: true,
            dissolve_on_photo_shift: true,
            dissolve_all: false,
            dissolve_ms: 450,
            show_section_titles: true,
            show_lower_thirds: true,
            grain_opacity: 0.25,
            vignette_opacity: 0.85,
            bgm_volume: 0.14,
            quote_volume: 0.92,
            watermark_opacity: 0.35,
            max_continuous_source_ms: 0,
            max_original_audio_ms: 0,
            enable_macro_pacing: false,
        }
    }

    fn mk_node(id: usize, req_scene: Option<&str>, req_chars: &[&str]) -> StoryNode {
        StoryNode {
            id,
            start_ms: (id as u64 - 1) * 3000,
            end_ms: id as u64 * 3000,
            narration: "test narration".into(),
            visual_cue: "test cue".into(),
            tier: BeatTier::Broll,
            media_mode: MediaMode::Film,
            mood: Mood::Tense,
            section_number: None,
            section_title: String::new(),
            is_hook: false,
            is_title_card: false,
            is_section_start: false,
            lower_third_label: String::new(),
            required_source_id: None,
            required_scope: None,
            required_phase: None,
            quote_keywords: vec![],
            required_scene_id: req_scene.map(str::to_string),
            preferred_scene_ids: vec![],
            required_characters: req_chars.iter().map(|s| s.to_string()).collect(),
            dense_2fps_action: false,
            narrative_arc: None,
            ..Default::default()
        }
    }

    #[test]
    fn editorial_sustained_match_beats_one_flash_and_controls_range(){
        let base=|id:&str,xs:[i8;5]|{
            let mut a=mk_atom(id,id,"",1000,7000,ShotSize::MS,&[]);
            a.visual_samples=xs.iter().enumerate().map(|(i,&x)|cinecore_ir::VisualSample{
                at_ms:600+i as u64*1200,vector:vec![x,100],
            }).collect();
            a
        };
        let flash=base("flash",[0,0,127,0,0]);
        let mut stable=base("stable",[0,0,0,24,24]);
        stable.embedding=vec![0.07,0.9975];
        let vs=VaultStore{atoms:vec![flash,stable],..Default::default()};
        let bp=DirectorBlueprint{nodes:vec![mk_node(1,None,&[])],..Default::default()};
        let tl=solve_sequence(&bp,&vs,&mk_cartridge(),Some(&[vec![1.,0.]]),4).unwrap();
        let sn=&tl.nodes[0];
        assert_eq!(sn.chosen_atom_id.as_deref(),Some("stable"));
        let w=sn.chosen_candidate().unwrap().window.as_ref().unwrap();
        assert_eq!(w.consecutive_matches,2);
        assert_eq!(sn.best_in_offset_ms,w.offset_ms);
        assert!(w.offset_ms+3000>5400);
        assert!(!sn.needs_refill);
        assert_eq!(sn.top_candidates.len(),1);
    }

    #[test]
    fn editorial_sound_breaks_visual_tie_without_changing_similarity(){
        let n=mk_node(1,None,&[]);
        let mut a=mk_atom("a","src","",1000,7000,ShotSize::MS,&[]);
        a.embedding=vec![1.,0.];
        a.visual_samples=(0..6).map(|i|cinecore_ir::VisualSample{at_ms:i*1000+500,vector:vec![100,0]}).collect();
        a.dialogue_spans=vec![cinecore_ir::DialogueSpan{text:"irrelevant".into(),start_ms:0,end_ms:3000,partial:false}];
        let result=coverage::measure(&n,Some(&[1.,0.]),&a);
        assert_eq!(result.similarity,Some(1.));
        assert_eq!(result.window.unwrap().offset_ms,3000);
    }

    #[test]
    fn editorial_pin_never_inflates_similarity_or_overrides_absent_cast(){
        let mut node=mk_node(1,None,&["Lan","Minh"]);
        let mut a=mk_atom("x","s","",1000,5000,ShotSize::CU,&["Lan"]);
        node.pinned_atom_id=Some("x".into());
        a.transcript="Lan and Minh".into();
        let cart=mk_cartridge();
        assert!(score_unary(&node,None,&a,&cart).is_none());
        a.characters.push("Minh".into());
        let locked=score_unary(&node,None,&a,&cart).unwrap().0;
        node.pinned_atom_id=None;
        assert_eq!(locked,score_unary(&node,None,&a,&cart).unwrap().0);
    }

    #[test]
    fn scene_lock_and_intra_scene_chronology_work() {
        let cart = mk_cartridge();
        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![
                mk_atom("s1_b", "p1", "scene_001", 10_000, 13_000, ShotSize::MS, &["Pan Sheng"]),
                mk_atom("s1_a", "p1", "scene_001", 2_000, 5_000, ShotSize::WS, &["Pan Sheng"]),
                mk_atom("s2_other", "p2", "scene_002", 20_000, 23_000, ShotSize::WS, &["Anna"]),
            ],
            ..Default::default()
        };
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            video_title: "v".into(),
            watermark_label: String::new(),
            voice_path: String::new(),
            srt_path: String::new(),
            bgm_path: String::new(),
            nodes: vec![
                mk_node(1, Some("scene_001"), &["Pan Sheng"]),
                mk_node(2, Some("scene_001"), &["Pan Sheng"]),
            ],
            ..Default::default()
        };
        let solved = solve_sequence(&bp, &vault, &cart, None, 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("s1_a"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("s1_b"));
        // Verify scene_002 was strictly excluded by required_scene_id
        for sn in &solved.nodes {
            assert!(sn.top_candidates.iter().all(|c| c.atom_id != "s2_other"));
        }
    }

    #[test]
    fn required_character_is_enforced_before_scoring() {
        let cart = mk_cartridge();
        let node = mk_node(1, None, &["Anna"]);
        let anna = mk_atom("a1", "p1", "scene_005", 1000, 4000, ShotSize::CU, &["Anna"]);
        let pan = mk_atom("p1", "p1", "scene_005", 1000, 4000, ShotSize::CU, &["Pan Sheng"]);
        assert!(score_unary(&node, None, &anna, &cart).is_some());
        assert!(score_unary(&node, None, &pan, &cart).is_none());
    }

    #[test]
    fn opt_in_narrative_arc_enforces_order_only_when_enabled() {
        let cart = mk_cartridge();
        let early = mk_atom("early", "nmb_part01", "scene_010", 20_000, 24_000, ShotSize::MS, &["Pan Sheng"]);
        let late_same = mk_atom("late_same", "nmb_part01", "scene_020", 80_000, 84_000, ShotSize::WS, &["Pan Sheng"]);
        let earlier_jump = mk_atom("earlier_jump", "nmb_part01", "scene_005", 5_000, 9_000, ShotSize::WS, &["Pan Sheng"]);
        let prev_part_back = mk_atom("prev_part", "nmb_part01", "scene_005", 5_000, 9_000, ShotSize::WS, &["Pan Sheng"]);
        let later_part = mk_atom("later_part", "nmb_part02", "scene_030", 10_000, 14_000, ShotSize::MS, &["Anna"]);

        let mut arc_n1 = mk_node(1, None, &[]);
        arc_n1.narrative_arc = Some("pan_sheng_arc".into());
        let mut arc_n2 = mk_node(2, None, &[]);
        arc_n2.narrative_arc = Some("pan_sheng_arc".into());

        // Forward inside same part beats backward inside same part
        let fwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &early, &late_same, &cart);
        let bwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &early, &earlier_jump, &cart);
        assert!(fwd_pen < 0.0);
        assert!(bwd_pen > 10.0);

        // Moving backward across parts (part02 -> part01) penalized strongly when arc active
        let cross_bwd_pen = transition_penalty(Some(&arc_n1), &arc_n2, &later_part, &prev_part_back, &cart);
        assert!(cross_bwd_pen >= 16.0);

        let mut stock_a = later_part.clone();
        let mut stock_b = prev_part_back.clone();
        stock_a.source_id = "stock_ee55966".into();
        stock_b.source_id = "stock_277aa55".into();
        let stock_pen = transition_penalty(Some(&arc_n1), &arc_n2, &stock_a, &stock_b, &cart);
        assert_eq!(stock_pen, 0.0);

        // When narrative_arc is None (creative freedom mode), jumping backward across parts carries zero arc penalty
        let free_n1 = mk_node(1, None, &[]);
        let free_n2 = mk_node(2, None, &[]);
        let free_pen = transition_penalty(Some(&free_n1), &free_n2, &later_part, &prev_part_back, &cart);
        assert_eq!(free_pen, 0.0);
    }

    #[test]
    fn scene_card_intent_affinity_and_color_continuity_work() {
        use cinecore_ir::SceneCard;
        let cart = mk_cartridge();

        let mut comedy_node = mk_node(1, None, &[]);
        comedy_node.section_number = Some(1);
        comedy_node.intent = DirectorIntent::ComedyPunchline;
        comedy_node.target_color_mood = "vibrant_bright".into();

        let mut match_atom = mk_atom("m1", "s1", "sc1", 0, 3000, ShotSize::CU, &[]);
        match_atom.scene_card = Some(SceneCard {
            literal_action: "cow staring bewildered at camera".into(),
            vibes: vec!["funny".into(), "awkward".into()],
            camera_movement: "push_in".into(),
            color_mood: "vibrant_bright".into(),
            aesthetic_score: 8.5,
            vlm_verified_clean: true,
            best_for_intents: vec![DirectorIntent::ComedyPunchline],
            ..Default::default()
        });

        let mut plain_atom = mk_atom("p1", "s2", "sc2", 0, 3000, ShotSize::WS, &[]);
        plain_atom.scene_card = Some(SceneCard {
            literal_action: "generic dark mountain".into(),
            color_mood: "moody_dark".into(),
            aesthetic_score: 4.0,
            vlm_verified_clean: false,
            best_for_intents: vec![DirectorIntent::EmotionalBreathe],
            ..Default::default()
        });

        let (sm, rm) = score_unary(&comedy_node, None, &match_atom, &cart).unwrap();
        let (sp, _) = score_unary(&comedy_node, None, &plain_atom, &cart).unwrap();
        assert!(rm.contains("IntentMatch"));
        assert!(sm > sp + 20.0);

        // Inside same section: standard node penalizes dark->bright clash, while ComedyPunchline exempts it
        let mut std_n2 = mk_node(2, None, &[]);
        std_n2.section_number = Some(1);
        let mut prev_n1 = mk_node(1, None, &[]);
        prev_n1.section_number = Some(1);

        let pen_std = transition_penalty(Some(&prev_n1), &std_n2, &plain_atom, &match_atom, &cart);
        let pen_comedy = transition_penalty(Some(&prev_n1), &comedy_node, &plain_atom, &match_atom, &cart);
        assert!(pen_std > pen_comedy + 2.0);
    }

    #[test]
    fn solver_uses_5d_emotion_footage_type_and_video_digest_context() {
        use cinecore_ir::SceneCard;
        let cart = mk_cartridge();

        let mut tense_node = mk_node(1, None, &[]);
        tense_node.mood = Mood::Tense;
        tense_node.visual_cue = "trafficked workers trapped inside cyber scam compound".into();

        // Candidate A: exact right mood, real documentary footage, VideoDigest topic match
        let mut a_real = mk_atom("real_doc", "yt_scam", "sc1", 0, 4000, ShotSize::MS, &[]);
        a_real.scene_card = Some(SceneCard {
            vibes: vec!["tense_suspense".into()],
            footage_type: "documentary_real".into(),
            aesthetic_score: 7.0,
            vlm_verified_clean: true,
            ..Default::default()
        });
        let dg_real = VideoDigest {
            source_id: "yt_scam".into(),
            title: "Inside Cyber Scam Compound".into(),
            summary_transcript: "Workers are trafficked into compounds across the border.".into(),
            key_topics: vec!["trafficked".into(), "scam".into(), "compound".into()],
            ..Default::default()
        };

        // Candidate B: identical visual vector, but joyful behind-the-scenes clip (editorial trap!)
        let mut a_bts = mk_atom("bts_trap", "yt_bts", "sc2", 0, 4000, ShotSize::MS, &[]);
        a_bts.scene_card = Some(SceneCard {
            vibes: vec!["joyful_warm".into()],
            footage_type: "behind_the_scenes".into(),
            aesthetic_score: 7.0,
            vlm_verified_clean: true,
            ..Default::default()
        });
        let dg_bts = VideoDigest {
            source_id: "yt_bts".into(),
            title: "Actor Laughing With Camera Crew".into(),
            ..Default::default()
        };

        let (s_real, r_real) = score_unary_with_digest(&tense_node, None, &a_real, Some(&dg_real), &cart).unwrap();
        let (s_bts, _) = score_unary_with_digest(&tense_node, None, &a_bts, Some(&dg_bts), &cart).unwrap();
        assert!(r_real.contains("tense_suspense"));
        assert!(r_real.contains("documentary_real"));
        assert!(s_real > s_bts + 14.0);
    }

    #[test]
    fn visual_block_continuity_and_refill_floor_work() {
        let mut cart = mk_cartridge();
        cart.same_source_penalty = 2.0;

        // 1. Rebalanced lip-flap (-2.8) must NOT discard a strong visual match (+6.0 advantage)
        let broll = mk_node(1, None, &[]);
        let mut strong_speech = mk_atom("strong_talk", "s1", "sc1", 0, 3000, ShotSize::MS, &[]);
        strong_speech.has_lip_flap = true;
        strong_speech.embedding = vec![1.0, 0.0];
        let mut weak_silent = mk_atom("weak_silent", "s2", "sc2", 0, 3000, ShotSize::MS, &[]);
        weak_silent.has_lip_flap = false;
        weak_silent.embedding = vec![0.80, 0.0]; // diff = 0.20 * 30.0 = 6.0 > 2.8!
        let (s_strong, _) = score_unary(&broll, Some(&[1.0, 0.0]), &strong_speech, &cart).unwrap();
        let (s_weak, _) = score_unary(&broll, Some(&[1.0, 0.0]), &weak_silent, &cart).unwrap();
        assert!(s_strong > s_weak);

        // 2. VisualBlock keeps two beats inside the same source/scene instead of jumping randomly
        let mut b1 = mk_node(1, None, &[]);
        b1.visual_block_id = Some("blk_001".into());
        let mut b2 = mk_node(2, None, &[]);
        b2.visual_block_id = Some("blk_001".into());

        let mut a1 = mk_atom("a1", "srcA", "scene_1", 0, 3000, ShotSize::WS, &[]);
        a1.embedding = vec![1.0, 0.0];
        let mut a2_same = mk_atom("a2_same", "srcA", "scene_1", 3000, 6000, ShotSize::MS, &[]);
        a2_same.embedding = vec![0.88, 0.0];
        let mut a2_jump = mk_atom("a2_jump", "srcB", "scene_9", 0, 3000, ShotSize::MS, &[]);
        a2_jump.embedding = vec![0.92, 0.0]; // slightly higher raw score, but breaks VisualBlock!

        let pen_stay = transition_penalty(Some(&b1), &b2, &a1, &a2_same, &cart);
        let pen_jump = transition_penalty(Some(&b1), &b2, &a1, &a2_jump, &cart);
        assert!(pen_stay < 0.0);
        assert!(pen_jump > 3.0);

        // 3. min_match_floor sets needs_refill = true when SigLIP < 0.085
        let mut low_atom = mk_atom("low", "srcL", "scL", 0, 3000, ShotSize::WS, &[]);
        low_atom.embedding = vec![0.02, 0.99];
        let vault = VaultStore { topic: "t".into(), model_id: "m".into(), atoms: vec![low_atom], ..Default::default() };
        let bp = DirectorBlueprint { project_name: "p".into(), nodes: vec![b1], ..Default::default() };
        let solved = solve_sequence(&bp, &vault, &cart, Some(&[vec![1.0, 0.0]]), 2).unwrap();
        assert!(solved.nodes[0].needs_refill);
        assert!(solved.nodes[0].refill_reason.contains("below_match_floor"));
        assert!(solved.nodes[0].chosen_atom_id.is_none());
    }

    #[test]
    fn solver_blocks_overlapping_source_ranges_and_short_rewinds() {
        let mut cart = mk_cartridge();
        cart.semantic_weight = 20.0;

        // Beat 1 plays 0..4500ms -> if atom a1 starts at 10_000ms (dur 1500ms), Beat 1 plays 10_000..14_500ms!
        let mut b1 = mk_node(1, None, &[]);
        b1.start_ms = 0;
        b1.end_ms = 4500;
        let mut b2 = mk_node(2, None, &[]);
        b2.start_ms = 4500;
        b2.end_ms = 7500;

        let mut a1 = mk_atom("a1", "film_01", "sc1", 10_000, 14_500, ShotSize::WS, &[]);
        a1.embedding = vec![1.0, 0.0];
        a1.phash = "1111111111111111".into();

        // Overlapping candidate at 12_000ms (even with higher SigLIP, must be blocked!)
        let mut a_overlap = mk_atom("a_overlap", "film_01", "sc1", 12_000, 15_000, ShotSize::MS, &[]);
        a_overlap.embedding = vec![0.99, 0.0];
        a_overlap.phash = "2222222222222222".into();

        // Clean forward non-overlapping candidate at 20_000ms
        let mut a_clean_fwd = mk_atom("a_clean_fwd", "film_01", "sc1", 20_000, 23_500, ShotSize::MS, &[]);
        a_clean_fwd.embedding = vec![0.90, 0.0];
        a_clean_fwd.phash = "ffffffffffffffff".into();

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![a1, a_overlap, a_clean_fwd],
            ..Default::default()
        };
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            nodes: vec![b1, b2],
            ..Default::default()
        };
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &cart, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("a1"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("a_clean_fwd"));
    }

    #[test]
    fn future_restricted_shot_survives_a_broader_earlier_query() {
        let mut early = mk_node(1, None, &[]);
        let mut later = mk_node(2, Some("s2"), &[]);
        early.visual_cue = "night flight".into();
        later.visual_cue = "specific plane".into();
        let mut one = mk_atom("only", "film", "s2", 0, 8000, ShotSize::MS, &[]);
        one.embedding = vec![1.0, 0.0];
        let mut two = mk_atom("alternative", "other", "s1", 0, 8000, ShotSize::WS, &[]);
        two.embedding = vec![0.5, 0.866];
        let v = VaultStore { atoms: vec![one, two], ..Default::default() };
        let bp = DirectorBlueprint { nodes: vec![early, later], ..Default::default() };
        let tl = solve_sequence(&bp, &v, &mk_cartridge(),
            Some(&[vec![1.0, 0.0],vec![1.0, 0.0]]), 1).unwrap();
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("alternative"));
        assert_eq!(tl.nodes[1].chosen_atom_id.as_deref(), Some("only"));
    }

    #[test]
    fn visual_mismatch_gate_blocks_bonus_drowning_on_unrelated_clip() {
        use cinecore_ir::SceneCard;
        let cart = mk_cartridge();
        let mut node = mk_node(1, None, &[]);
        node.mood = Mood::Tense;
        node.intent = DirectorIntent::DramaticAction;
        node.visual_cue = "travelers walking airport terminal overseas flight departure".into();
        node.preferred_scene_ids = vec!["sc_wrong".into()];

        // Candidate A: visual mismatch (sim=0.01) stuffed with preferred_scene + auto_inferred + caption overlap
        let mut wrong_bonus_hog = mk_atom("wrong_hog", "film_01", "sc_wrong", 0, 3000, ShotSize::MS, &[]);
        wrong_bonus_hog.embedding = vec![0.01, 0.9999];
        wrong_bonus_hog.action_caption = "travelers walking airport terminal overseas flight departure".into();
        wrong_bonus_hog.scene_card = Some(SceneCard {
            vibes: vec!["tense".into()],
            aesthetic_score: 9.5,
            best_for_intents: vec![DirectorIntent::DramaticAction],
            footage_type: "cinematic_film".into(),
            auto_inferred: true,
            ..Default::default()
        });

        // Candidate B: strong visual match (sim=0.16), zero scene lock, no IntentMatch, empty caption
        let mut true_visual_match = mk_atom("true_match", "film_02", "sc_real", 0, 3000, ShotSize::WS, &[]);
        true_visual_match.embedding = vec![0.16, 0.987];
        true_visual_match.scene_card = Some(SceneCard {
            aesthetic_score: 6.0,
            auto_inferred: true,
            ..Default::default()
        });

        let node_emb = [1.0f32, 0.0f32];
        let (s_wrong, _) = score_unary(&node, Some(&node_emb), &wrong_bonus_hog, &cart).unwrap();
        let (s_true, _) = score_unary(&node, Some(&node_emb), &true_visual_match, &cart).unwrap();
        assert!(
            s_true > s_wrong + 15.0,
            "true_visual_match ({s_true:.2}) must decisively beat bonus hog ({s_wrong:.2})"
        );
    }

    #[test]
    fn llm_pinned_atom_is_respected_and_prevents_neighbor_duplicates() {
        let cart = mk_cartridge();
        let mut b1 = mk_node(1, None, &[]);
        b1.pinned_atom_id = Some("a_pick".into());
        let b2 = mk_node(2, None, &[]);

        let mut a_pick = mk_atom("a_pick", "film_01", "sc1", 0, 3000, ShotSize::MS, &[]);
        a_pick.embedding = vec![1.0, 0.0];
        a_pick.phash = "1111111111111111".into();

        let mut a_other = mk_atom("a_other", "film_02", "sc2", 5000, 8000, ShotSize::WS, &[]);
        a_other.embedding = vec![0.95, 0.0];
        a_other.phash = "ffffffffffffffff".into();

        let vault = VaultStore {
            topic: "t".into(),
            model_id: "m".into(),
            atoms: vec![a_pick, a_other],
            ..Default::default()
        };
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            nodes: vec![b1, b2],
            ..Default::default()
        };
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &cart, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("a_pick"));
        assert!(!solved.nodes[0].needs_refill);
        assert_eq!(solved.nodes[0].refill_reason, "llm_pinned");
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("a_other"));
    }

    #[test]
    fn three_vector_temporal_and_story_embeddings_disambiguate_identical_visual_frames() {
        let mut cart = mk_cartridge();
        cart.semantic_weight = 92.0; // match top15_docu production weight
        let node = mk_node(1, None, &[]);
        // Query embedding aligns with axis 0 for visual and matches story_good
        let mut node_emb = vec![0.0f32; 4];
        node_emb[0] = 1.0;

        // Same visual embedding on both atoms (sim = 0.14 on axis 0)
        let vis = vec![0.14, 0.9901, 0.0, 0.0];

        let mut a_context_fit = mk_atom("a_fit", "film", "sc1", 0, 4000, ShotSize::MS, &[]);
        a_context_fit.embedding = vis.clone();
        a_context_fit.temporal_embedding = vec![0.24, 0.9708, 0.0, 0.0]; // strong neighbor alignment
        a_context_fit.story_embedding = vec![0.88, 0.475, 0.0, 0.0];     // strong story alignment

        let mut a_context_mismatch = mk_atom("a_mis", "film", "sc2", 20000, 24000, ShotSize::MS, &[]);
        a_context_mismatch.embedding = vis;
        a_context_mismatch.temporal_embedding = vec![0.04, 0.9992, 0.0, 0.0];
        a_context_mismatch.story_embedding = vec![0.40, 0.9165, 0.0, 0.0];

        let (s_fit, _) = score_unary(&node, Some(&node_emb), &a_context_fit, &cart).unwrap();
        let (s_mis, _) = score_unary(&node, Some(&node_emb), &a_context_mismatch, &cart).unwrap();
        assert!(
            s_fit > s_mis + 8.0,
            "context-aligned 3-vector atom ({s_fit:.2}) must beat mismatched atom ({s_mis:.2})"
        );
    }

    #[test]
    fn soft_resolution_penalty_lets_accurate_480p_beat_weak_1080p() {
        let cart = mk_cartridge();
        let mut node = mk_node(1, None, &[]);
        node.visual_cue = "helicopter rescue mountain".into();
        let node_emb = [1.0f32, 0.0f32];

        // 480p high accuracy + OCR/audio tag hit
        let mut a480 = mk_atom("a480", "src_480", "sc1", 0, 4000, ShotSize::WS, &[]);
        a480.width = 854;
        a480.height = 480;
        a480.embedding = vec![0.24, 0.9708];
        a480.ocr_text = "RESCUE".into();
        a480.audio_tags = vec!["helicopter".into()];

        // 1080p weak accuracy
        let mut a1080_weak = mk_atom("a1080w", "src_1080w", "sc2", 0, 4000, ShotSize::WS, &[]);
        a1080_weak.width = 1920;
        a1080_weak.height = 1080;
        a1080_weak.embedding = vec![0.09, 0.9959];

        // 1080p identical accuracy
        let mut a1080_eq = mk_atom("a1080eq", "src_1080eq", "sc3", 0, 4000, ShotSize::WS, &[]);
        a1080_eq.width = 1920;
        a1080_eq.height = 1080;
        a1080_eq.embedding = vec![0.24, 0.9708];
        a1080_eq.ocr_text = "RESCUE".into();
        a1080_eq.audio_tags = vec!["helicopter".into()];

        let (s480, _) = score_unary(&node, Some(&node_emb), &a480, &cart).unwrap();
        let (s1080_w, _) = score_unary(&node, Some(&node_emb), &a1080_weak, &cart).unwrap();
        let (s1080_eq, _) = score_unary(&node, Some(&node_emb), &a1080_eq, &cart).unwrap();
        assert!(s480 > s1080_w, "accurate 480p ({s480:.2}) must beat weak 1080p ({s1080_w:.2})");
        assert!(s1080_eq > s480, "equal-accuracy 1080p ({s1080_eq:.2}) must edge 480p ({s480:.2})");
    }

    #[test]
    fn test_visual_strategy_ironic_contrast_decouples_literal_narration() {
        use cinecore_ir::{SceneCard, VisualStrategy};
        let cart = mk_cartridge();

        // Narration praises brilliant billionaire victory, but visual_strategy is IronicContrast:
        // Editor intentionally wants an exhausted worker under rain, NOT gold coins/billionaire.
        let mut node = mk_node(1, None, &[]);
        node.narration = "Everything looked like a brilliant billionaire victory tonight.".into();
        node.visual_cue = "exhausted worker standing under rain".into();
        node.mood = Mood::Upbeat;
        node.visual_strategy = VisualStrategy::IronicContrast;
        node.visual_mood = Some(Mood::Tense);

        let mut a_literal = mk_atom("lit", "s1", "sc1", 0, 4000, ShotSize::MS, &[]);
        a_literal.ocr_text = "BILLIONAIRE VICTORY".into();
        a_literal.transcript = "brilliant billionaire victory tonight".into();
        a_literal.scene_card = Some(SceneCard {
            vibes: vec!["upbeat".into()],
            ..Default::default()
        });

        let mut a_contrast = mk_atom("irony", "s2", "sc2", 0, 4000, ShotSize::CU, &[]);
        a_contrast.ocr_text = "EXHAUSTED WORKER RAIN".into();
        a_contrast.scene_card = Some(SceneCard {
            literal_action: "exhausted worker standing under heavy rain".into(),
            vibes: vec!["tense_suspense".into()],
            ..Default::default()
        });

        let (s_lit, _) = score_unary(&node, None, &a_literal, &cart).unwrap();
        let (s_irony, r_irony) = score_unary(&node, None, &a_contrast, &cart).unwrap();
        assert!(
            s_irony > s_lit + 5.0,
            "IronicContrast visual_cue/visual_mood atom ({s_irony:.2}) must beat literal narration atom ({s_lit:.2}) [{r_irony}]"
        );
    }

    #[test]
    fn test_content_id_guardrail_breaks_continuous_source() {
        let mut cart = mk_cartridge();
        cart.max_continuous_source_ms = 4500;
        cart.same_source_penalty = 0.0;

        let mut a_src1_1 = mk_atom("src1_a", "film_src", "sc1", 0, 3000, ShotSize::WS, &[]);
        a_src1_1.embedding = vec![1.0, 0.0];
        a_src1_1.phash = "1111111111111111".into();

        let mut a_src1_2 = mk_atom("src1_b", "film_src", "sc2", 3000, 6000, ShotSize::MS, &[]);
        a_src1_2.embedding = vec![1.0, 0.0];
        a_src1_2.phash = "2222222222222222".into();

        let mut a_src2 = mk_atom("src2_a", "broll_alt", "sc3", 0, 3000, ShotSize::CU, &[]);
        a_src2.embedding = vec![0.92, 0.39];
        a_src2.phash = "ffffffffffffffff".into();

        let n1 = StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            ..mk_node(1, None, &[])
        };
        let n2 = StoryNode {
            id: 2,
            start_ms: 3000,
            end_ms: 6000,
            ..mk_node(2, None, &[])
        };
        let bp = DirectorBlueprint {
            nodes: vec![n1, n2],
            ..Default::default()
        };
        let vault = VaultStore {
            atoms: vec![a_src1_1, a_src1_2, a_src2],
            ..Default::default()
        };
        let embs = vec![vec![1.0f32, 0.0], vec![1.0f32, 0.0]];
        let solved = solve_sequence(&bp, &vault, &cart, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("src1_a"));
        assert_eq!(
            solved.nodes[1].chosen_atom_id.as_deref(),
            Some("src2_a"),
            "3000ms + 3000ms = 6000ms > 4500ms Content ID cap must switch away from film_src"
        );
    }

    #[test]
    fn test_eye_trace_and_directional_match_cut_bonuses() {
        let cart = mk_cartridge();
        let n1 = mk_node(1, None, &[]);
        let n2 = mk_node(2, None, &[]);

        let mut prev = mk_atom("p", "s1", "sc1", 0, 3000, ShotSize::WS, &[]);
        prev.eye_end = [0.62, 0.42];
        prev.cam_vec = [0.45, 0.0, 0.0];

        let mut aligned = mk_atom("a", "s2", "sc2", 0, 3000, ShotSize::MS, &[]);
        aligned.eye_start = [0.65, 0.44];
        aligned.cam_vec = [0.50, 0.02, 0.0];

        let mut clashing = mk_atom("c", "s3", "sc3", 0, 3000, ShotSize::MS, &[]);
        clashing.eye_start = [0.08, 0.88];
        clashing.cam_vec = [-0.50, 0.0, 0.0];

        let pen_aligned = transition_penalty(Some(&n1), &n2, &prev, &aligned, &cart);
        let pen_clashing = transition_penalty(Some(&n1), &n2, &prev, &clashing, &cart);
        assert!(
            pen_clashing > pen_aligned + 4.0,
            "Matching Eye-Trace + Match Cut ({pen_aligned:.2}) must heavily beat clashing cut ({pen_clashing:.2})"
        );
    }

    #[test]
    fn test_cut_on_action_and_macro_pacing_curve() {
        let mut atom = mk_atom("act", "s1", "sc1", 0, 8000, ShotSize::MS, &[]);
        atom.action_curve = vec![0.05, 0.06, 0.12, 0.68, 0.45, 0.15];
        let offset = compute_cut_on_action_offset_ms(&atom, 3000);
        assert!(
            offset >= 2000 && offset <= 5000,
            "Cut on action should enter shortly before peak index 3 (~4000ms), got {offset}ms"
        );

        let mut cart = mk_cartridge();
        cart.min_clip_ms = 1200;
        cart.max_clip_ms = 5000;
        let climax = macro_pacing_target_ms(75, 100, &cart);
        let resolution = macro_pacing_target_ms(92, 100, &cart);
        assert!(
            resolution > climax + 1200,
            "Resolution target ({resolution}ms) must relax noticeably vs climax ({climax}ms)"
        );
    }

    #[test]
    fn test_pack_affinity_and_detected_object_match_bonuses() {
        let cart = mk_cartridge();
        let mut node = mk_node(1, None, &[]);
        node.visual_cue = "cockpit radar screen glowing".into();
        node.pack_id = Some("mh370_cockpit".into());
        node.overlay_track_target = Some("radar screen".into());
        let node_emb = [1.0f32, 0.0f32];

        let mut a_match = mk_atom("a_pack_obj", "s1", "sc1", 0, 4000, ShotSize::MS, &[]);
        a_match.embedding = vec![0.5, 0.866];
        a_match.origin_packs = vec!["mh370_cockpit".into()];
        a_match.detected_objects = vec![
            cinecore_ir::DetectedObject {
                label: "radar screen".into(),
                score: 0.91,
                bbox: [0.1, 0.2, 0.4, 0.3],
            },
            cinecore_ir::DetectedObject {
                label: "cockpit".into(),
                score: 0.88,
                bbox: [0.0, 0.0, 0.9, 0.9],
            },
        ];

        let mut a_plain = mk_atom("a_plain", "s2", "sc2", 0, 4000, ShotSize::MS, &[]);
        a_plain.embedding = vec![0.5, 0.866];

        let (sc_m, reason_m) = score_unary(&node, Some(&node_emb), &a_match, &cart).unwrap();
        let (sc_p, _) = score_unary(&node, Some(&node_emb), &a_plain, &cart).unwrap();
        assert!(
            reason_m.contains("PackFit") && reason_m.contains("ObjMatch"),
            "Expected PackFit & ObjMatch in reason: {reason_m}"
        );
        assert!(
            sc_m > sc_p + 4.0,
            "Pack + Object bonus ({sc_m:.2}) must beat plain atom ({sc_p:.2})"
        );
    }

    #[test]
    fn test_smart_safe_crop_avoids_sub_penalty_and_allows_solve() {
        let cart = mk_cartridge();
        let node = mk_node(1, None, &[]);
        let emb = [1.0f32, 0.0f32];

        let mut a_cropped = mk_atom("nasa_sub_cropped", "s1", "sc1", 0, 5000, ShotSize::WS, &[]);
        a_cropped.embedding = vec![1.0, 0.0];
        a_cropped.has_burned_subs = true;
        a_cropped.crop_zoom = 1.48;
        a_cropped.crop_offset_y = -0.24;
        a_cropped.overlay_cropped_out = true;

        let mut a_clean = mk_atom("nasa_clean", "s2", "sc2", 0, 5000, ShotSize::WS, &[]);
        a_clean.embedding = vec![1.0, 0.0];

        let (sc_crop, reason_crop) = score_unary(&node, Some(&emb), &a_cropped, &cart).unwrap();
        let (sc_clean, _) = score_unary(&node, Some(&emb), &a_clean, &cart).unwrap();
        assert!(reason_crop.contains("SAFE-CROP(1.48x)"), "Unexpected reason: {reason_crop}");
        assert!(sc_clean > sc_crop, "Uncropped should win tie slightly");
        assert!(
            (sc_clean - sc_crop) < 0.5,
            "Cropped video penalty should stay light (<0.5), got {:.2}",
            sc_clean - sc_crop
        );
    }
}

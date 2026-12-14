use super::*;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct EditPackCandidate {
    pub(super) slot: String,
    pub(super) atom_id: String,
    pub(super) source_id: String,
    pub(super) source_title: String,
    pub(super) kind: String,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) scene_id: String,
    pub(super) shot_size: String,
    pub(super) has_lip_flap: bool,
    pub(super) siglip: f64,
    pub(super) recall_source: String,
    pub(super) prev_srt: String,
    pub(super) in_srt: String,
    pub(super) next_srt: String,
    pub(super) scene_context: String,
    pub(super) visual_tags: String,
    pub(super) event_arc_id: String,
    pub(super) chain_links: String,
    #[serde(default)]
    pub(super) has_burned_subs: bool,
    #[serde(default)]
    pub(super) has_streamer_pip: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct EditPackBeat {
    pub(super) beat_id: usize,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    pub(super) tier: String,
    pub(super) channel: String,
    pub(super) mood: String,
    pub(super) narration: String,
    pub(super) visual_cue: String,
    pub(super) status: String, // "REVIEW" | "AUTO_OK" | "GFX"
    pub(super) current_atom_id: String,
    pub(super) candidates: Vec<EditPackCandidate>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct EditPackSummary {
    pub(super) total_beats_in_range: usize,
    pub(super) review_beats: usize,
    pub(super) auto_ok_beats: usize,
    pub(super) gfx_beats: usize,
    pub(super) token_savings_pct: f64,
    pub(super) batches: Vec<String>,
}

pub(super) fn trunc_chars(s: &str, max_chars: usize) -> String {
    let normalized: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        normalized
    } else {
        let head: String = normalized
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect();
        format!("{head}…")
    }
}

pub(super) fn fmt_mmss(ms: u64) -> String {
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

pub(super) fn should_auto_accept_beat(
    sn: &SolvedNode,
    smart: bool,
    auto_accept_siglip: f64,
) -> bool {
    if !smart
        || sn.needs_refill
        || sn.node.tier != BeatTier::Broll
        || sn.node.channel.eq_ignore_ascii_case("gfx")
        || sn.node.pinned_atom_id.is_some()
        || sn.chosen_atom_id.is_none()
    {
        return false;
    }

    let chosen_id = sn.chosen_atom_id.as_deref().unwrap_or("");
    let top1_sig = sn
        .top_candidates
        .iter()
        .find(|c| c.atom_id == chosen_id)
        .or_else(|| sn.top_candidates.first())
        .map(|c| parse_siglip_reason(&c.reason))
        .unwrap_or(-1.0);
    if top1_sig < auto_accept_siglip {
        return false;
    }
    let top2_sig = sn
        .top_candidates
        .iter()
        .filter(|c| c.atom_id != chosen_id)
        .map(|c| parse_siglip_reason(&c.reason))
        .fold(f64::NEG_INFINITY, f64::max);
    top2_sig == f64::NEG_INFINITY || (top1_sig - top2_sig >= 0.025) || sn.top_candidates.len() < 2
}

pub(super) fn build_atom_context_envelope(
    atom: &MediaAtom,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    digests: &HashMap<String, VideoDigest>,
) -> (String, String, String, String) {
    let mut prev_parts: Vec<String> = Vec::new();
    let mut next_parts: Vec<String> = Vec::new();
    if !atom.is_photo() {
        if let Some(siblings) = by_source.get(atom.source_id.as_str()) {
            for sib in siblings {
                if sib.atom_id == atom.atom_id || sib.transcript.trim().is_empty() {
                    continue;
                }
                if sib.end_ms <= atom.start_ms.saturating_add(500)
                    && atom.start_ms.saturating_sub(sib.start_ms) <= 15_000
                {
                    prev_parts.push(sib.transcript.trim().to_string());
                } else if sib.start_ms >= atom.end_ms.saturating_sub(500)
                    && sib.start_ms.saturating_sub(atom.end_ms) <= 15_000
                {
                    next_parts.push(sib.transcript.trim().to_string());
                }
            }
        }
    }

    let prev_srt = trunc_chars(&prev_parts.join(" "), 80);
    let in_srt = trunc_chars(&atom.transcript, 80);
    let next_srt = trunc_chars(&next_parts.join(" "), 80);

    let mut ctx_parts: Vec<String> = Vec::new();
    if !atom.context_text.trim().is_empty() {
        ctx_parts.push(trunc_chars(&atom.context_text, 140));
    }
    if !atom.action_caption.trim().is_empty() {
        let ac = trunc_chars(&atom.action_caption, 90);
        if !ctx_parts
            .iter()
            .any(|p| p.to_lowercase().contains(&ac.to_lowercase()))
        {
            ctx_parts.push(ac);
        }
    }
    if prev_srt.is_empty() && in_srt.is_empty() && next_srt.is_empty() {
        if let Some(dg) = digests.get(&atom.source_id) {
            if !dg.summary_transcript.trim().is_empty() {
                let sc_txt = trunc_chars(&dg.summary_transcript, 100);
                if !ctx_parts
                    .iter()
                    .any(|p| p.to_lowercase().contains(&sc_txt.to_lowercase()))
                {
                    ctx_parts.push(format!("SourceCtx: {sc_txt}"));
                }
            } else if !dg.key_topics.is_empty() {
                ctx_parts.push(format!(
                    "Topics: {}",
                    dg.key_topics
                        .iter()
                        .take(6)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    }
    let scene_context = trunc_chars(&ctx_parts.join(" | "), 180);
    (prev_srt, in_srt, next_srt, scene_context)
}

pub(super) fn atom_compatible_for_node(node: &cinecore_ir::StoryNode, atom: &MediaAtom) -> bool {
    if !atom.clean {
        return false;
    }
    match node.media_mode {
        MediaMode::Photo if !atom.is_photo() => return false,
        MediaMode::Film if atom.is_photo() => return false,
        MediaMode::Interview if atom.phase != "interview" => return false,
        _ => {}
    }
    if let Some(req_scope) = &node.required_scope {
        if !atom.tags.iter().any(|t| t == req_scope) {
            return false;
        }
    }
    true
}

pub(super) fn too_close_in_pool(atom: &MediaAtom, picked: &[&MediaAtom]) -> bool {
    for other in picked {
        if other.atom_id == atom.atom_id {
            return true;
        }
        if !atom.is_photo()
            && !other.is_photo()
            && atom.source_id == other.source_id
            && atom.start_ms.abs_diff(other.start_ms) < 6_000
        {
            return true;
        }
        if !atom.phash.is_empty()
            && !other.phash.is_empty()
            && cinecore_solver::phash_hamming(&atom.phash, &other.phash) <= 4
        {
            return true;
        }
    }
    false
}

pub(super) fn make_edit_pack_candidate(
    slot_num: usize,
    atom: &MediaAtom,
    siglip: f64,
    recall_source: &str,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    digests: &HashMap<String, VideoDigest>,
) -> EditPackCandidate {
    let (prev_srt, in_srt, next_srt, scene_context) =
        build_atom_context_envelope(atom, by_source, digests);
    let visual_tags = atom
        .scene_card
        .as_ref()
        .map(|sc| {
            let vibe = sc.vibes.first().cloned().unwrap_or_default();
            format!("{}|{}|{}", sc.footage_type, sc.composition, vibe)
        })
        .unwrap_or_default();
    let chain_links = format!(
        "{}->{}->{}",
        atom.prev_atom_id.as_deref().unwrap_or("-"),
        atom.atom_id,
        atom.next_atom_id.as_deref().unwrap_or("-")
    );
    EditPackCandidate {
        slot: format!("C{slot_num}"),
        atom_id: atom.atom_id.clone(),
        source_id: atom.source_id.clone(),
        source_title: trunc_chars(&atom.source_title, 48),
        kind: atom.kind.clone(),
        start_ms: atom.start_ms,
        end_ms: atom.end_ms,
        scene_id: atom.scene_id.clone(),
        shot_size: format!("{:?}", atom.shot_size),
        has_lip_flap: atom.has_lip_flap,
        siglip,
        recall_source: recall_source.to_string(),
        prev_srt,
        in_srt,
        next_srt,
        scene_context,
        visual_tags,
        event_arc_id: atom.event_arc_id.clone(),
        chain_links,
        has_burned_subs: atom.has_burned_subs,
        has_streamer_pip: atom.has_streamer_pip,
    }
}

pub(super) fn collect_diverse_candidates_for_beat(
    sn: &SolvedNode,
    vs: &VaultStore,
    by_source: &HashMap<&str, Vec<&MediaAtom>>,
    atom_map: &HashMap<&str, &MediaAtom>,
    top_k: usize,
) -> Vec<EditPackCandidate> {
    let k = top_k.max(1);
    let mut picked_atoms: Vec<&MediaAtom> = Vec::new();
    let mut rows: Vec<(&MediaAtom, f64, &'static str)> = Vec::new();

    // Slot 1: always start with Cosine's chosen atom so LLM sees current pick vs alternatives
    if let Some(cid) = sn.chosen_atom_id.as_deref() {
        if let Some(&atom) = atom_map.get(cid) {
            if atom.clean {
                let sig = sn
                    .top_candidates
                    .iter()
                    .find(|c| c.atom_id == cid)
                    .map(|c| parse_siglip_reason(&c.reason))
                    .unwrap_or(0.0);
                picked_atoms.push(atom);
                rows.push((atom, sig, "cosine"));
            }
        }
    }

    // Reserve at least 1 slot for Context-Recall when k >= 3 so Cosine can't crowd out context hits
    let cosine_cap = if k >= 3 { k - 1 } else { k };
    for cand in &sn.top_candidates {
        if rows.len() >= cosine_cap {
            break;
        }
        let Some(&atom) = atom_map.get(cand.atom_id.as_str()) else {
            continue;
        };
        if !atom.clean || too_close_in_pool(atom, &picked_atoms) {
            continue;
        }
        let sig = parse_siglip_reason(&cand.reason);
        picked_atoms.push(atom);
        rows.push((atom, sig, "cosine"));
    }

    // Stage-1b Context Recall: scan SRT neighbors + VideoDigest + scene captions when cosine misses story context
    if rows.len() < k {
        let q_text = format!(
            "{} {} {}",
            sn.node.effective_cue(),
            sn.node.narration,
            sn.node.required_characters.join(" ")
        );
        let q_terms = cinecore_hunter::firewall::tokenize_terms(&q_text);
        if !q_terms.is_empty() {
            let mut ctx_scored: Vec<(usize, f64, &MediaAtom)> = Vec::new();
            let sig_lookup: HashMap<&str, f64> = sn
                .top_candidates
                .iter()
                .map(|c| (c.atom_id.as_str(), parse_siglip_reason(&c.reason)))
                .collect();

            for atom in &vs.atoms {
                if !atom_compatible_for_node(&sn.node, atom)
                    || too_close_in_pool(atom, &picked_atoms)
                {
                    continue;
                }
                let (prev_srt, in_srt, next_srt, scene_ctx) =
                    build_atom_context_envelope(atom, by_source, &vs.video_digests);
                let hay = format!(
                    "{} {} {} {} {}",
                    prev_srt, in_srt, next_srt, scene_ctx, atom.source_title
                );
                let h_terms = cinecore_hunter::firewall::tokenize_terms(&hay);
                let overlap = q_terms.intersection(&h_terms).count();
                if overlap >= 2 {
                    let sig = sig_lookup
                        .get(atom.atom_id.as_str())
                        .copied()
                        .unwrap_or(0.0);
                    ctx_scored.push((overlap, sig, atom));
                }
            }
            ctx_scored.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            });

            let mut added_ctx = 0usize;
            for (_, sig, atom) in ctx_scored {
                if rows.len() >= k || added_ctx >= 2 {
                    break;
                }
                if too_close_in_pool(atom, &picked_atoms) {
                    continue;
                }
                picked_atoms.push(atom);
                rows.push((atom, sig, "context"));
                added_ctx += 1;
            }
        }
    }

    // Backfill remaining slots up to k from Stage-1 Cosine list if still open
    for cand in &sn.top_candidates {
        if rows.len() >= k {
            break;
        }
        let Some(&atom) = atom_map.get(cand.atom_id.as_str()) else {
            continue;
        };
        if !atom.clean || too_close_in_pool(atom, &picked_atoms) {
            continue;
        }
        let sig = parse_siglip_reason(&cand.reason);
        picked_atoms.push(atom);
        rows.push((atom, sig, "cosine"));
    }

    rows.into_iter()
        .enumerate()
        .map(|(i, (atom, sig, rsrc))| {
            make_edit_pack_candidate(i + 1, atom, sig, rsrc, by_source, &vs.video_digests)
        })
        .collect()
}

pub(super) fn render_edit_pack_sheet_ffmpeg(
    batch_beats: &[EditPackBeat],
    atom_map: &HashMap<&str, &MediaAtom>,
    top_k: usize,
    out_jpg: &Path,
) -> Result<bool> {
    let review_beats: Vec<&EditPackBeat> = batch_beats
        .iter()
        .filter(|b| b.status == "REVIEW" && !b.candidates.is_empty())
        .collect();
    if review_beats.is_empty() {
        return Ok(false);
    }
    if let Some(p) = out_jpg.parent() {
        std::fs::create_dir_all(p)?;
    }

    let tmp_dir = out_jpg
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!("_ep_tmp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    let font_esc = resolve_audit_font_esc();

    let cols = top_k.max(1);
    let tile_w = 240usize;
    let tile_h = 136usize;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);

    let mut filter_parts: Vec<String> = Vec::new();
    let mut layout_coords: Vec<String> = Vec::new();
    let mut total_inputs = 0usize;

    for (r_idx, beat) in review_beats.iter().enumerate() {
        for c_idx in 0..cols {
            let cy = r_idx * tile_h;
            let cx = c_idx * tile_w;
            layout_coords.push(format!("{cx}_{cy}"));
            let idx = total_inputs;
            total_inputs += 1;

            if let Some(cand) = beat.candidates.get(c_idx) {
                let atom = atom_map.get(cand.atom_id.as_str()).copied();
                let img_src = atom.and_then(|a| {
                    [
                        a.thumb_path.as_str(),
                        a.filmstrip_path.as_str(),
                        a.uri.as_str(),
                    ]
                    .into_iter()
                    .find(|p| !p.is_empty() && Path::new(p).is_file())
                });
                if let Some(p) = img_src {
                    let p_path = Path::new(p);
                    let ext = p_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi") {
                        let ss = cand.start_ms as f64 / 1000.0;
                        cmd.args(["-ss", &format!("{ss:.2}"), "-i"]).arg(p_path);
                    } else {
                        cmd.args(["-loop", "1", "-t", "0.2", "-i"]).arg(p_path);
                    }
                } else {
                    cmd.args(["-f", "lavfi", "-i", "color=c=#141923:s=240x136:d=1"]);
                }

                let sp_flag = if cand.has_lip_flap { "SP" } else { "OK" };
                let recall_flag = if cand.recall_source == "context" {
                    "CTX"
                } else {
                    ""
                };
                let top_txt = format!(
                    "B{:03}-{} {} {} {}",
                    beat.beat_id,
                    cand.slot,
                    fmt_mmss(cand.start_ms),
                    sp_flag,
                    recall_flag
                );
                let src_short = trunc_chars(&cand.source_id, 14);
                let bot_txt = format!(
                    "Sig={:.2} | {} | {}",
                    cand.siglip, cand.shot_size, src_short
                );

                let top_f = tmp_dir.join(format!("t_{idx}.txt"));
                let bot_f = tmp_dir.join(format!("b_{idx}.txt"));
                std::fs::write(&top_f, top_txt.trim())?;
                std::fs::write(&bot_f, &bot_txt)?;
                let top_esc = top_f
                    .to_string_lossy()
                    .replace('\\', "/")
                    .replace(':', r"\:");
                let bot_esc = bot_f
                    .to_string_lossy()
                    .replace('\\', "/")
                    .replace(':', r"\:");

                let hdr_col = if c_idx == 0 {
                    "#14532d@0.88"
                } else {
                    "#0f172a@0.85"
                };
                filter_parts.push(format!(
                    "[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,setsar=1,\
                     scale={tile_w}:{tile_h}:force_original_aspect_ratio=decrease,\
                     pad={tile_w}:{tile_h}:(ow-iw)/2:(oh-ih)/2:color=#0b0f17,setsar=1,\
                     drawbox=x=0:y=0:w=iw:h=18:color={hdr_col}:t=fill,\
                     drawtext=fontfile='{font_esc}':textfile='{top_esc}':fontcolor=white:fontsize=11:x=4:y=4,\
                     drawbox=x=0:y=ih-16:w=iw:h=16:color=black@0.72:t=fill,\
                     drawtext=fontfile='{font_esc}':textfile='{bot_esc}':fontcolor=#cbd5e1:fontsize=10:x=4:y=h-13[v{idx}]"
                ));
            } else {
                cmd.args(["-f", "lavfi", "-i", "color=c=#0b0f17:s=240x136:d=1"]);
                filter_parts.push(format!(
                    "[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,setsar=1[v{idx}]"
                ));
            }
        }
    }

    if total_inputs == 1 {
        filter_parts.push("[v0]copy[final]".to_string());
    } else {
        let inputs: String = (0..total_inputs).map(|i| format!("[v{i}]")).collect();
        filter_parts.push(format!(
            "{inputs}xstack=inputs={total_inputs}:layout={}:fill=#0b0f17[final]",
            layout_coords.join("|")
        ));
    }

    let filter_script = tmp_dir.join("filter.txt");
    std::fs::write(&filter_script, filter_parts.join(";\n"))?;

    let status = cmd
        .arg("-filter_complex_script")
        .arg(&filter_script)
        .args(["-map", "[final]", "-frames:v", "1", "-q:v", "4"])
        .arg(out_jpg)
        .status()?;

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !status.success() {
        bail!("FFmpeg edit-pack sheet render failed with exit status {status}");
    }
    Ok(true)
}

pub(super) fn build_batch_brief_md(
    batch_num: usize,
    beats: &[EditPackBeat],
    sheet_name: Option<&str>,
    chains: &[ShotChainSuggestion],
) -> String {
    let mut md = format!("# EditPack Batch {batch_num:02} — Contextual Director Review\n\n");
    if let Some(sn) = sheet_name {
        md.push_str(&format!("- **Contact Sheet**: `{sn}` (Rows = `REVIEW` beats, Cols = `C1`..`Ck`; `C1` green = Cosine current pick)\n"));
    }
    md.push_str("- **Output Format**: Pick one `atom_id` per `REVIEW` beat into `lock.json` (`{\"picks\": {\"<beat_id>\": \"<atom_id>\"}, \"reject_atoms\": [...]}`), keeping every chosen `atom_id` unique.\n\n");

    if !chains.is_empty() {
        md.push_str("## Suggested Shot-Chains (Continuous In-Arc Sequences)\n");
        for ch in chains {
            let b_str = ch
                .beat_ids
                .iter()
                .map(|b| format!("B{b:03}"))
                .collect::<Vec<_>>()
                .join("->");
            let a_str = ch.atom_ids.join(" -> ");
            md.push_str(&format!(
                "- **{b_str}** (`{}` | `{}`): `{a_str}` — {}\n",
                ch.event_arc_id,
                ch.source_id,
                trunc_chars(&ch.summary, 95)
            ));
        }
        md.push('\n');
    }

    for b in beats {
        let t0 = fmt_mmss(b.start_ms);
        let t1 = fmt_mmss(b.end_ms);
        if b.status == "GFX" {
            md.push_str(&format!(
                "### B{:03} ({t0}-{t1}) [GFX | {}]\n- Narration: \"{}\"\n\n",
                b.beat_id,
                b.tier,
                trunc_chars(&b.narration, 110)
            ));
            continue;
        }
        if b.status == "AUTO_OK" {
            md.push_str(&format!(
                "### B{:03} ({t0}-{t1}) [AUTO_OK | keep `{}`]\n- Narration: \"{}\"\n\n",
                b.beat_id,
                b.current_atom_id,
                trunc_chars(&b.narration, 110)
            ));
            continue;
        }
        md.push_str(&format!(
            "### B{:03} ({t0}-{t1}) [REVIEW | {} | {} | current=`{}`]\n",
            b.beat_id, b.tier, b.mood, b.current_atom_id
        ));
        md.push_str(&format!(
            "- **Voice**: \"{}\"\n",
            trunc_chars(&b.narration, 140)
        ));
        md.push_str(&format!(
            "- **Visual Cue**: `{}`\n",
            trunc_chars(&b.visual_cue, 110)
        ));
        for c in &b.candidates {
            let sp = if c.has_lip_flap { "speech" } else { "silent" };
            let mut ctx_line = Vec::new();
            if !c.prev_srt.is_empty() {
                ctx_line.push(format!("prev:\"{}\"", c.prev_srt));
            }
            if !c.in_srt.is_empty() {
                ctx_line.push(format!("in:\"{}\"", c.in_srt));
            }
            if !c.next_srt.is_empty() {
                ctx_line.push(format!("next:\"{}\"", c.next_srt));
            }
            if !c.scene_context.is_empty() {
                ctx_line.push(c.scene_context.clone());
            }
            let ctx_joined = if ctx_line.is_empty() {
                c.source_title.clone()
            } else {
                ctx_line.join(" | ")
            };
            let arc_tag = if c.event_arc_id.is_empty() {
                String::new()
            } else {
                format!(" | arc={}", c.event_arc_id)
            };
            let link_tag = if c.chain_links.is_empty()
                || (c.chain_links.starts_with("-->") && c.chain_links.ends_with("->-"))
            {
                String::new()
            } else {
                format!(" | link={}", c.chain_links)
            };
            let mut flags_tag = String::new();
            if c.has_burned_subs {
                flags_tag.push_str(" | SUB!");
            }
            if c.has_streamer_pip {
                flags_tag.push_str(" | PIP!");
            }
            if b.tier == "hero" {
                flags_tag.push_str(&format!(" | [FACT-CHECK: {}]", c.source_title));
            }
            md.push_str(&format!(
                "  - **{}** `{}` [{} {} {} | Sig={:.3} | {} | {} | {}{arc_tag}{link_tag}{flags_tag}]: {}\n",
                c.slot,
                c.atom_id,
                c.kind,
                c.shot_size,
                sp,
                c.siglip,
                fmt_mmss(c.start_ms),
                c.recall_source,
                c.source_id,
                ctx_joined
            ));
        }
        md.push('\n');
    }
    md
}

pub(super) fn run_edit_pack_verb(
    solved_path: &Path,
    vault_path: &Path,
    out_dir: &Path,
    batch_size: usize,
    top_k: usize,
    start_beat: Option<usize>,
    end_beat: Option<usize>,
    smart: bool,
    auto_accept_siglip: f64,
) -> Result<EditPackSummary> {
    let solved = SolvedTimeline::load(solved_path)?;
    let vs = VaultStore::load(vault_path)?;
    std::fs::create_dir_all(out_dir)?;

    let atom_map: HashMap<&str, &MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut by_source: HashMap<&str, Vec<&MediaAtom>> = HashMap::new();
    for a in &vs.atoms {
        if a.clean {
            by_source.entry(a.source_id.as_str()).or_default().push(a);
        }
    }
    for list in by_source.values_mut() {
        list.sort_by_key(|a| a.start_ms);
    }

    let kept_solved: Vec<SolvedNode> = solved
        .nodes
        .iter()
        .filter(|sn| {
            start_beat.map(|s| sn.node.id >= s).unwrap_or(true)
                && end_beat.map(|e| sn.node.id <= e).unwrap_or(true)
        })
        .cloned()
        .collect();
    if kept_solved.is_empty() {
        bail!("No beats matched the requested range.");
    }

    let mut review_beats = 0usize;
    let mut auto_ok_beats = 0usize;
    let mut gfx_beats = 0usize;
    let mut packed_beats: Vec<EditPackBeat> = Vec::with_capacity(kept_solved.len());

    for sn in &kept_solved {
        let n = &sn.node;
        let current_atom_id = sn.chosen_atom_id.clone().unwrap_or_default();
        if n.channel.eq_ignore_ascii_case("gfx") {
            gfx_beats += 1;
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "GFX".into(),
                current_atom_id,
                candidates: Vec::new(),
            });
        } else if should_auto_accept_beat(sn, smart, auto_accept_siglip) {
            auto_ok_beats += 1;
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "AUTO_OK".into(),
                current_atom_id,
                candidates: Vec::new(),
            });
        } else {
            review_beats += 1;
            let candidates =
                collect_diverse_candidates_for_beat(sn, &vs, &by_source, &atom_map, top_k);
            packed_beats.push(EditPackBeat {
                beat_id: n.id,
                start_ms: n.start_ms,
                end_ms: n.end_ms,
                tier: format!("{:?}", n.tier),
                channel: n.channel.clone(),
                mood: format!("{:?}", n.mood),
                narration: n.narration.clone(),
                visual_cue: n.effective_cue(),
                status: "REVIEW".into(),
                current_atom_id,
                candidates,
            });
        }
    }

    let bsize = batch_size.max(1);
    let mut batch_files: Vec<String> = Vec::new();
    for (idx, (chunk, sn_chunk)) in packed_beats
        .chunks(bsize)
        .zip(kept_solved.chunks(bsize))
        .enumerate()
    {
        let bnum = idx + 1;
        let sheet_name = format!("batch_{bnum:02}_sheet.jpg");
        let brief_name = format!("batch_{bnum:02}_brief.md");
        let manifest_name = format!("batch_{bnum:02}_manifest.json");

        let has_sheet =
            render_edit_pack_sheet_ffmpeg(chunk, &atom_map, top_k, &out_dir.join(&sheet_name))?;
        let chains = detect_shot_chains(sn_chunk, &vs, 2);
        let brief_md = build_batch_brief_md(
            bnum,
            chunk,
            if has_sheet {
                Some(sheet_name.as_str())
            } else {
                None
            },
            &chains,
        );
        std::fs::write(out_dir.join(&brief_name), brief_md)?;
        std::fs::write(
            out_dir.join(&manifest_name),
            serde_json::to_string_pretty(chunk)?,
        )?;
        batch_files.push(brief_name);
    }

    let total = packed_beats.len();
    let token_savings_pct = if total == 0 {
        0.0
    } else {
        ((auto_ok_beats + gfx_beats) as f64 / total as f64) * 100.0
    };
    let summary = EditPackSummary {
        total_beats_in_range: total,
        review_beats,
        auto_ok_beats,
        gfx_beats,
        token_savings_pct,
        batches: batch_files,
    };
    std::fs::write(
        out_dir.join("edit_pack_summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )?;
    Ok(summary)
}

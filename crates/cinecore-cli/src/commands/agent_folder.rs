//! Offline, bounded agent handoff. Write the entry point last as a completion marker.
use super::*;
use cinecore_critic::editorial::EditorialPlan;
use serde_json::{json, Value};
use std::{collections::HashMap, fs, io::Write};

fn put(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(name))?;
    f.write_all(bytes)?;
    Ok(())
}

pub(super) fn create(
    dir: &Path,
    plan: &EditorialPlan,
    bp: Option<&DirectorBlueprint>,
    tl: Option<&SolvedTimeline>,
    vault: Option<&VaultStore>,
    index: Option<&UniversalHuntIndex>,
    style: Option<&CartridgeSpec>,
    prosody: Option<&VoiceProsodyProfile>,
) -> Result<Value> {
    let mut ids = std::collections::HashSet::new();
    anyhow::ensure!(
        plan.beats.iter().all(|b| ids.insert(b.id)),
        "Duplicate beat ID"
    );
    let nodes: Vec<_> = if let Some(bp) = bp {
        bp.nodes.iter().collect()
    } else {
        tl.into_iter()
            .flat_map(|t| t.nodes.iter().map(|s| &s.node))
            .collect()
    };
    let mut search = DirectorBlueprint::default();
    for (i, (b, n)) in plan.beats.iter().zip(&nodes).enumerate() {
        if n.required_source_id.is_some()
            || n.required_scene_id.is_some()
            || n.channel.eq_ignore_ascii_case("gfx")
        {
            continue;
        }
        if let Some(t) = tl {
            if b.chosen.is_some() && b.blockers.is_empty() && !t.nodes[i].needs_search(0.085) {
                continue;
            }
        } else if b.eligible_takes.unwrap_or_default() > 0 {
            continue;
        }
        search.nodes.push((*n).clone());
    }
    let queries = cinecore_hunter::plan_concept_packs_from_blueprint(&search, None, 0.085, 0);
    let mut qids = HashMap::new();
    for (i, q) in queries.iter().enumerate() {
        for id in &q.beat_ids {
            qids.insert(*id, i);
        }
    }
    let atoms: HashMap<_, _> = vault
        .into_iter()
        .flat_map(|v| &v.atoms)
        .map(|a| (a.atom_id.as_str(), a))
        .collect();
    let mut candidates: HashMap<usize, Vec<_>> = HashMap::new();
    if let Some(ix) = index {
        for (i, c) in ix.candidates.iter().enumerate() {
            for id in c
                .origin_packs
                .iter()
                .filter_map(|p| p.strip_prefix("beat_")?.parse::<usize>().ok())
            {
                candidates.entry(id).or_default().push((i, c));
            }
        }
    }
    if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("beats"))?;
    put(dir, "search.json", &serde_json::to_vec_pretty(&queries)?)?;
    let edits = match (tl, vault, style) {
        (Some(t), Some(v), Some(s)) => cinecore_ir::edit_decisions(t, v, s),
        _ => Vec::new(),
    };
    let mut accents: HashMap<usize, Vec<Value>> = HashMap::new();
    let cues = if let (Some(t), Some(v), Some(s)) = (tl, vault, style) {
        let mix = build_sound_design_plan(t, v, s, prosody);
        let gfx = build_motion_gfx_plan(t, v, s, prosody, index);
        for cue in &mix.sfx_cues {
            accents
                .entry(cue.beat_id)
                .or_default()
                .push(json!({"sfx":cue.kind,"at_ms":cue.start_ms}));
        }
        for cue in &mix.foley_cues {
            accents
                .entry(cue.beat_id)
                .or_default()
                .push(json!({"foley":cue.kind,"at_ms":cue.start_ms}));
        }
        for cue in &gfx.punch_ins {
            accents.entry(cue.beat_id).or_default().push(
                json!({"push_peak_ms":cue.start_ms+cue.duration_ms.saturating_sub(cue.hold_ms)}),
            );
        }
        for cue in &gfx.kinetic_callouts {
            accents
                .entry(cue.beat_id)
                .or_default()
                .push(json!({"callout_ms":cue.start_ms}));
        }
        put(dir, "sound.json", &serde_json::to_vec_pretty(&mix)?)?;
        put(dir, "graphics.json", &serde_json::to_vec_pretty(&gfx)?)?;
        true
    } else {
        false
    };
    let mut queue = Vec::new();
    for (i, (b, n)) in plan.beats.iter().zip(nodes).enumerate() {
        let source=b.chosen.as_deref().and_then(|id|atoms.get(id)).map(|a|json!({
            "source_id":a.source_id,"sound_in_selection":b.source_in_us.zip(b.source_out_us).map(|(s,e)|a.sound_window((s/1000).saturating_sub(a.start_ms),e.div_ceil(1000).saturating_sub(a.start_ms))),"observations":a.observations,
            "unverified":a.tags.iter().any(|v|v=="internet_unverified")
        }));
        let hits = candidates.get(&b.id).map(Vec::as_slice).unwrap_or_default();
        let mut domains = std::collections::HashSet::new();
        let preview:Vec<_>=hits.iter().filter(|(_,c)|domains.insert((&c.provider,&c.domain))).take(3)
            .map(|(j,c)|json!({"index":j,"domain":c.domain,"provider":c.provider,"kind":c.kind,"title":c.title.chars().take(140).collect::<String>()})).collect();
        let q = qids.get(&b.id);
        let priority = if !b.blockers.is_empty() {
            0
        } else if !b.review.is_empty() {
            1
        } else if q.is_some() {
            2
        } else {
            3
        };
        let row = json!({"beat":b,"edit":edits.get(i),"accents":accents.get(&b.id).map(Vec::as_slice).unwrap_or_default(),"intent":n.intent,"mood":n.mood,"locked_source":n.required_source_id,"locked_scene":n.required_scene_id,
            "previous":i.checked_sub(1).map(|j|plan.beats[j].id),"next":plan.beats.get(i+1).map(|a|a.id),
            "source":source,"search_index":q,"discovery_only":preview,"candidate_count":hits.len()});
        put(
            dir,
            &format!("beats/{}.json", b.id),
            &serde_json::to_vec_pretty(&row)?,
        )?;
        queue.push((
            priority,
            b.id,
            b.blockers
                .first()
                .or_else(|| b.review.first())
                .map(|x| x.chars().take(96).collect::<String>()),
        ));
    }
    queue.sort_by_key(|x| x.0);
    put(dir, "queue.json", &serde_json::to_vec(&queue)?)?;
    let summary = json!({"status":plan.status,"stage":plan.stage,"beats":plan.beats.len(),"blocked":plan.blocked_beats.len(),"review":plan.review_beats.len(),
        "global_issue_count":plan.blocking_issues.len(),"queries_planned":queries.len(),"cue_sheets":cues,
        "account_quota":{"policy":"local_first_review_by_value","meter":"unavailable","cloud_model_calls_allowed":0},
        "first":queue.iter().filter(|x|x.0<3).take(5).collect::<Vec<_>>(),"entry":dir.join("START.md")});
    put(
        dir,
        "project.json",
        &serde_json::to_vec_pretty(
            &json!({"project":plan.project,"summary":summary,"global_issues":plan.blocking_issues,"premixed":plan.premixed,"duration_ms":plan.duration_ms,"recording":plan.recording}),
        )?,
    )?;
    put(dir, "START.md", include_bytes!("agent_start.md"))?;
    Ok(summary)
}

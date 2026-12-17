//! Rank indexed scores against the actual edit, without decoding media.
use super::*;
use anyhow::Context;
use cinecore_ir::{Mood, MusicStructureMap, ShotRole};
use serde_json::json;

fn fit(bp: &DirectorBlueprint, t: &MusicStructureMap, plugin: &str) -> Option<(f64, f64, f64)> {
    let len = bp.nodes.last()?.end_ms;
    if len == 0
        || t.validate().is_err()
        || t.energy_step_ms == 0
        || t.energy_curve.is_empty()
        || t.duration_ms < len
        || (t.energy_curve.len() as u64) < len.div_ceil(t.energy_step_ms)
    {
        return None;
    }
    let mut cost = 0.;
    let mut weight = 0.;
    let mut affinity = 0.;
    let mut peak = 0.0_f64;
    let mood = t.mood.trim().to_lowercase();
    for n in &bp.nodes {
        let (desired, genre) = match n.mood {
            Mood::Action => (0.82, "tension_rising"),
            Mood::Tense => (0.61, "tension_rising"),
            Mood::Curious => (0.44, "investigative_dark"),
            Mood::Sad | Mood::Reflective => (0.20, "documentary_warm"),
            Mood::Nostalgic | Mood::Warm => (0.35, "documentary_warm"),
            Mood::Funny | Mood::Upbeat => (0.63, "upbeat"),
            Mood::Neutral => (
                0.40,
                match plugin {
                    "tstudio_tribute" => "epic_tribute",
                    "investigative_news" => "investigative_dark",
                    "phephim_recap" => "tension_rising",
                    _ => "documentary_warm",
                },
            ),
        };
        let protected = n.important_audio();
        let desired = if protected { 0.16 } else { desired };
        let exact = serde_json::to_value(n.mood).ok()?;
        let related = mood == genre
            || exact.as_str() == Some(mood.as_str())
            || (mood == "epic_tribute" && matches!(n.mood, Mood::Nostalgic | Mood::Action))
            || (mood == "investigative_dark" && n.mood == Mood::Tense);
        let mut start = n.start_ms;
        while start < n.end_ms {
            let i = start / t.energy_step_ms;
            let stop = n.end_ms.min((i + 1).saturating_mul(t.energy_step_ms));
            let value = *t.energy_curve.get(i as usize)? as f64;
            peak = peak.max(value);
            let w = (stop - start) as f64 * if protected { 1.6 } else { 1. };
            weight += w;
            if related {
                affinity += w;
            }
            cost += w * (desired - value).abs();
            start = stop;
        }
        if let Some(drop) = t.drop_ms.filter(|x| *x >= n.start_ms && *x < n.end_ms) {
            if protected {
                return None;
            }
            let at = n.start_ms + n.action_ms().ok().flatten().unwrap_or(0);
            if !matches!(n.shot_role(), ShotRole::Action) && n.tier != BeatTier::Hero {
                cost += 0.12 * len as f64;
            } else if at.abs_diff(drop) <= 350 {
                cost -= 0.05 * len as f64;
            }
        }
    }
    if peak < 0.05 || weight == 0. {
        return None;
    }
    let matched = affinity / weight;
    let error = (cost / weight).max(0.);
    if matched < 0.20 || error > 0.38 {
        return None;
    }
    Some((0.65 * (1. - error) + 0.35 * matched, matched, error))
}

pub(super) fn choose(bp: &mut DirectorBlueprint, plugin: &str, project: &Path) -> Result<()> {
    let root = std::env::var_os("CINECORE_MUSIC_VAULT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| "music_vault".into());
    let index = root.join("music_vault.json");
    let mut choices = Vec::new();
    let mut checked = 0;
    if index.is_file() {
        let raw = std::fs::read_to_string(index)?;
        let data: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        for row in data["tracks"].as_array().context("Missing music tracks")? {
            checked += 1;
            let Ok(mut t) = serde_json::from_value::<MusicStructureMap>(row.clone()) else {
                continue;
            };
            let path = root.join(&t.path);
            if !path.is_file() {
                continue;
            }
            if let Some(size) = row["fingerprint"][1].as_u64() {
                if !path.metadata().is_ok_and(|m| m.len() == size) {
                    continue;
                }
            }
            if let Some(ns) = row["fingerprint"][2].as_u64() {
                let actual = path
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                if actual.is_none_or(|t| t.as_nanos().abs_diff(ns as u128) > 1000) {
                    continue;
                }
            }
            let Some((score, matched, error)) = fit(bp, &t, plugin) else {
                continue;
            };
            t.path = path.to_string_lossy().into_owned();
            choices.push((score, t, matched, error, row["license"].clone()));
        }
    }
    choices.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    let top:Vec<_>=choices.iter().take(5).map(|(score,t,matched,error,license)|json!({
        "path":t.path,"fit":score,"mood_coverage":matched,"energy_cost":error,"license":license
    })).collect();
    let report = json!({"checked":checked,"eligible":choices.len(),"ranking":top,
        "selected":choices.first().map(|c|&c.1.path),"rights_verified_by_engine":false});
    std::fs::write(
        project.join("music_selection.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    if let Some((_, t, ..)) = choices.into_iter().next() {
        bp.bgm_path = t.path.clone();
        bp.music_structure = Some(t);
    } else {
        eprintln!("No suitable indexed music. Leaving the music bed empty.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editorial_music_follows_order_and_rejects_unrelated_tracks() {
        let mut bp = DirectorBlueprint {
            nodes: vec![
                cinecore_ir::StoryNode {
                    mood: Mood::Sad,
                    end_ms: 2000,
                    ..Default::default()
                },
                cinecore_ir::StoryNode {
                    mood: Mood::Action,
                    start_ms: 2000,
                    end_ms: 4000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut t:MusicStructureMap=serde_json::from_value(json!({"duration_ms":4000,"energy_step_ms":1000,"energy_curve":[0.2,0.2,0.8,0.8],"mood":"tension_rising","energy_phases":[{"start_ms":0,"end_ms":4000,"level":"rolling","target_shot_ms":[1000,2000]}]})).unwrap();
        assert!(fit(&bp, &t, "").is_some());
        t.energy_curve.reverse();
        assert!(fit(&bp, &t, "").is_none());
        t.energy_curve.reverse();
        t.mood = "unrelated".into();
        assert!(fit(&bp, &t, "").is_none());
        t.mood = "documentary_warm".into();
        bp.nodes[0].tier = BeatTier::Quote;
        t.drop_ms = Some(800);
        assert!(fit(&bp, &t, "").is_none());
    }
}

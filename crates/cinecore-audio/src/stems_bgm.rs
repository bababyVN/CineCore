use anyhow::{bail, Context, Result};
use cinecore_ir::{BeatTier, Energy, MusicStructureMap, StoryNode};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
struct StemResult {
    stems: HashMap<String, String>,
}

/// Build an FFmpeg `volume='if(between(t,a,b),v, ...)'` expression for 1 stem across timeline beats.
pub fn build_stem_volume_expr(stem: &str, nodes: &[StoryNode], music_map: Option<&MusicStructureMap>) -> String {
    let mut terms: Vec<(f64, f64, f64)> = Vec::new();
    let default_v: f64 = match stem {
        "drums" | "melody" => 0.78,
        "bass" => 0.90,
        _ => 0.85,
    };

    for n in nodes {
        let s = n.start_ms as f64 / 1000.0;
        let e = n.end_ms as f64 / 1000.0;
        if e <= s {
            continue;
        }
        let mid = (n.start_ms + n.end_ms) / 2;
        let is_hard_stop = music_map
            .map(|m| m.hard_stops.iter().any(|hs| hs.start_ms < n.end_ms && hs.end_ms > n.start_ms))
            .unwrap_or(false);
        let is_climax = music_map
            .and_then(|m| m.energy_phases.iter().find(|p| p.start_ms <= mid && mid < p.end_ms))
            .is_some_and(|p| p.level == Energy::Climax);

        let v: f64 = if n.tier == BeatTier::Quote || is_hard_stop {
            match stem {
                "drums" | "melody" => 0.12,
                "bass" => 0.45,
                _ => 0.20,
            }
        } else if n.is_breather || is_climax {
            1.0
        } else {
            match stem {
                "melody" => 0.48,
                "drums" => 0.62,
                "bass" => 0.82,
                _ => 0.68,
            }
        };
        if (v - default_v).abs() > 0.03 {
            terms.push((s, e, v));
        }
    }

    if terms.is_empty() {
        return format!("{default_v:.2}");
    }
    let mut expr = format!("{default_v:.2}");
    for (s, e, v) in terms.into_iter().take(48).rev() {
        expr = format!("if(between(t,{s:.3},{e:.3}),{v:.2},{expr})");
    }
    expr
}

/// Separate `bgm_path` into 4 stems (`bass`, `drums`, `melody`, `other`) via `workers/music_stems.py`
/// and mix them dynamically over the timeline into `out_wav`.
pub fn arrange_four_stem_bgm(
    bgm_path: &Path,
    nodes: &[StoryNode],
    music_map: Option<&MusicStructureMap>,
    out_wav: &Path,
    py_exe: &Path,
    stems_script: &Path,
    stems_cache_dir: &Path,
) -> Result<PathBuf> {
    if !bgm_path.is_file() {
        bail!("BGM not found: {}", bgm_path.display());
    }
    if !stems_script.is_file() {
        bail!("Missing music_stems worker: {}", stems_script.display());
    }
    if let Some(p) = out_wav.parent() {
        std::fs::create_dir_all(p)?;
    }

    let out = Command::new(py_exe)
        .env("PYTHONUTF8", "1")
        .arg(stems_script)
        .arg(bgm_path)
        .args(["--out-dir"])
        .arg(stems_cache_dir)
        .output()
        .with_context(|| format!("Failed spawning {}", stems_script.display()))?;
    if !out.status.success() {
        bail!("music_stems.py failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let raw_json = String::from_utf8_lossy(&out.stdout);
    let last_line = raw_json.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or(&raw_json);
    let parsed: StemResult = serde_json::from_str(last_line.trim_start_matches('\u{feff}'))
        .context("Invalid JSON from music_stems.py")?;

    let order = ["bass", "drums", "melody", "other"];
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    let mut filter_parts = Vec::new();
    let mut mix_labels = Vec::new();
    for (idx, name) in order.iter().enumerate() {
        let p = parsed.stems.get(*name).with_context(|| format!("Missing stem {name}"))?;
        cmd.args(["-i", p]);
        let expr = build_stem_volume_expr(name, nodes, music_map);
        filter_parts.push(format!("[{idx}:a]volume='{expr}':eval=frame[s{idx}]"));
        mix_labels.push(format!("[s{idx}]"));
    }
    let fg = format!(
        "{};{}amix=inputs=4:duration=longest:normalize=0,alimiter=limit=0.95[out]",
        filter_parts.join(";"),
        mix_labels.concat()
    );
    let status = cmd
        .args(["-filter_complex", &fg, "-map", "[out]", "-ar", "44100", "-ac", "2", "-c:a", "pcm_s16le"])
        .arg(out_wav)
        .status()
        .context("Failed executing ffmpeg 4-stem BGM mix")?;
    if !status.success() || !out_wav.is_file() {
        bail!("ffmpeg 4-stem BGM arrangement failed");
    }
    Ok(out_wav.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_stem_volume_expr_ducks_drums_and_melody_on_quotes_while_keeping_bass() {
        let mut q = StoryNode::default();
        q.id = 1;
        q.start_ms = 0;
        q.end_ms = 2000;
        q.tier = BeatTier::Quote;

        let mut b = StoryNode::default();
        b.id = 2;
        b.start_ms = 2000;
        b.end_ms = 4000;
        b.is_breather = true;

        let d_expr = build_stem_volume_expr("drums", &[q.clone(), b.clone()], None);
        let b_expr = build_stem_volume_expr("bass", &[q, b], None);
        assert!(d_expr.contains("between(t,0.000,2.000),0.12"));
        assert!(d_expr.contains("between(t,2.000,4.000),1.00"));
        assert!(b_expr.contains("between(t,0.000,2.000),0.45"));
    }
}

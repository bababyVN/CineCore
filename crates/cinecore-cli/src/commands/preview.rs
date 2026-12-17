use super::*;
use serde_json::{json, Value};
use std::fs;
use std::hash::Hasher;
use std::io::Read;

fn fingerprint(path: &Path) -> Result<String> {
    // Cache invalidation, not a trust or security decision.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut file = fs::File::open(path)?;
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        h.write(&buf[..n]);
    }
    Ok(format!("{:016x}", h.finish()))
}

/// Link this exact solve to its actual exported media, including voice overrides,
/// mastered music, stems, speed fits and baked graphics. A re-cut invalidates it.
pub(super) fn remember_export(
    solved: &Path, vault: &Path, draft: &Path, gfx: &[&Path],
) -> Result<()> {
    let doc = draft.join("draft_content.json");
    let refs: Vec<String> = gfx.iter().filter_map(|g| fingerprint(g).ok()).collect();
    let receipt = json!({
        "draft": draft, "content": fingerprint(&doc)?, "solved": fingerprint(solved)?,
        "vault": fingerprint(vault)?, "gfx": refs,
    });
    fs::write(solved.with_extension("review.json"), serde_json::to_vec_pretty(&receipt)?)?;
    Ok(())
}

pub(super) fn matching_export(solved: &Path, vault: &Path, gfx: Option<&Path>) -> Option<PathBuf> {
    let r: Value = serde_json::from_slice(&fs::read(solved.with_extension("review.json")).ok()?).ok()?;
    let draft = PathBuf::from(r["draft"].as_str()?);
    if r["solved"] != fingerprint(solved).ok()? || r["vault"] != fingerprint(vault).ok()?
        || r["content"] != fingerprint(&draft.join("draft_content.json")).ok()? {
        return None;
    }
    if let Some(path) = gfx {
        let hash = fingerprint(path).ok()?;
        if !r["gfx"].as_array()?.iter().any(|v| v == &hash) { return None; }
    }
    Some(draft)
}

struct ReviewTemp(PathBuf);

impl Drop for ReviewTemp {
    fn drop(&mut self) {
        // Only the private directory created by create_dir for this invocation.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn review_python() -> PathBuf {
    let mut py = python_gpu_exe();
    if std::env::var_os("CINECORE_PYTHON").is_none()
        && !Command::new(&py).args(["-c", "import numpy"]).output().is_ok_and(|p| p.status.success()) {
        py = if cfg!(windows) { "python" } else { "python3" }.into();
    }
    py
}

pub(super) fn render_draft(
    draft: &Path, out: &Path, height: u32, fps: u32, proxy: bool,
    max_seconds: Option<f64>, hud: Option<&Path>, replace: bool,
) -> Result<()> {
    let mut proc = Command::new(review_python());
    proc.env("PYTHONUTF8", "1")
        .arg(worker_script_path().with_file_name("draft_preview.py"))
        .arg("--draft").arg(draft)
        .arg("--out").arg(out)
        .arg("--height").arg(height.to_string())
        .arg("--fps").arg(fps.to_string())
        .arg("--cli").arg(std::env::current_exe()?);
    if proxy { proc.arg("--proxy"); }
    if replace { proc.arg("--replace"); }
    if let Some(s) = max_seconds {
        if !s.is_finite() || s <= 0.0 { bail!("--max-seconds must be positive"); }
        proc.arg("--max-seconds").arg(s.to_string());
    }
    if let Some(path) = hud { proc.arg("--hud").arg(path); }
    if !proc.status()?.success() { bail!("Draft preview failed"); }
    Ok(())
}

pub(super) fn run_preview_render(
    solved_path: &Path,
    vault_path: &Path,
    out_path: &Path,
    gfx_plan_path: Option<&Path>,
    fps: u32,
    height: u32,
    no_hud: bool,
    max_seconds: Option<f64>,
) -> Result<()> {
    let hud = (!no_hud).then_some(solved_path);
    let fps = fps.clamp(6, 60);
    let height = height.clamp(240, 2160).next_multiple_of(2);
    if let Some(draft) = matching_export(solved_path, vault_path, gfx_plan_path) {
        println!("Previewing matched export {}", draft.display());
        return render_draft(&draft, out_path, height, fps, false, max_seconds, hud, true);
    }

    // Before export, use the same draft builder. Do not maintain a second
    // timeline by concatenating individually rounded source durations.
    let mut tl = SolvedTimeline::load(solved_path)?;
    let mut vs = VaultStore::load(vault_path)?;
    let base_dirs = [solved_path.parent(), vault_path.parent(), gfx_plan_path.and_then(Path::parent)];
    let resolve = |p: &mut String| {
        if !p.is_empty() && !Path::new(p).is_file() {
            if let Some(file) = base_dirs.iter().flatten().map(|d| d.join(&*p)).find(|f| f.is_file()) {
                *p = file.to_string_lossy().to_string();
            }
        }
    };
    resolve(&mut tl.voice_path);
    resolve(&mut tl.bgm_path);
    for p in tl.bgm_by_mood.values_mut() { resolve(p); }
    for a in &mut vs.atoms { resolve(&mut a.uri); }
    let spec = load_style_plugin(Path::new("plugins"), &tl.cartridge_name)
        .map(|(_, spec, _)| spec)
        .unwrap_or_else(|_| serde_json::from_value(json!({"name":tl.cartridge_name})).unwrap());
    let pros = (!tl.voice_path.is_empty()).then(|| analyze_voice_prosody(Path::new(&tl.voice_path)).ok()).flatten();
    let grid = (!tl.bgm_path.is_empty()).then(|| detect_bgm_downbeats(Path::new(&tl.bgm_path)).ok()).flatten();
    let sp = build_sound_design_plan_with_grid(&tl, &vs, &spec, pros.as_ref(), grid.as_ref());
    let mut gp = if let Some(path) = gfx_plan_path {
        MotionGfxPlan::load(path)?
    } else {
        build_motion_gfx_plan(&tl, &vs, &spec, pros.as_ref(), None)
    };
    for c in &mut gp.html_overlays { resolve(&mut c.rendered_path); }
    for c in &mut gp.newspaper_cards { resolve(&mut c.rendered_path); }
    for c in &mut gp.split_screens { resolve(&mut c.rendered_path); }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!("cinecore-review-{}-{stamp}", std::process::id()));
    fs::create_dir(&path)?;
    let tmp = ReviewTemp(path);
    let draft = export_capcut_v9_studio(
        &tl, &vs, &spec, &tmp.0.join("assets"), Some(&tmp.0), Some("preview"),
        false, true, Some(&sp), Some(&gp), &CapCutExportOptions::default(),
    )?;
    println!("Previewing pre-export edit with the CapCut track builder");
    render_draft(&draft.draft_dir, out_path, height, fps, false, max_seconds, hud, true)
}

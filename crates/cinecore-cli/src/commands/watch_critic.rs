use super::*;
use std::fs;

fn score_declined(before: f64, after: f64) -> bool {
    after + 1e-6 < before
}

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    blueprint: Option<PathBuf>,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long, default_value = "top15_docu")]
    plugin: String,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    /// auto, local, ollama (installed model only), gemini or openai (explicit model and cloud opt-in).
    #[arg(long, default_value = "auto")]
    backend: String,
    /// Review only the hook, drop and weak beats. Auto stays local in this mode.
    #[arg(long)]
    targeted: bool,
    #[arg(long)]
    model: Option<String>,
    /// Inspect a finished mix instead of rendering a proxy.
    #[arg(long)]
    video: Option<PathBuf>,
    #[arg(long)]
    max_seconds: Option<f64>,
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true")]
    apply: bool,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        blueprint,
        gfx_plan,
        plugin,
        plugins_dir,
        out_dir,
        backend,
        targeted,
        model,
        video,
        max_seconds,
        apply,
    } = args;
    std::fs::create_dir_all(&out_dir)?;
    let render = video.is_none();
    let preview_mp4 = video.unwrap_or_else(|| out_dir.join("preview_480p.mp4"));
    let audit_before_dir = out_dir.join("audit_before");
    let patches_json = out_dir.join("critic_patches.json");

    if render {
        run_preview_render(
            &solved,
            &vault,
            &preview_mp4,
            gfx_plan.as_deref(),
            15,
            480,
            false,
            max_seconds,
        )?;
    } else if !preview_mp4.is_file() {
        bail!("Missing review video");
    }
    let (rep_before, _) = run_audit_with_video(
        &solved,
        &vault,
        &plugin,
        &plugins_dir,
        &audit_before_dir,
        None,
        gfx_plan.as_deref(),
        8.5,
        Some(&preview_mp4),
    )?;
    let audit_json = audit_before_dir.join("audit_report.json");

    let py = python_gpu_exe();
    let wc_script = worker_script_path()
        .parent()
        .map(|d| d.join("watch_critic.py"))
        .unwrap_or_else(|| PathBuf::from("workers/watch_critic.py"));
    let mut wc = Command::new(&py);
    wc.arg(&wc_script)
        .arg("--video")
        .arg(&preview_mp4)
        .arg("--solved")
        .arg(&solved)
        .arg("--audit")
        .arg(&audit_json)
        .arg("--out-patches")
        .arg(&patches_json)
        .args(["--backend", &backend]);
    if targeted {
        wc.arg("--targeted");
    }
    if let Some(id) = model {
        wc.arg("--model").arg(id);
    }
    let wc_out = wc.output()?;
    if !wc_out.status.success() {
        bail!(
            "watch_critic.py failed: {}",
            String::from_utf8_lossy(&wc_out.stderr).trim()
        );
    }
    print!("{}", String::from_utf8_lossy(&wc_out.stdout));

    let raw_p = std::fs::read_to_string(&patches_json)?;
    let ops = parse_critic_patches(&raw_p)?;
    if apply && !ops.is_empty() {
        let review_queue = solved.with_extension("review_queue.json");
        let mut originals: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
        for path in [Some(&solved), blueprint.as_ref(), gfx_plan.as_ref(), Some(&review_queue)]
            .into_iter()
            .flatten()
        {
            originals.push((path.clone(), path.is_file().then(|| fs::read(path)).transpose()?));
        }
        let mut bp_opt = blueprint
            .as_ref()
            .filter(|p| p.is_file())
            .map(|p| DirectorBlueprint::load(p))
            .transpose()?;
        let mut tl = SolvedTimeline::load(&solved)?;
        let mut gp_opt = gfx_plan
            .as_ref()
            .filter(|p| p.is_file())
            .map(|p| MotionGfxPlan::load(p))
            .transpose()?;
        let vs = VaultStore::load(&vault)?;
        let pat_rep = apply_critic_patches(
            &ops,
            bp_opt.as_mut(),
            Some(&mut tl),
            gp_opt.as_mut(),
            Some(&vs),
        );
        if let (Some(bp), Some(bp_path)) = (bp_opt.as_ref(), blueprint.as_ref()) {
            bp.save(bp_path)?;
        }
        tl.save(&solved)?;
        let spec=resolve_cartridge_or_plugin(None,Some(plugin.clone()),&plugins_dir)?;
        let alignment=solved.with_extension("solver_tmp").join("alignment_report.json");
        cut::write_review_queue(&solved,&tl,&vs,&spec,alignment.is_file().then_some(alignment.as_path()))?;
        if let (Some(gp), Some(gp_path)) = (gp_opt.as_ref(), gfx_plan.as_ref()) {
            gp.save(gp_path)?;
        }
        // The patch is not considered evaluated until the picture is rendered
        // again. The old implementation audited metadata only, which could
        // report an improvement that never reached the review video.
        run_preview_render(
            &solved,
            &vault,
            &preview_mp4,
            gfx_plan.as_deref(),
            15,
            480,
            false,
            max_seconds,
        )?;
        let audit_after_dir = out_dir.join("audit_after");
        let (mut rep_after, _) = run_audit_with_video(
            &solved,
            &vault,
            &plugin,
            &plugins_dir,
            &audit_after_dir,
            None,
            gfx_plan.as_deref(),
            8.5,
            Some(&preview_mp4),
        )?;
        let mut reverted = false;
        if score_declined(rep_before.overall_score, rep_after.overall_score) {
            for (path, bytes) in &originals {
                if let Some(bytes) = bytes {
                    fs::write(path, bytes)?;
                } else if path.is_file() {
                    fs::remove_file(path)?;
                }
            }
            run_preview_render(
                &solved,
                &vault,
                &preview_mp4,
                gfx_plan.as_deref(),
                15,
                480,
                false,
                max_seconds,
            )?;
            let rollback_dir = out_dir.join("audit_rollback");
            let (rollback, _) = run_audit_with_video(
                &solved,
                &vault,
                &plugin,
                &plugins_dir,
                &rollback_dir,
                None,
                gfx_plan.as_deref(),
                8.5,
                Some(&preview_mp4),
            )?;
            rep_after = rollback;
            reverted = true;
        }
        if !pat_rep.missing_beats.is_empty() {
            let missing_p = out_dir.join("missing_beats.json");
            let json = serde_json::to_string_pretty(&pat_rep.missing_beats)?;
            std::fs::write(&missing_p, json)?;
            println!(
                "WatchCritic Refill Needed: {} beat(s) flagged in {}",
                pat_rep.missing_beats.len(),
                missing_p.display()
            );
        }
        println!(
                    "WatchCritic {} {}/{} patches | Score Before={:.2} (Grade {}) -> After={:.2} (Grade {})",
                    if reverted { "Reverted" } else { "Applied" },
                    pat_rep.applied,
                    pat_rep.total_ops,
                    rep_before.overall_score,
                    rep_before.grade,
                    rep_after.overall_score,
                    rep_after.grade,
                );
    } else {
        println!(
            "WatchCritic Dry-Run | Score={:.2} (Grade {}) | ProposedPatches={}",
            rep_before.overall_score,
            rep_before.grade,
            ops.len(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::score_declined;

    #[test]
    fn rollback_only_when_score_declines() {
        assert!(score_declined(8.0, 7.99));
        assert!(!score_declined(8.0, 8.0));
        assert!(!score_declined(8.0, 8.01));
    }
}

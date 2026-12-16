use super::*;
use anyhow::Context;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    html: Option<PathBuf>,
    #[arg(long)]
    template: Option<String>,
    #[arg(long, default_value = "{}")]
    data: String,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, default_value_t = 1920)]
    width: u32,
    #[arg(long, default_value_t = 1080)]
    height: u32,
    #[arg(long, default_value_t = 3.5)]
    duration: f64,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long)]
    transparent: bool,
    #[arg(long, default_value = "")]
    aspect: String,
    #[arg(long, default_value = "auto")]
    theme: String,
    #[arg(long)]
    preview_strip: Option<PathBuf>,
    #[arg(long)]
    preview_only: bool,
    #[arg(long)]
    gfx_plan: Option<PathBuf>,
    #[arg(long)]
    beat_id: Option<usize>,
    #[arg(long, default_value_t = 0)]
    start_ms: u64,
    #[arg(long)]
    word_events: Option<String>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        html,
        template,
        data,
        out,
        width,
        height,
        duration,
        fps,
        transparent,
        aspect,
        theme,
        preview_strip,
        preview_only,
        gfx_plan,
        beat_id,
        start_ms,
        word_events,
    } = args;
    if !preview_only && out.is_none() {
        bail!("Provide --out <path> (or pass --preview-only --preview-strip <png>)");
    }
    let aspect_norm = aspect.trim().to_ascii_lowercase();
    let (eff_w, eff_h) = if (aspect_norm == "9:16"
        || aspect_norm == "vertical"
        || aspect_norm == "shorts"
        || aspect_norm == "portrait")
        && width == 1920
        && height == 1080
    {
        (1080u32, 1920u32)
    } else {
        (width, height)
    };
    let parsed_word_events: Vec<WordEvent> = if let Some(we_raw) = word_events {
        let wt = we_raw.trim();
        if Path::new(wt).is_file() {
            let raw = std::fs::read_to_string(wt)?;
            serde_json::from_str(raw.trim_start_matches('\u{feff}'))?
        } else {
            serde_json::from_str(wt)?
        }
    } else {
        Vec::new()
    };
    let stem_path = out
        .as_ref()
        .or(preview_strip.as_ref())
        .context("Need --out or --preview-strip")?;
    let html_path = if let Some(h) = html {
        h
    } else if let Some(tpl) = template {
        let trimmed = data.trim();
        let mut data_val: serde_json::Value = if Path::new(trimmed).is_file() {
            let raw = std::fs::read_to_string(trimmed)?;
            serde_json::from_str(raw.trim_start_matches('\u{feff}'))?
        } else {
            serde_json::from_str(trimmed)?
        };
        if let Some(obj) = data_val.as_object_mut() {
            if !aspect.trim().is_empty() && !obj.contains_key("aspect") {
                obj.insert("aspect".into(), serde_json::json!(aspect));
            }
            if !theme.trim().is_empty() && theme != "auto" && !obj.contains_key("theme") {
                obj.insert("theme".into(), serde_json::json!(theme));
            }
            let tpl_lc = tpl.trim().to_ascii_lowercase();
            if matches!(tpl_lc.as_str(), "2d_cutout_collage" | "cutout_collage") {
                let raw_src = obj
                    .get("source_image")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| {
                        obj.get("cutout_path")
                            .and_then(|v| v.as_str())
                            .filter(|p| !p.trim().to_ascii_lowercase().ends_with(".png"))
                            .map(str::to_string)
                    });
                if let Some(src_img) = raw_src.filter(|p| Path::new(p).is_file()) {
                    let cut_png = stem_path.with_file_name(format!(
                        "{}_sam2_cutout.png",
                        stem_path.file_stem().and_then(|s| s.to_str()).unwrap_or("gfx")
                    ));
                    let py = python_gpu_exe();
                    let script = worker_script_path().with_file_name("sam2_cutout.py");
                    if script.is_file() {
                        let mut scmd = std::process::Command::new(&py);
                        scmd.env("PYTHONUTF8", "1")
                            .arg(&script)
                            .args(["--input", &src_img, "--out"])
                            .arg(&cut_png);
                        if let Some(tgt) = obj.get("cutout_target").and_then(|v| v.as_str()) {
                            scmd.args(["--target", tgt]);
                        }
                        if let Ok(hf) = std::env::var("HF_HOME") {
                            scmd.env("HF_HOME", hf);
                        }
                        if scmd.status().is_ok_and(|s| s.success()) && cut_png.is_file() {
                            obj.insert(
                                "cutout_path".into(),
                                serde_json::json!(cut_png.to_string_lossy().to_string()),
                            );
                        }
                    }
                }
            }
        }
        let html_str = render_template_html(&tpl, &data_val, transparent)?;
        let gen_html = stem_path.with_extension("html");
        if let Some(p) = gen_html.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&gen_html, html_str)?;
        gen_html
    } else {
        bail!("Provide either --html <path> or --template <name> (see assets/gfx_templates)");
    };

    let render_opts = HtmlRenderOptions {
        width: eff_w,
        height: eff_h,
        fps,
        duration_s: duration,
        transparent,
        word_events: parsed_word_events,
    };

    if let Some(strip_path) = preview_strip {
        let srep = render_html_preview_strip(&html_path, &strip_path, &render_opts)?;
        println!(
            "HTML5/SVG GFX Preview Strip -> {} ({}x{}, alpha={})",
            srep.out_path, srep.width, srep.height, srep.transparent
        );
    }

    if !preview_only {
        let out_path = out.expect("checked above");
        let rep = render_html_to_video(&html_path, &out_path, &render_opts)?;
        println!(
            "HTML5/SVG GFX Rendered -> {} ({}x{} @ {}fps, {} frames, alpha={})",
            rep.out_path, rep.width, rep.height, rep.fps, rep.frames, rep.transparent
        );

        if let Some(gp_path) = gfx_plan {
            let mut gp = if gp_path.is_file() {
                MotionGfxPlan::load(&gp_path)?
            } else {
                MotionGfxPlan {
                    project_name: "CineCore9".into(),
                    punch_ins: Vec::new(),
                    kinetic_callouts: Vec::new(),
                    split_screens: Vec::new(),
                    newspaper_cards: Vec::new(),
                    html_overlays: Vec::new(),
                    stats: GfxStats {
                        total_punch_ins: 0,
                        total_kinetic_callouts: 0,
                        total_split_screens: 0,
                        total_newspaper_cards: 0,
                        visual_interrupts_per_min: 0.0,
                    },
                }
            };
            gp.html_overlays.push(HtmlGfxCue {
                beat_id: beat_id.unwrap_or(1),
                start_ms,
                duration_ms: (duration * 1000.0).round() as u64,
                html_path: html_path.to_string_lossy().to_string(),
                transparent,
                rendered_path: out_path.to_string_lossy().to_string(),
            });
            gp.save(&gp_path)?;
            println!("Registered HtmlGfxCue -> {}", gp_path.display());
        }
    }
    Ok(())
}

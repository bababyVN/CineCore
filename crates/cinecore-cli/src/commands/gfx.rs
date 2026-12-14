use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    html: Option<PathBuf>,
    #[arg(long)]
    template: Option<String>,
    #[arg(long, default_value = "{}")]
    data: String,
    #[arg(long)]
    out: PathBuf,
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
        gfx_plan,
        beat_id,
        start_ms,
        word_events,
    } = args;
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
    let html_path = if let Some(h) = html {
        h
    } else if let Some(tpl) = template {
        let trimmed = data.trim();
        let data_val: serde_json::Value = if Path::new(trimmed).is_file() {
            let raw = std::fs::read_to_string(trimmed)?;
            serde_json::from_str(raw.trim_start_matches('\u{feff}'))?
        } else {
            serde_json::from_str(trimmed)?
        };
        let html_str = render_template_html(&tpl, &data_val, transparent)?;
        let gen_html = out.with_extension("html");
        if let Some(p) = gen_html.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&gen_html, html_str)?;
        gen_html
    } else {
        bail!("Provide either --html <path> or --template <stat_bar|timeline|quote_card|comparison|map_route|headline_card|kinetic_metaphor>");
    };

    let rep = render_html_to_video(
        &html_path,
        &out,
        &HtmlRenderOptions {
            width,
            height,
            fps,
            duration_s: duration,
            transparent,
            word_events: parsed_word_events,
        },
    )?;
    println!(
        "HTML5/SVG GFX Rendered -> {} ({}x{} @ {}fps, {} frames, alpha={})",
        rep.out_path, rep.width, rep.height, rep.fps, rep.frames, rep.transparent
    );

    if let Some(gp_path) = gfx_plan {
        let mut gp = if gp_path.is_file() {
            MotionGfxPlan::load(&gp_path)?
        } else {
            MotionGfxPlan {
                project_name: "CineCore5".into(),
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
            rendered_path: out.to_string_lossy().to_string(),
        });
        gp.save(&gp_path)?;
        println!("Registered HtmlGfxCue -> {}", gp_path.display());
    }
    Ok(())
}

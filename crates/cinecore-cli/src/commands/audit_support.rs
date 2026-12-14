use super::*;

pub(super) fn resolve_audit_font_esc() -> String {
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for c in candidates {
        if Path::new(c).is_file() {
            return c.replace('\\', "/").replace(':', r"\:");
        }
    }
    "arial".to_string()
}

pub(super) fn render_audit_reel_ffmpeg(
    tl: &SolvedTimeline,
    vs: &VaultStore,
    rep: &TimelineCritiqueReport,
    out_jpg: &Path,
) -> Result<()> {
    if tl.nodes.is_empty() {
        bail!("Cannot render audit reel: SolvedTimeline has 0 beats.");
    }
    if let Some(p) = out_jpg.parent() {
        std::fs::create_dir_all(p)?;
    }

    let atom_map: HashMap<&str, &cinecore_ir::MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let weak_map: HashMap<usize, &cinecore_critic::BeatCritique> =
        rep.weak_beats.iter().map(|w| (w.beat_id, w)).collect();

    let tmp_dir = out_jpg
        .parent()
        .unwrap_or(Path::new("."))
        .join("_audit_tmp");
    std::fs::create_dir_all(&tmp_dir)?;
    let font_esc = resolve_audit_font_esc();

    let tiles = tl.nodes.iter().take(24).collect::<Vec<_>>();
    let cols = 4usize.min(tiles.len()).max(1);
    let rows = (tiles.len() + cols - 1) / cols;
    let tile_w = 360usize;
    let tile_h = 202usize;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);

    let mut filter_parts: Vec<String> = Vec::new();
    let mut layout_coords: Vec<String> = Vec::new();

    for (idx, sn) in tiles.iter().enumerate() {
        let n = &sn.node;
        let atom = sn
            .chosen_atom_id
            .as_deref()
            .and_then(|aid| atom_map.get(aid).copied());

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
            let is_vid = matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi");
            if is_vid {
                let ss = atom.map(|a| a.start_ms as f64 / 1000.0).unwrap_or(0.0);
                cmd.args(["-ss", &format!("{ss:.2}"), "-i"]).arg(p_path);
            } else {
                cmd.args(["-loop", "1", "-t", "0.2", "-i"]).arg(p_path);
            }
        } else {
            cmd.args(["-f", "lavfi", "-i", "color=c=#141923:s=360x202:d=1"]);
        }

        let shot = atom
            .map(|a| format!("{:?}", a.shot_size))
            .unwrap_or_else(|| "NONE".into());
        let bug_flag = if atom.map(|a| a.has_corner_bug).unwrap_or(false) {
            " BUG"
        } else {
            ""
        };
        let weak_flag = if let Some(wb) = weak_map.get(&n.id) {
            format!(" LOW:{:.1}", wb.overall_score)
        } else {
            " OK".into()
        };
        let top_txt = format!(
            "N{:02} {:.1}-{:.1}s [{:?}] {}{}{}",
            n.id,
            n.start_ms as f64 / 1000.0,
            n.end_ms as f64 / 1000.0,
            n.tier,
            shot,
            bug_flag,
            weak_flag
        );
        let cue_short: String = n.effective_cue().chars().take(40).collect();
        let bot_txt = format!("{:?} | {}", n.mood, cue_short.replace('\n', " "));

        let top_f = tmp_dir.join(format!("t_{idx}.txt"));
        let bot_f = tmp_dir.join(format!("b_{idx}.txt"));
        std::fs::write(&top_f, &top_txt)?;
        std::fs::write(&bot_f, &bot_txt)?;

        let top_esc = top_f
            .to_string_lossy()
            .replace('\\', "/")
            .replace(':', r"\:");
        let bot_esc = bot_f
            .to_string_lossy()
            .replace('\\', "/")
            .replace(':', r"\:");

        let box_col = if weak_map.contains_key(&n.id) {
            "#7f1d1d@0.85"
        } else {
            "black@0.72"
        };
        let mut chain = format!(
            "[{idx}:v]trim=end_frame=1,setpts=PTS-STARTPTS,scale={tile_w}:{tile_h}:force_original_aspect_ratio=decrease,\
             pad={tile_w}:{tile_h}:(ow-iw)/2:(oh-ih)/2:color=#0b0f17,setsar=1,\
             drawbox=x=0:y=0:w=iw:h=24:color={box_col}:t=fill,\
             drawtext=fontfile='{font_esc}':textfile='{top_esc}':fontcolor=white:fontsize=13:x=6:y=5,\
             drawbox=x=0:y=ih-22:w=iw:h=22:color=black@0.72:t=fill,\
             drawtext=fontfile='{font_esc}':textfile='{bot_esc}':fontcolor=#cbd5e1:fontsize=12:x=6:y=h-17"
        );
        chain.push_str(&format!("[v{idx}]"));
        filter_parts.push(chain);

        let cx = (idx % cols) * tile_w;
        let cy = (idx / cols) * tile_h;
        layout_coords.push(format!("{cx}_{cy}"));
    }

    let grid_w = cols * tile_w;
    let has_voice = !tl.voice_path.is_empty() && Path::new(&tl.voice_path).is_file();
    if has_voice {
        cmd.arg("-i").arg(&tl.voice_path);
    }

    let grid_lbl = if tiles.len() == 1 {
        "[v0]".to_string()
    } else {
        let inputs: String = (0..tiles.len()).map(|i| format!("[v{i}]")).collect();
        filter_parts.push(format!(
            "{inputs}xstack=inputs={}:layout={}:fill=#0b0f17[grid]",
            tiles.len(),
            layout_coords.join("|")
        ));
        "[grid]".to_string()
    };

    let _ = rows;
    if has_voice {
        let v_idx = tiles.len();
        filter_parts.push(format!(
            "[{v_idx}:a]aformat=channel_layouts=mono,showwavespic=s={grid_w}x84:colors=#38bdf8|#0ea5e9[wave]"
        ));
        filter_parts.push(format!("{grid_lbl}[wave]vstack=inputs=2[final]"));
    } else {
        filter_parts.push(format!("{grid_lbl}copy[final]"));
    }

    let status = cmd
        .args([
            "-filter_complex",
            &filter_parts.join(";"),
            "-map",
            "[final]",
            "-frames:v",
            "1",
            "-q:v",
            "2",
        ])
        .arg(out_jpg)
        .status()?;

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !status.success() {
        bail!("FFmpeg audit_reel render failed with exit status {status}");
    }
    Ok(())
}

pub(super) fn run_audit_verb(
    solved: &Path,
    vault: &Path,
    plugin: &str,
    plugins_dir: &Path,
    out_dir: &Path,
    sound_plan: Option<&Path>,
    gfx_plan: Option<&Path>,
    threshold: f64,
) -> Result<(TimelineCritiqueReport, PathBuf)> {
    std::fs::create_dir_all(out_dir)?;
    let mut tl = SolvedTimeline::load(solved)?;
    let vs = VaultStore::load(vault)?;
    let spec = resolve_cartridge_or_plugin(None, Some(plugin.to_string()), plugins_dir)?;
    let sp = match sound_plan {
        Some(p) if p.is_file() => Some(SoundDesignPlan::load(p)?),
        _ => None,
    };
    let mut gp = match gfx_plan {
        Some(p) if p.is_file() => Some(MotionGfxPlan::load(p)?),
        _ => None,
    };
    let rep = critique_and_refine(
        &mut tl,
        &vs,
        &spec,
        sp.as_ref(),
        gp.as_mut(),
        threshold,
        false,
    );
    rep.save(&out_dir.join("audit_report.json"))?;
    std::fs::write(out_dir.join("audit_report.md"), rep.to_markdown())?;
    let reel_jpg = out_dir.join("audit_reel.jpg");
    render_audit_reel_ffmpeg(&tl, &vs, &rep, &reel_jpg)?;
    Ok((rep, reel_jpg))
}

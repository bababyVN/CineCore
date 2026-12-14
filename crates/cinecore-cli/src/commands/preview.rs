use super::*;

pub(super) fn escape_ffmpeg_drawtext(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '%' => out.push_str("\\%"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub(super) fn resolve_existing_file(raw: &str, base_dirs: &[&Path]) -> Option<PathBuf> {
    if raw.trim().is_empty() {
        return None;
    }
    let p = Path::new(raw);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    for dir in base_dirs {
        let candidate = dir.join(raw);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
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
    let tl = SolvedTimeline::load(solved_path)?;
    let vs = VaultStore::load(vault_path)?;
    let gp_opt = gfx_plan_path.map(|p| MotionGfxPlan::load(p)).transpose()?;

    let solved_dir = solved_path.parent().unwrap_or(Path::new("."));
    let vault_dir = vault_path.parent().unwrap_or(Path::new("."));
    let gfx_dir = gfx_plan_path.and_then(|p| p.parent()).unwrap_or(solved_dir);
    let base_dirs = [solved_dir, vault_dir, gfx_dir, Path::new(".")];

    let h = height.max(240).next_multiple_of(2);
    let w = ((h * 16) / 9).next_multiple_of(2);
    let use_fps = fps.clamp(6, 60);

    let atom_map: HashMap<&str, &MediaAtom> =
        vs.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();
    let mut gfx_by_beat: HashMap<usize, PathBuf> = HashMap::new();
    if let Some(gp) = gp_opt.as_ref() {
        for sp in &gp.split_screens {
            if let Some(p) = resolve_existing_file(&sp.rendered_path, &base_dirs) {
                gfx_by_beat.entry(sp.beat_id).or_insert(p);
            }
        }
        for nc in &gp.newspaper_cards {
            if let Some(p) = resolve_existing_file(&nc.rendered_path, &base_dirs) {
                gfx_by_beat.entry(nc.beat_id).or_insert(p);
            }
        }
        for ho in &gp.html_overlays {
            if !ho.transparent {
                if let Some(p) = resolve_existing_file(&ho.rendered_path, &base_dirs) {
                    gfx_by_beat.insert(ho.beat_id, p);
                }
            }
        }
    }

    let font_arg = if Path::new("C:/Windows/Fonts/consola.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/consola.ttf':"
    } else if Path::new("C:/Windows/Fonts/arial.ttf").is_file() {
        "fontfile='C\\:/Windows/Fonts/arial.ttf':"
    } else {
        ""
    };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seg_dir = std::env::temp_dir().join(format!(
        "cinecore_preview_segs_{}_{}",
        std::process::id(),
        stamp
    ));
    std::fs::create_dir_all(&seg_dir)?;

    let max_ms_limit = max_seconds.map(|s| (s.max(0.5) * 1000.0).round() as u64);
    let mut seg_paths: Vec<PathBuf> = Vec::new();
    let mut used_nvenc = true;
    let mut rendered_beats = 0usize;

    for (idx, sn) in tl.nodes.iter().enumerate() {
        let n = &sn.node;
        if let Some(limit) = max_ms_limit {
            if n.start_ms >= limit {
                break;
            }
        }
        let mut dur_ms = n.duration_ms().max(300);
        if let Some(limit) = max_ms_limit {
            dur_ms = dur_ms.min(limit.saturating_sub(n.start_ms)).max(250);
        }
        let dur_s = dur_ms as f64 / 1000.0;

        let chosen_atom = sn
            .chosen_atom_id
            .as_deref()
            .and_then(|aid| atom_map.get(aid).copied());
        let gfx_override = gfx_by_beat.get(&n.id).cloned();

        let (src_path_opt, is_photo, src_start_ms) = if let Some(gp) = gfx_override {
            let ext = gp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let photo_ext = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp");
            (Some(gp), photo_ext, 0u64)
        } else if let Some(atom) = chosen_atom {
            let resolved = resolve_existing_file(&atom.uri, &base_dirs);
            let photo = atom.is_photo()
                || resolved
                    .as_ref()
                    .and_then(|p| p.extension())
                    .and_then(|e| e.to_str())
                    .map(|e| {
                        matches!(
                            e.to_ascii_lowercase().as_str(),
                            "jpg" | "jpeg" | "png" | "webp" | "bmp"
                        )
                    })
                    .unwrap_or(false);
            (resolved, photo, atom.start_ms)
        } else {
            (None, false, 0u64)
        };

        let mut vf = format!(
            "scale=w={w}:h={h}:force_original_aspect_ratio=decrease,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,fps={use_fps},format=yuv420p"
        );
        if !no_hud {
            let aid_short = sn.chosen_atom_id.as_deref().unwrap_or("none");
            let aid_trim: String = aid_short.chars().take(28).collect();
            let hud_label = escape_ffmpeg_drawtext(&format!(
                "B{:03} | {:?} | {} | {:.1}s",
                n.id, n.tier, aid_trim, dur_s
            ));
            vf.push_str(&format!(
                ",drawtext={font_arg}text='{hud_label}':x=14:y=14:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.68:boxborderw=5"
            ));
        }

        let seg_out = seg_dir.join(format!("seg_{idx:04}.mp4"));
        let encode_seg = |codec: &str| -> Result<()> {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
            match &src_path_opt {
                Some(p) if is_photo => {
                    cmd.args(["-loop", "1", "-t"])
                        .arg(format!("{dur_s:.3}"))
                        .arg("-i")
                        .arg(p);
                }
                Some(p) => {
                    let ss_s = src_start_ms as f64 / 1000.0;
                    cmd.args(["-ss"])
                        .arg(format!("{ss_s:.3}"))
                        .args(["-t"])
                        .arg(format!("{dur_s:.3}"))
                        .arg("-i")
                        .arg(p);
                }
                None => {
                    cmd.args(["-f", "lavfi", "-i"]).arg(format!(
                        "color=c=0x10141c:s={w}x{h}:r={use_fps}:d={dur_s:.3}"
                    ));
                }
            }
            cmd.args(["-t"])
                .arg(format!("{dur_s:.3}"))
                .args(["-vf", &vf, "-an", "-c:v", codec]);
            if codec == "h264_nvenc" {
                cmd.args(["-preset", "p4", "-cq", "28"]);
            } else {
                cmd.args(["-preset", "veryfast", "-crf", "26"]);
            }
            cmd.arg(&seg_out);
            let st = cmd.output()?;
            if !st.status.success() {
                bail!(
                    "{codec} failed for beat {}: {}",
                    n.id,
                    String::from_utf8_lossy(&st.stderr).trim()
                );
            }
            Ok(())
        };

        if used_nvenc {
            if encode_seg("h264_nvenc").is_err() {
                used_nvenc = false;
                encode_seg("libx264")?;
            }
        } else {
            encode_seg("libx264")?;
        }
        seg_paths.push(seg_out);
        rendered_beats += 1;
    }

    if seg_paths.is_empty() {
        let _ = std::fs::remove_dir_all(&seg_dir);
        bail!("PreviewRender found 0 segments to render");
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let concat_list = seg_dir.join("concat.txt");
    let mut concat_body = String::new();
    for p in &seg_paths {
        let norm = p
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        concat_body.push_str(&format!("file '{norm}'\n"));
    }
    std::fs::write(&concat_list, concat_body)?;

    let voice_opt = resolve_existing_file(&tl.voice_path, &base_dirs);
    let bgm_opt = resolve_existing_file(&tl.bgm_path, &base_dirs);

    let mut mux = Command::new("ffmpeg");
    mux.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ])
    .arg(&concat_list);
    match (voice_opt.as_ref(), bgm_opt.as_ref()) {
        (Some(vp), Some(bp)) => {
            mux.arg("-i").arg(vp).arg("-i").arg(bp).args([
                "-filter_complex",
                "[1:a]aformat=sample_rates=48000:channel_layouts=stereo[v];\
                     [2:a]aformat=sample_rates=48000:channel_layouts=stereo,volume=0.16[b];\
                     [v][b]amix=inputs=2:duration=first:dropout_transition=2[aout]",
                "-map",
                "0:v",
                "-map",
                "[aout]",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
            ]);
        }
        (Some(vp), None) => {
            mux.arg("-i").arg(vp).args([
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
            ]);
        }
        (None, Some(bp)) => {
            mux.arg("-i").arg(bp).args([
                "-filter_complex",
                "[1:a]volume=0.25[aout]",
                "-map",
                "0:v",
                "-map",
                "[aout]",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
            ]);
        }
        (None, None) => {
            mux.args(["-map", "0:v", "-c:v", "copy"]);
        }
    }
    mux.arg(out_path);
    let mux_out = mux.output()?;
    let _ = std::fs::remove_dir_all(&seg_dir);
    if !mux_out.status.success() {
        bail!(
            "PreviewRender final mux failed: {}",
            String::from_utf8_lossy(&mux_out.stderr).trim()
        );
    }

    let bytes = std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "PreviewRender Complete -> {} | beats={} | {}x{}@{}fps | encoder={} | size={:.2} MB | voice={} | bgm={}",
        out_path.display(),
        rendered_beats,
        w,
        h,
        use_fps,
        if used_nvenc { "h264_nvenc" } else { "libx264" },
        bytes as f64 / (1024.0 * 1024.0),
        voice_opt.is_some(),
        bgm_opt.is_some(),
    );
    Ok(())
}

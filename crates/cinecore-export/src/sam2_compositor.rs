use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn composite_subject(
    sn: &cinecore_ir::SolvedNode,
    atom: &MediaAtom,
    mut effective_uri: String,
    effective_is_photo: bool,
    sam2_script: &Path,
    sam2_dir: &Path,
    py_exe: &Path,
    pending_sam2_overlays: &mut Vec<(u64, u64, String)>,
) -> (String, bool) {
    let n = &sn.node;
    let mut sam2_video_replaced = false;
    if !effective_is_photo
        && sam2_script.is_file()
        && (n.overlay_track_target.is_some() || n.text_behind_subject.is_some())
        && Path::new(&effective_uri).is_file()
    {
        let _ = fs::create_dir_all(&sam2_dir);
        let mode_fx = if n.text_behind_subject.is_some()
            || n.overlay_track_mode.eq_ignore_ascii_case("text_behind")
        {
            "text_behind"
        } else if n.overlay_track_mode.eq_ignore_ascii_case("spotlight") {
            "spotlight"
        } else {
            "callout"
        };
        let target_prompt = n.overlay_track_target.as_deref().unwrap_or("person");
        let track_label = n.overlay_track_label.as_deref().unwrap_or("");
        let text_behind = n.text_behind_subject.as_deref().unwrap_or("");
        let Ok(window) = sn.playback(atom, None) else { return (effective_uri, false) };
        let track_start_ms = window.start_us / 1000;
        let track_dur_ms = window.duration_us / 1000;
        let sam2_key = stable_hash_str(&format!(
            "{}:{}:{}:{}:{}:{}:{track_start_ms}:{track_dur_ms}",
            effective_uri, n.id, mode_fx, target_prompt, track_label, text_behind
        ));
        let track_json = sam2_dir.join(format!("track_b{:03}_{:016x}.json", n.id, sam2_key));


        if mode_fx == "callout" {
            if !track_json.is_file() {
                let mut cmd = Command::new(&py_exe);
                if let Ok(hf) = env::var("HF_HOME") {
                    cmd.env("HF_HOME", hf);
                } else {
                    cmd.env("HF_HOME", cinecore_ir::cache_root().join("hf"));
                }
                cmd.arg(&sam2_script)
                    .args(["--mode", "track", "--video"])
                    .arg(&effective_uri)
                    .args([
                        "--start-ms",
                        &track_start_ms.to_string(),
                        "--duration-ms",
                        &track_dur_ms.to_string(),
                        "--target",
                        target_prompt,
                        "--mode-fx",
                        "callout",
                        "--label",
                        track_label,
                        "--fps",
                        "15",
                        "--out-json",
                    ])
                    .arg(&track_json);
                let _ = cmd.status();
            }
            if track_json.is_file() {
                let webm_out =
                    sam2_dir.join(format!("callout_b{:03}_{:016x}.webm", n.id, sam2_key));
                if !webm_out.is_file() {
                    let lbl_use = if track_label.is_empty() {
                        target_prompt.to_uppercase()
                    } else {
                        track_label.to_string()
                    };
                    let data = json!({
                        "track_boxes_path": track_json.to_string_lossy().to_string(),
                        "label": lbl_use,
                        "sublabel": "SAM2 TRACKING",
                        "accent": "#38bdf8"
                    });
                    if let Ok(html) = render_template_html("tracked_callout", &data, true) {
                        let html_p =
                            sam2_dir.join(format!("callout_b{:03}_{:016x}.html", n.id, sam2_key));
                        if fs::write(&html_p, html).is_ok() {
                            let _ = render_html_to_video(
                                &html_p,
                                &webm_out,
                                &HtmlRenderOptions {
                                    width: 1920,
                                    height: 1080,
                                    fps: 30,
                                    duration_s: (track_dur_ms as f64 / 1000.0).max(1.0),
                                    transparent: true,
                                    word_events: Vec::new(),
                                },
                            );
                        }
                    }
                }
                if webm_out.is_file() {
                    pending_sam2_overlays.push((
                        n.start_ms,
                        track_dur_ms,
                        webm_out.to_string_lossy().to_string(),
                    ));
                }
            }
        } else {
            let sam2_mp4 = sam2_dir.join(format!("sam2_b{:03}_{:016x}.mp4", n.id, sam2_key));
            if !sam2_mp4.is_file() {
                let mut cmd = Command::new(&py_exe);
                if let Ok(hf) = env::var("HF_HOME") {
                    cmd.env("HF_HOME", hf);
                } else {
                    cmd.env("HF_HOME", cinecore_ir::cache_root().join("hf"));
                }
                cmd.arg(&sam2_script)
                    .args(["--mode", "track", "--video"])
                    .arg(&effective_uri)
                    .args([
                        "--start-ms",
                        &track_start_ms.to_string(),
                        "--duration-ms",
                        &track_dur_ms.to_string(),
                        "--target",
                        target_prompt,
                        "--mode-fx",
                        mode_fx,
                        "--label",
                        track_label,
                        "--text-behind",
                        text_behind,
                        "--fps",
                        "24",
                        "--out-json",
                    ])
                    .arg(&track_json)
                    .arg("--out-video")
                    .arg(&sam2_mp4);
                let _ = cmd.status();
            }
            if sam2_mp4.is_file() {
                effective_uri = sam2_mp4.to_string_lossy().to_string();
                sam2_video_replaced = true;
            }
        }
    }

    (effective_uri, sam2_video_replaced)
}

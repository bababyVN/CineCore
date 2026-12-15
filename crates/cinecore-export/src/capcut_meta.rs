use super::*;

// Never remove a project to make room for a new export. create_dir also serializes
// competing exports of the same name without a check-then-create race.
pub(super) fn reserve_draft(root: &Path, name: &str) -> Result<(String, PathBuf)> {
    let name = name.trim();
    if name.is_empty() || name.ends_with('.') || name.contains(['/', '\\', ':', '\0']) {
        bail!("Invalid draft name: {name:?}");
    }
    for index in 1..=10000 {
        let candidate = if index == 1 {
            name.to_owned()
        } else {
            format!("{name}_v{index}")
        };
        let dir = root.join(&candidate);
        match fs::create_dir(&dir) {
            Ok(()) => return Ok((candidate, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("Too many drafts with name {name:?}")
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_metadata(
    draft_dir: &Path,
    root: &Path,
    final_name: &str,
    draft_id: &str,
    ts_us: u64,
    total_end_us: u64,
    video_mats: &[Value],
    audio_mats: &[Value],
    register_in_root: bool,
) -> Result<()> {
    let draft_fold_posix = draft_dir.to_string_lossy().replace('\\', "/");
    let ts_sec = ts_us / 1_000_000;
    let ts_ms = ts_us / 1000;
    let mut meta_vids = Vec::new();
    for m in video_mats {
        meta_vids.push(json!({
            "create_time": ts_sec, "duration": m["duration"], "extra_info": m["material_name"],
            "file_Path": m["path"], "height": m["height"], "id": m["id"],
            "import_time": ts_sec, "import_time_ms": ts_ms, "metetype": m["type"],
            "roughcut_time_range": { "duration": -1, "start": -1 },
            "sub_time_range": { "duration": -1, "start": -1 }, "type": 0, "width": m["width"]
        }));
    }
    for a in audio_mats {
        meta_vids.push(json!({
            "create_time": ts_sec, "duration": a["duration"], "extra_info": a["name"],
            "file_Path": a["path"], "height": 0, "id": a["id"],
            "import_time": ts_sec, "import_time_ms": ts_ms, "metetype": "music",
            "roughcut_time_range": { "duration": -1, "start": -1 },
            "sub_time_range": { "duration": -1, "start": -1 }, "type": 0, "width": 0
        }));
    }

    // The editor lists a cover even for a draft that has not been opened yet.
    if let Some(src) = video_mats.first().and_then(|m| m["path"].as_str()) {
        let cover = draft_dir.join("draft_cover.jpg");
        let _ = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-n", "-i"])
            .arg(src).args(["-frames:v","1","-vf",
                "scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2",
                "-q:v","2"]).arg(cover).status();
    }

    let draft_meta = json!({
        "cloud_draft_cover": false, "cloud_draft_sync": false, "draft_cover": "draft_cover.jpg",
        "draft_fold_path": draft_fold_posix, "draft_id": draft_id,
        "draft_is_ai_packaging_used": false, "draft_is_ai_shorts": false, "draft_is_ai_translate": false,
        "draft_is_article_video_draft": false, "draft_is_cloud_temp_draft": false,
        "draft_is_from_deeplink": "false", "draft_is_infinite_canvas_draft": false, "draft_is_invisible": false,
        "draft_materials": [
            { "type": 0, "value": meta_vids }, { "type": 1, "value": [] },
            { "type": 2, "value": [] }, { "type": 3, "value": [] }, { "type": 6, "value": [] }
        ],
        "draft_materials_copied_info": [], "draft_name": final_name, "draft_need_rename_folder": false,
        "draft_new_version": "", "draft_root_path": root.to_string_lossy().to_string(),
        "draft_segment_extra_info": [], "draft_timeline_materials_size_": 0, "draft_type": "",
        "tm_draft_create": ts_us, "tm_draft_modified": ts_us, "tm_draft_removed": 0, "tm_duration": total_end_us
    });
    fs::write(
        draft_dir.join("draft_meta_info.json"),
        serde_json::to_string_pretty(&draft_meta)?,
    )?;
    fs::write(
        draft_dir.join("draft_agency_config.json"),
        r#"{"use_converter":false,"m_use_converter":false}"#,
    )?;
    fs::write(
        draft_dir.join("draft_biz_config.json"),
        r#"{"canvas_config":{"width":1920,"height":1080}}"#,
    )?;
    fs::write(
        draft_dir.join("draft_settings"),
        "[General]\ncloud_last_modify_platform=windows\n",
    )?;

    if register_in_root {
        let root_meta_path = root.join("root_meta_info.json");
        // Concurrent CineCore exporters serialize only this small read/modify/write.
        let guard = fs::OpenOptions::new().read(true).write(true).create(true)
            .truncate(false).open(root.join(".cinecore-index.lock"))?;
        guard.lock()?;
        let before = if root_meta_path.is_file() {Some(fs::read(&root_meta_path)?)} else {None};
        let mut root_meta: Value = if let Some(raw) = &before {
            serde_json::from_slice(raw.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(raw))?
        } else {
            json!({ "all_draft_store": [], "draft_ids": 0, "root_path": root.to_string_lossy().replace('\\', "/") })
        };
        let counter = root_meta["draft_ids"].as_u64().unwrap_or(0);
        if let Some(arr) = root_meta
            .get_mut("all_draft_store")
            .and_then(|v| v.as_array_mut())
        {
            // Preserve independently edited drafts that happen to share a display name.
            if arr.iter().any(|d| d["draft_id"].as_str() == Some(draft_id)) {
                bail!("Draft ID already registered");
            }
            arr.insert(
                0,
                json!({
                    "cloud_draft_cover": false, "cloud_draft_sync": false,
                    "draft_cover": format!("{draft_fold_posix}\\draft_cover.jpg"),
                    "draft_fold_path": draft_fold_posix, "draft_id": draft_id,
                    "draft_json_file": format!("{draft_fold_posix}\\draft_content.json"),
                    "draft_name": final_name, "draft_new_version": "",
                    "draft_root_path": root.to_string_lossy().to_string(),
                    "draft_timeline_materials_size": 0, "draft_type": "",
                    "streaming_edit_draft_ready": true,
                    "tm_draft_create": ts_us, "tm_draft_modified": ts_us,
                    "tm_draft_removed": 0, "tm_duration": total_end_us
                }),
            );
            let len = arr.len() as u64;
            root_meta["draft_ids"] = Value::from(len.max(counter.saturating_add(1)));
        } else {
            bail!("Invalid root_meta_info.json: all_draft_store must be an array");
        }
        let temp = root.join(format!("root_meta_{}.tmp", new_id()));
        fs::write(&temp, serde_json::to_string(&root_meta)?)?;
        let current = if root_meta_path.is_file() {Some(fs::read(&root_meta_path)?)} else {None};
        if current != before {
            bail!("CapCut index changed during export. Draft saved at {}. Close CapCut before registering.", draft_dir.display());
        }
        fs::rename(temp, root_meta_path)?;
    }

    Ok(())
}

use super::*;

pub(super) fn resolve_cartridge_or_plugin(
    cartridge: Option<PathBuf>,
    plugin: Option<String>,
    plugins_dir: &Path,
) -> Result<CartridgeSpec> {
    if let Some(pname) = plugin {
        let (_sp, cart, _rules) = load_style_plugin(plugins_dir, &pname)?;
        return Ok(cart);
    }
    if let Some(cp) = cartridge {
        return CartridgeSpec::load(&cp);
    }
    bail!("Specify either --plugin <name> or --cartridge <path>")
}

pub(super) fn run_vlm_sheet_renderer(
    solved: &Path,
    vault: &Path,
    out_dir: &Path,
    rows_per_sheet: usize,
    only_priority: bool,
) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python());
    let script = r#"
import json, math, re, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

solved = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8-sig'))
vault = json.loads(Path(sys.argv[2]).read_text(encoding='utf-8-sig'))
out_dir = Path(sys.argv[3])
rows_per = max(1, int(sys.argv[4]))
only_prio = sys.argv[5] == '1'

atoms = {a['atom_id']: a for a in vault['atoms']}
nodes = solved['nodes']
selected = []
for sn in nodes:
    n = sn['node']
    cands = sn.get('top_candidates') or []
    sig = 0.0
    chosen = next((c for c in cands if c['atom_id']==sn.get('chosen_atom_id')), None)
    if chosen:
        m = re.search(r'SigLIP=([-0-9.]+)', chosen.get('reason', ''))
        sig = chosen.get("visual_similarity", float(m.group(1)) if m else 0.0)
    if only_prio:
        if n['tier'] in ('hero', 'quote') or sig < 0.095 or sn.get('chosen_atom_id') is None:
            selected.append(sn)
    else:
        selected.append(sn)

out_dir.mkdir(parents=True, exist_ok=True)
if not selected:
    print("No nodes matched VLM sheet filter.")
    sys.exit(0)

labels = ['A', 'B', 'C', 'D', 'E']
tile_w, tile_h = 330, 96
left_w = 370
cell_w = tile_w + 14
row_h = tile_h + 76
total_sheets = math.ceil(len(selected) / rows_per)
font = ImageFont.load_default()

for s_idx in range(total_sheets):
    chunk = selected[s_idx * rows_per : (s_idx + 1) * rows_per]
    w = left_w + 5 * cell_w + 16
    h = 42 + len(chunk) * row_h
    im_sheet = Image.new('RGB', (w, h), (16, 18, 24))
    draw = ImageDraw.Draw(im_sheet)
    draw.text((12, 12), f"CineCore 4.0 3-Frame Filmstrip Review {s_idx+1}/{total_sheets} | Project: {solved['project_name']} | Cartridge: {solved['cartridge_name']}", fill=(250, 210, 80), font=font)

    for r_i, sn in enumerate(chunk):
        y = 40 + r_i * row_h
        n = sn['node']
        chosen_id = sn.get('chosen_atom_id')
        draw.line([(8, y - 4), (w - 8, y - 4)], fill=(45, 50, 62), width=1)
        vo = (n.get('narration') or '')[:54]
        cue = (n.get('visual_cue') or '')[:54]
        intent = n.get('intent', 'standard_broll')
        info_txt = (
            f"Beat N{n['id']:02d} [{n['tier'].upper()} | {n['mood']} | {intent}]\n"
            f"{n['start_ms']/1000:.1f}s - {n['end_ms']/1000:.1f}s ({n['media_mode']})\n"
            f"VO:  {vo}\n"
            f"Cue: {cue}\n"
            f"Pick: {chosen_id}"
        )
        draw.text((12, y + 6), info_txt, fill=(235, 238, 245), font=font)

        cands = (sn.get('top_candidates') or [])[:5]
        for c_i, cand in enumerate(cands):
            x = left_w + c_i * cell_w
            aid = cand['atom_id']
            atom = atoms.get(aid, {})
            is_cur = (aid == chosen_id)
            border_col = (250, 204, 21) if is_cur else (65, 72, 88)
            draw.rectangle([x - 2, y + 2, x + tile_w + 2, y + tile_h + 4], outline=border_col, width=2 if is_cur else 1)
            fp = atom.get('filmstrip_path', '')
            tp = atom.get('thumb_path', '')
            vis_p = fp if (fp and Path(fp).is_file()) else tp
            is_strip = bool(fp and Path(fp).is_file())
            if vis_p and Path(vis_p).is_file():
                with Image.open(vis_p) as tim:
                    rgb = tim.convert('RGB')
                    rgb.thumbnail((tile_w, tile_h), Image.Resampling.LANCZOS)
                    can = Image.new('RGB', (tile_w, tile_h), (10, 10, 14))
                    can.paste(rgb, ((tile_w - rgb.width) // 2, (tile_h - rgb.height) // 2))
                    im_sheet.paste(can, (x, y + 3))
            # Tag badge [A]..[E]
            badge_bg = (250, 204, 21) if is_cur else (30, 34, 42)
            badge_fg = (15, 15, 20) if is_cur else (245, 245, 250)
            draw.rectangle([x + 3, y + 5, x + 54, y + 21], fill=badge_bg)
            draw.text((x + 6, y + 7), f"[{labels[c_i]}]{' 3F' if is_strip else ' 1P'}", fill=badge_fg, font=font)

            m = re.search(r'SigLIP=([-0-9.]+)', cand.get('reason', ''))
            sig_s = m.group(1) if m else '?'
            crop_s = f"{atom.get('crop_zoom', 1.0):.2f}x"
            bug_s = "BUG" if atom.get('has_corner_bug', False) else "OK"
            src_t = (atom.get('source_title') or '')[:26]
            tr_s = (atom.get('transcript') or '').replace('\n', ' ').strip()[:38]
            db_s = f"{atom.get('audio_db', -60.0):.0f}dB" if atom.get('kind') == 'video' else 'IMG'
            cap1 = f"{aid[:26]} ({db_s})"
            cap2 = f"Sig={sig_s} | {atom.get('shot_size','?')} | {crop_s} {bug_s}"
            cap3 = f"{src_t} | {tr_s}" if tr_s else src_t
            draw.text((x, y + tile_h + 7), f"{cap1}\n{cap2}\n{cap3[:48]}", fill=(210, 215, 225) if is_cur else (160, 168, 180), font=font)

    out_p = out_dir / f"vlm_sheet_{s_idx+1:02d}.jpg"
    im_sheet.save(out_p, 'JPEG', quality=90)
    print(f"Saved VLM sheet -> {out_p}")
"#;
    let status = Command::new(py)
        .args(["-c", script])
        .arg(solved)
        .arg(vault)
        .arg(out_dir)
        .arg(rows_per_sheet.to_string())
        .arg(if only_priority { "1" } else { "0" })
        .status()?;
    if !status.success() {
        anyhow::bail!("VLM contact sheet renderer failed");
    }
    Ok(())
}

#[derive(Default,serde::Deserialize)]
#[serde(default)]
struct DirectorLock {
    picks:HashMap<usize,String>,
    reject_atoms:std::collections::HashSet<String>,
    missing_notes:HashMap<usize,String>,
}

fn parse_lock(value:&serde_json::Value, bp:&DirectorBlueprint,vs:&VaultStore)->Result<DirectorLock>{
    let lock:DirectorLock=serde_json::from_value(value.clone())?;
    anyhow::ensure!(value.get("picks").is_some() || value.get("reject_atoms").is_some() || value.get("missing_notes").is_some(),
        "Expected a director lock with picks, reject_atoms or missing_notes");
    let atoms:HashMap<_,_>=vs.atoms.iter().map(|a|(a.atom_id.as_str(),a)).collect();
    for id in &lock.reject_atoms{
        anyhow::ensure!(atoms.contains_key(id.as_str()),"Cannot reject unknown take {id}");
    }
    let mut unique=std::collections::HashSet::new();
    for id in lock.picks.keys(){
        anyhow::ensure!(bp.nodes.iter().any(|n|n.id==*id),"Unknown beat {id} in director lock");
    }
    for n in &bp.nodes{
        let id=n.id;
        let new=lock.picks.get(&id);
        if let (Some(old),Some(new))=(&n.pinned_atom_id,new) {
            anyhow::ensure!(old==new,"Conflicting locks for beat {id}: {old} and {new}");
        }
        let Some(aid)=new.or(n.pinned_atom_id.as_ref()) else {continue;};
        anyhow::ensure!(unique.insert(aid),"Multiple locks request the same take {aid}");
        anyhow::ensure!(!lock.reject_atoms.contains(aid),"Locked take {aid} is also rejected");
        let take=atoms.get(aid.as_str()).ok_or_else(||anyhow::anyhow!("Unknown take {aid} for beat {id}"))?;
        anyhow::ensure!(n.accepts_take(take) && n.cast_matches(take),"Take {aid} conflicts with beat {id}");
        SolvedNode{node:n.clone(),..Default::default()}.playback(take,None)?;
    }
    Ok(lock)
}

fn reject_takes(vs:&mut VaultStore,lock:&DirectorLock)->usize{
    let mut count=0;
    for a in &mut vs.atoms{
        if a.clean && lock.reject_atoms.contains(&a.atom_id){a.clean=false;count+=1;}
    }
    count
}

pub fn apply_director_lock_impl(
    tl:&mut SolvedTimeline,vs:&mut VaultStore,lock_val:&serde_json::Value,
)->Result<(usize,usize,HashMap<usize,String>)>{
    let lock=parse_lock(lock_val,&tl.as_edit_blueprint(),vs)?;
    // Check the whole batch before changing the edit. Two beats may exchange takes.
    let atoms:HashMap<_,_>=vs.atoms.iter().map(|a|(a.atom_id.as_str(),a)).collect();
    let mut staged=tl.clone();
    for sn in &mut staged.nodes{
        if let Some(id)=lock.picks.get(&sn.node.id){
            sn.replace_take(id.clone(),true);
        }else if sn.chosen_atom_id.as_ref().is_some_and(|id|lock.reject_atoms.contains(id)){
            sn.chosen_atom_id=None;
            sn.best_in_offset_ms=0;
            sn.needs_refill=true;
            sn.refill_reason="director_rejected".into();
        }
        sn.top_candidates.retain(|c|!lock.reject_atoms.contains(&c.atom_id));
    }
    for (&id,aid) in &lock.picks{
        let proposal=staged.proposed_take(id,aid,true,&atoms)?;
        if let Some(row)=staged.nodes.iter_mut().find(|s|s.node.id==id){*row=proposal;}
    }
    let rejected=reject_takes(vs,&lock);
    *tl=staged;
    Ok((lock.picks.len(),rejected,lock.missing_notes))
}

pub fn build_missing_checklist_md(
    tl: &SolvedTimeline,
    threshold: f64,
    notes: &HashMap<usize, String>,
) -> (usize, String) {
    let mut lines = vec![
        format!("# CineCore Missing-Source Checklist — {}", tl.project_name),
        String::new(),
        format!(
            "Các beat dưới ngưỡng `SigLIP < {:.3}` hoặc được đạo diễn đánh dấu thiếu nguồn sạch. Hãy thả thêm phim gốc (kèm `.srt` nếu có), clip, hoặc ảnh vào `local_sources/` rồi bấm **Ingest Local Movie / Folder** trên Director Studio (hoặc chạy `hunt-gaps`).",
            threshold
        ),
        String::new(),
        "| Beat | Timecode | Tier | SigLIP | Lời thoại (VO) | Gợi ý nguồn cần bổ sung |".to_string(),
        "| :--- | :--- | :--- | :--- | :--- | :--- |".to_string(),
    ];
    let mut weak_cnt = 0usize;
    for sn in &tl.nodes {
        let n = &sn.node;
        let sig = sn.chosen_similarity().unwrap_or(-1.0);
        let note = notes.get(&n.id);
        if sn.chosen_atom_id.is_none() || sig < threshold || note.is_some() {
            weak_cnt += 1;
            let suggestion = note.cloned().unwrap_or_else(|| n.effective_cue());
            lines.push(format!(
                "| N{:02} | {:.1}s-{:.1}s | {:?} | {:.3} | {} | {} |",
                n.id,
                n.start_ms as f64 / 1000.0,
                n.end_ms as f64 / 1000.0,
                n.tier,
                sig,
                n.narration.replace('|', "/"),
                suggestion.replace('|', "/")
            ));
        }
    }
    if weak_cnt == 0 {
        lines.push(format!("| - | - | - | >= {:.3} | Toàn bộ {} beat đều đạt ngưỡng chất lượng! | Không cần bổ sung thêm |", threshold, tl.nodes.len()));
    }
    (weak_cnt, lines.join("\n"))
}

pub(super) fn run_proof_renderer(solved: &Path, vault: &Path, out_jpg: &Path) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| cinecore_ir::default_python());
    let script = r#"
import json, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

solved = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
vault = json.loads(Path(sys.argv[2]).read_text(encoding='utf-8'))
out_jpg = Path(sys.argv[3])
atoms = {a['atom_id']: a for a in vault['atoms']}

nodes = solved['nodes']
tile_w, tile_h = 320, 180
label_w = 560
row_h = tile_h + 16
sheet = Image.new('RGB', (label_w + tile_w + 16, max(1, len(nodes)) * row_h + 44), (20, 22, 26))
draw = ImageDraw.Draw(sheet)
font = ImageFont.load_default()
draw.text((12, 10), f"CineCore v1.0 Proof: {solved['project_name']} | Cartridge: {solved['cartridge_name']} | Nodes: {len(nodes)}", fill=(250, 210, 80), font=font)

for i, sn in enumerate(nodes):
    y = 40 + i * row_h
    n = sn['node']
    aid = sn.get('chosen_atom_id')
    atom = atoms.get(aid, {}) if aid else {}
    reason = next((c['reason'] for c in sn.get('top_candidates',[]) if c['atom_id']==aid),'')
    hdr = f"N{n['id']:02d} [{n['tier'].upper()} | {n['media_mode']} | {n['mood']}] {n['start_ms']/1000:.1f}s-{n['end_ms']/1000:.1f}s"
    meta = f"Shot: {atom.get('shot_size','?')} | Motion: {atom.get('motion_energy',0):.3f} | Crop: {atom.get('crop_zoom',1.0):.2f}x | Bug: {atom.get('has_corner_bug',False)}"
    cue = f"Cue: {n.get('visual_cue','')[:78]}"
    nar = f"VO:  {n.get('narration','')[:78]}"
    pick = f"Pick: {aid} ({reason[:62]})"
    draw.text((12, y + 8), f"{hdr}\n{meta}\n{cue}\n{nar}\n{pick}", fill=(235, 238, 242), font=font)

    tp = atom.get('thumb_path', '')
    if tp and Path(tp).is_file():
        with Image.open(tp) as im:
            rgb = im.convert('RGB')
            rgb.thumbnail((tile_w, tile_h), Image.Resampling.LANCZOS)
            can = Image.new('RGB', (tile_w, tile_h), (12, 12, 16))
            can.paste(rgb, ((tile_w - rgb.width) // 2, (tile_h - rgb.height) // 2))
            sheet.paste(can, (label_w, y))

out_jpg.parent.mkdir(parents=True, exist_ok=True)
sheet.save(out_jpg, 'JPEG', quality=90)
print(f"Saved proof sheet -> {out_jpg}")
"#;
    let status = Command::new(py)
        .args(["-c", script])
        .arg(solved)
        .arg(vault)
        .arg(out_jpg)
        .status()?;
    if !status.success() {
        anyhow::bail!("Proof sheet renderer failed");
    }
    Ok(())
}

pub(super) fn populate_photo_focal_points(vs: &mut VaultStore) -> usize {
    let mut updated = 0usize;
    for atom in &mut vs.atoms {
        if atom.is_photo() && Path::new(&atom.uri).is_file() {
            if let Ok(fp) = detect_image_focal_point(Path::new(&atom.uri)) {
                atom.focal_x = fp.x;
                atom.focal_y = fp.y;
                updated += 1;
            }
        }
    }
    updated
}

pub(super) fn run_init_verb(
    project_dir: &Path,
    topic: &str,
    title: &str,
    plugin: &str,
    plugins_dir: &Path,
    srt: Option<&Path>,
    voice: &str,
    bgm: &str,
) -> Result<PathBuf> {
    std::fs::create_dir_all(project_dir.join("vault"))?;
    std::fs::create_dir_all(project_dir.join("gfx"))?;
    std::fs::create_dir_all(project_dir.join("audit"))?;
    std::fs::create_dir_all(project_dir.join("export"))?;

    let manifest_path = project_dir.join("sources.json");
    if !manifest_path.is_file() {
        SourceManifest {
            topic: topic.to_string(),
            sources: Vec::new(),
        }
        .save(&manifest_path)?;
    }

    let spec = load_style_plugin(plugins_dir, plugin)
        .map(|(_, c, _)| c)
        .unwrap_or_else(|_| {
            serde_json::from_str(&format!(r#"{{"name":"{plugin}"}}"#))
                .expect("valid default CartridgeSpec")
        });

    let proj_name = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cinecore_proj")
        .to_string();

    if let Some(s) = srt {
        anyhow::ensure!(s.is_file(), "Missing --srt file {}", s.display());
    }
    let recording = if !voice.trim().is_empty() {
        let info = cinecore_vault::probe_media(Path::new(voice))?;
        anyhow::ensure!(info.has_audio && info.duration_ms > 0, "No audio in --voice {}", voice);
        Some(info.duration_ms)
    } else { None };
    let generated = project_dir.join("auto_aligned.srt");
    let timed_srt = if srt.is_none() && recording.is_some() {
        transcribe_voice_to_srt_with_words(Path::new(voice), &generated,
            Some(&project_dir.join("auto_aligned.words.json")))?;
        Some(generated.as_path())
    } else { srt };
    let bp = if let Some(s) = timed_srt {
        let mut plan = compile_blueprint_from_srt(&proj_name, title, s, voice, bgm, &spec)?;
        if let (Some(duration), Some(last)) = (recording, plan.nodes.last_mut()) {
            anyhow::ensure!(duration > last.start_ms, "Last subtitle starts after the recording ends");
            if duration.abs_diff(last.end_ms) > 2500 && srt.is_some() {
                eprintln!("Review the last cut. Subtitle ends at {}ms and the recording at {}ms. Holding picture to the recording end.", last.end_ms, duration);
            }
            last.end_ms = duration;
        }
        plan
    } else {
        DirectorBlueprint {
            project_name: proj_name,
            video_title: title.to_string(),
            watermark_label: "CINECORE".into(),
            voice_path: voice.to_string(),
            srt_path: String::new(),
            bgm_path: bgm.to_string(),
            bgm_by_mood: HashMap::new(),
            nodes: vec![cinecore_ir::StoryNode {
                id: 1,
                start_ms: 0,
                end_ms: 4000,
                narration: format!("Opening hook about {topic}."),
                visual_cue: topic.to_string(),
                tier: cinecore_ir::BeatTier::Hero,
                media_mode: cinecore_ir::MediaMode::Film,
                mood: cinecore_ir::Mood::Curious,
                is_hook: true,
                is_title_card: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    };

    let bp_path = project_dir.join("blueprint.json");
    bp.save(&bp_path)?;
    Ok(bp_path)
}

/// Add user-supplied local footage to a manifest without replacing prior entries.
pub(super) fn add_local_media(manifest: &Path, root: &Path) -> Result<usize> {
    use std::hash::{Hash, Hasher};
    use std::collections::HashSet;
    anyhow::ensure!(root.is_dir(), "Invalid --media-dir {}", root.display());
    let mut mf = SourceManifest::load(manifest)?;
    let key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let mut known: HashSet<PathBuf> = mf.sources.iter().map(|s| key(Path::new(&s.path))).collect();
    let mut pending = vec![std::path::absolute(root)?];
    let mut paths = Vec::new();
    let project = manifest.parent().map(key);
    while let Some(dir) = pending.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let ty = e.file_type()?;
            let path = e.path();
            if ty.is_dir() {
                let generated = Some(key(&dir)) == project && matches!(e.file_name().to_str(),
                    Some("vault" | "export" | "audit" | "watch_critic" | "solver_tmp" | "rerank_sheets" | "gfx" | "drafts"));
                if !generated && Some(key(&path)) != project { pending.push(path); }
            } else if ty.is_file() {
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                if matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "webm" | "avi" | "m4v" |
                    "jpg" | "jpeg" | "png" | "webp" | "bmp") && known.insert(key(&path)) {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort();
    let count = paths.len();
    for path in paths {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key(&path).hash(&mut hasher);
        mf.sources.push(SourceEntry {
            id: format!("local_{:016x}",hasher.finish()),
            title: path.file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " "),
            path: path.to_string_lossy().to_string(),
            phase: "then".into(),
            ..Default::default()
        });
    }
    if count > 0 { mf.save(manifest)?; }
    Ok(count)
}

pub(super) fn pre_apply_lock_before_solve(
    bp:&mut DirectorBlueprint,vs:&mut VaultStore,lock_val:&serde_json::Value,
)->Result<(usize,usize)> {
    let lock=parse_lock(lock_val,bp,vs)?;
    for node in &mut bp.nodes{
        if let Some(id)=lock.picks.get(&node.id){node.pinned_atom_id=Some(id.clone());}
    }
    Ok((lock.picks.len(),reject_takes(vs,&lock)))
}

/// An automated second opinion can choose a near tie. It cannot create
/// author locks, blacklist the whole source or override observed action.
pub(super) fn apply_rank_suggestions(tl:&mut SolvedTimeline,vs:&VaultStore,value:&serde_json::Value)->(usize,usize) {
    let atoms=vs.atoms.iter().map(|a|(a.atom_id.as_str(),a)).collect();
    let mut counts=(0,0);
    for index in 0..tl.nodes.len() {
        let sn=&tl.nodes[index];
        let id=sn.node.id;
        if sn.node.pinned_atom_id.is_some() || sn.node.tier==BeatTier::Quote ||
            sn.node.direction.needs_observations() || sn.chosen_atom_id.is_none(){continue;}
        if value["missing_beats"].as_array().is_some_and(|items|items.iter().any(|i|i.as_u64()==Some(id as u64))) {
            tl.nodes[index].needs_refill=true;
            tl.nodes[index].refill_reason="visual_rerank_disputed".into();
            counts.1+=1;
            continue;
        }
        let Some(next)=value["picks"].get(id.to_string()).and_then(|s|s.as_str()) else{continue;};
        if sn.chosen_atom_id.as_deref()==Some(next){continue;}
        let Some(sim)=sn.top_candidates.iter().find(|p|p.atom_id==next).and_then(|c|c.similarity()) else{continue;};
        if sim<0.105 || sn.chosen_similarity().is_some_and(|s|s-sim>0.020){continue;}
        if let Ok(candidate)=tl.proposed_take(id,next,false,&atoms){
            tl.nodes[index]=candidate;
            counts.0+=1;
        }
    }
    counts
}

pub(super) fn apply_cookie_env(cookies: Option<PathBuf>, cookies_browser: Option<String>) {
    if let Some(c) = cookies {
        std::env::set_var("CINECORE_YTDLP_COOKIES", c);
    }
    if let Some(b) = cookies_browser {
        if !b.trim().is_empty() {
            std::env::set_var("CINECORE_YTDLP_COOKIES_BROWSER", b);
        }
    }
}

pub(super) fn resolve_srt_or_transcribe(
    srt: Option<&Path>,
    voice: &str,
    out_dir: &Path,
) -> Result<PathBuf> {
    if let Some(s) = srt {
        if s.is_file() {
            return Ok(s.to_path_buf());
        }
    }
    if !voice.is_empty() && Path::new(voice).is_file() {
        let auto_srt = out_dir.join("auto_aligned.srt");
        transcribe_voice_to_srt(Path::new(voice), &auto_srt)?;
        return Ok(auto_srt);
    }
    anyhow::bail!("Provide --srt or a valid --voice audio file so Whisper can align timestamps.");
}

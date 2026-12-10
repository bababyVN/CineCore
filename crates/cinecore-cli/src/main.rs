mod studio_ui;

use anyhow::{bail, Result};
use cinecore_export::{export_capcut_v9, validate_solved_timeline};
use cinecore_ir::{
    compile_blueprint_from_srt, list_style_plugins, load_style_plugin, CartridgeSpec,
    DirectorBlueprint, SolvedTimeline, SourceManifest, VaultStore,
};
use cinecore_solver::solve_sequence;
use cinecore_vault::{
    build_deep_vault, dense_2fps::dense_slice_scene_2fps, encode_blueprint_cues,
    run_source_hunter, story_bible::{enrich_story_bible, index_film_to_story_bible},
    transcribe_voice_to_srt, virtual_media::{virtual_materialize, virtual_search},
};
use clap::{Parser, Subcommand};
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use studio_ui::{serve_director_ui, StudioConfig};

#[derive(Parser)]
#[command(name = "cinecore", version = "2.0.0", about = "Narrative Video Engine in Rust (Story Bible + 2fps + Plugins + Virtual Web Media)")]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile a DirectorBlueprint automatically from SRT (or Whisper-transcribe voice audio first)
    PlanBlueprint {
        #[arg(long)]
        project_name: String,
        #[arg(long)]
        video_title: String,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        voice: String,
        #[arg(long, default_value = "")]
        bgm: String,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Hunt clean multi-tier sources (Local + Wikimedia/Wikipedia/Openverse/TMDB/Pexels + yt-dlp slices)
    HuntSources {
        #[arg(long)]
        topic: String,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long)]
        local_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 6)]
        photos: usize,
        #[arg(long, default_value_t = 2)]
        videos: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
        #[arg(long)]
        no_video: bool,
    },
    /// Closed-loop gap refill: hunt extra sources ONLY for weak beats (< siglip-threshold), then incremental re-ingest & re-solve
    HuntGaps {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: PathBuf,
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 0.085)]
        siglip_threshold: f64,
        #[arg(long, default_value_t = 6)]
        max_beats: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
        #[arg(long)]
        no_video: bool,
    },
    /// Paste any public URL(s) -> Zero-Download Stream Inspection + precision slice + global cache + optional incremental vault ingest
    IngestUrls {
        #[arg(long)]
        urls: String,
        #[arg(long, default_value = "")]
        cue: String,
        #[arg(long, default_value = "")]
        scope: String,
        #[arg(long, default_value = "now")]
        phase: String,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: Option<PathBuf>,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value_t = 12)]
        slice_sec: usize,
        #[arg(long)]
        cookies: Option<PathBuf>,
        #[arg(long = "cookies-from-browser")]
        cookies_browser: Option<String>,
    },
    /// Hunt CC0 / Public Domain royalty-free background music from Internet Archive
    HuntBgm {
        #[arg(long, default_value = "nostalgic")]
        mood: String,
        #[arg(long, default_value = "bgm_vault")]
        out_dir: PathBuf,
    },
    /// Slice curated sources via scdet & deep-analyze with Whisper + OpenCV + SigLIP2-So400m (incremental by default)
    VaultIngest {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        vault_dir: PathBuf,
        #[arg(long, default_value = "google/siglip2-so400m-patch14-384")]
        model: String,
        #[arg(long, default_value_t = 0)]
        max_shots: usize,
        #[arg(long)]
        no_whisper: bool,
        #[arg(long)]
        force_rebuild: bool,
    },
    /// Solve optimal shot sequence using Rust Beam Search + CartridgeSpec or Style Plugin
    Solve {
        #[arg(long)]
        blueprint: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 8)]
        beam_width: usize,
    },
    /// Run strict timeline invariant audit (0ms drift, 0 repeats, Hero source integrity)
    Validate {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        strict: bool,
    },
    /// Export SolvedTimeline into CapCut Desktop 9.x draft
    ExportCapcut {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long)]
        plugin: Option<String>,
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        register_in_capcut: bool,
        #[arg(long)]
        strict: bool,
    },
    /// Render a visual proof contact sheet JPEG inspecting every beat's chosen shot & scores
    RenderProof {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_jpg: PathBuf,
    },
    /// Render batch contact sheets (Top 5 candidates [A..E] per beat) for Antigravity VLM picture lock
    RenderVlmSheets {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 8)]
        rows_per_sheet: usize,
        #[arg(long)]
        only_priority: bool,
    },
    /// Apply Antigravity VLM lock JSON (override picks, permanently reject dirty atoms, output missing checklist)
    ApplyDirectorLock {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        lock_json: PathBuf,
        #[arg(long, default_value = "missing_sources_checklist.md")]
        out_checklist: PathBuf,
    },
    /// Generate Human Missing-Source Checklist for beats below SigLIP threshold
    MissingReport {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long, default_value_t = 0.085)]
        siglip_threshold: f64,
        #[arg(long)]
        out_md: Option<PathBuf>,
    },
    /// Launch CineCore v1.0 Director Studio Web UI
    ServeUi {
        #[arg(long)]
        solved: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        blueprint: Option<PathBuf>,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        cartridge: Option<PathBuf>,
        #[arg(long, default_value = "cartridges")]
        cartridges_dir: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8787")]
        addr: String,
    },
    /// End-to-end 1-command project runner: plan -> hunt -> ingest -> solve -> gap-refill -> export CapCut
    RunProject {
        #[arg(long)]
        project_dir: PathBuf,
        #[arg(long)]
        topic: String,
        #[arg(long)]
        video_title: String,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        voice: String,
        #[arg(long, default_value = "")]
        bgm: String,
        #[arg(long)]
        local_dir: Option<PathBuf>,
        #[arg(long)]
        cartridge: PathBuf,
        #[arg(long)]
        draft_name: Option<String>,
        #[arg(long)]
        no_video_hunt: bool,
    },
    /// Build Hierarchical Film Story Bible + Character Cast Clusters + Scene Sheets (CineCore 2.0)
    IndexFilm {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        out_bible: PathBuf,
        #[arg(long, default_value = "scene_sheets")]
        sheets_dir: PathBuf,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long, default_value = "")]
        film_title: String,
        #[arg(long, default_value = "story_cache")]
        whisper_cache_dir: PathBuf,
        #[arg(long, default_value_t = 48)]
        max_scenes: usize,
    },
    /// Apply LLM/VLM character names & scene summaries into Story Bible and Vault atoms
    EnrichBible {
        #[arg(long)]
        bible: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        enrichment: PathBuf,
    },
    /// On-Demand 2fps Dense Action Slicing inside a single FilmScene
    DenseSlice {
        #[arg(long)]
        bible: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        scene_id: String,
        #[arg(long)]
        cue: String,
        #[arg(long, default_value_t = 6)]
        max_clips: usize,
    },
    /// List modular Style Plugins (cartridge + director rules + quote policy)
    ListPlugins {
        #[arg(long, default_value = "plugins")]
        plugins_dir: PathBuf,
    },
    /// 0-MB Virtual Web Media metadata & transcript search
    VirtualSearch {
        #[arg(long)]
        query: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 6)]
        limit: usize,
    },
    /// Lazily download ONLY chosen slices from VirtualMediaIndex into Global Cache + Manifest
    VirtualMaterialize {
        #[arg(long)]
        index: PathBuf,
        #[arg(long)]
        picks: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long, default_value = "hunted_media")]
        media_dir: PathBuf,
    },
}

fn resolve_cartridge_or_plugin(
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

fn parse_siglip_reason(reason: &str) -> f64 {
    let re = Regex::new(r"SigLIP=([-0-9.]+)").unwrap();
    re.captures(reason)
        .and_then(|c| c[1].parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn run_vlm_sheet_renderer(
    solved: &Path,
    vault: &Path,
    out_dir: &Path,
    rows_per_sheet: usize,
    only_priority: bool,
) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"));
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
    if cands:
        m = re.search(r'SigLIP=([-0-9.]+)', cands[0].get('reason', ''))
        sig = float(m.group(1)) if m else 0.0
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
tile_w, tile_h = 260, 146
left_w = 380
cell_w = tile_w + 14
row_h = tile_h + 62
total_sheets = math.ceil(len(selected) / rows_per)
font = ImageFont.load_default()

for s_idx in range(total_sheets):
    chunk = selected[s_idx * rows_per : (s_idx + 1) * rows_per]
    w = left_w + 5 * cell_w + 16
    h = 42 + len(chunk) * row_h
    im_sheet = Image.new('RGB', (w, h), (16, 18, 24))
    draw = ImageDraw.Draw(im_sheet)
    draw.text((12, 12), f"CineCore VLM Review Sheet {s_idx+1}/{total_sheets} | Project: {solved['project_name']} | Cartridge: {solved['cartridge_name']}", fill=(250, 210, 80), font=font)

    for r_i, sn in enumerate(chunk):
        y = 40 + r_i * row_h
        n = sn['node']
        chosen_id = sn.get('chosen_atom_id')
        draw.line([(8, y - 4), (w - 8, y - 4)], fill=(45, 50, 62), width=1)
        vo = (n.get('narration') or '')[:56]
        cue = (n.get('visual_cue') or '')[:56]
        info_txt = (
            f"Beat N{n['id']:02d} [{n['tier'].upper()} | {n['mood']}]\n"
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
            tp = atom.get('thumb_path', '')
            if tp and Path(tp).is_file():
                with Image.open(tp) as tim:
                    rgb = tim.convert('RGB')
                    rgb.thumbnail((tile_w, tile_h), Image.Resampling.LANCZOS)
                    can = Image.new('RGB', (tile_w, tile_h), (10, 10, 14))
                    can.paste(rgb, ((tile_w - rgb.width) // 2, (tile_h - rgb.height) // 2))
                    im_sheet.paste(can, (x, y + 3))
            # Tag badge [A]..[E]
            badge_bg = (250, 204, 21) if is_cur else (30, 34, 42)
            badge_fg = (15, 15, 20) if is_cur else (245, 245, 250)
            draw.rectangle([x + 3, y + 5, x + 31, y + 23], fill=badge_bg)
            draw.text((x + 8, y + 8), f"[{labels[c_i]}]", fill=badge_fg, font=font)

            m = re.search(r'SigLIP=([-0-9.]+)', cand.get('reason', ''))
            sig_s = m.group(1) if m else '?'
            crop_s = f"{atom.get('crop_zoom', 1.0):.2f}x"
            bug_s = "BUG" if atom.get('has_corner_bug', False) else "OK"
            cap1 = f"{aid[:26]}"
            cap2 = f"Sig={sig_s} | {atom.get('shot_size','?')} | {crop_s} {bug_s}"
            draw.text((x, y + tile_h + 7), f"{cap1}\n{cap2}", fill=(210, 215, 225) if is_cur else (160, 168, 180), font=font)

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

pub fn apply_director_lock_impl(
    tl: &mut SolvedTimeline,
    vs: &mut VaultStore,
    lock_val: &serde_json::Value,
) -> Result<(usize, usize, HashMap<usize, String>)> {
    let mut rejected_cnt = 0usize;
    let mut picked_cnt = 0usize;

    if let Some(rejs) = lock_val.get("reject_atoms").and_then(|v| v.as_array()) {
        let rej_set: std::collections::HashSet<&str> = rejs.iter().filter_map(|x| x.as_str()).collect();
        for a in &mut vs.atoms {
            if rej_set.contains(a.atom_id.as_str()) && a.clean {
                a.clean = false;
                rejected_cnt += 1;
            }
        }
    }

    if let Some(picks) = lock_val.get("picks").and_then(|v| v.as_object()) {
        for (k, v) in picks {
            if let (Ok(nid), Some(aid)) = (k.parse::<usize>(), v.as_str()) {
                if let Some(sn) = tl.nodes.iter_mut().find(|s| s.node.id == nid) {
                    sn.chosen_atom_id = Some(aid.to_string());
                    picked_cnt += 1;
                }
            }
        }
    }

    let mut notes = HashMap::new();
    if let Some(mnotes) = lock_val.get("missing_notes").and_then(|v| v.as_object()) {
        for (k, v) in mnotes {
            if let (Ok(nid), Some(txt)) = (k.parse::<usize>(), v.as_str()) {
                notes.insert(nid, txt.to_string());
            }
        }
    }
    Ok((picked_cnt, rejected_cnt, notes))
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
        let sig = sn
            .top_candidates
            .first()
            .map(|c| parse_siglip_reason(&c.reason))
            .unwrap_or(-1.0);
        let note = notes.get(&n.id);
        if sn.chosen_atom_id.is_none() || sig < threshold || note.is_some() {
            weak_cnt += 1;
            let suggestion = note
                .cloned()
                .unwrap_or_else(|| n.effective_cue());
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

fn run_proof_renderer(solved: &Path, vault: &Path, out_jpg: &Path) -> Result<()> {
    let py = std::env::var("CINECORE_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"F:\ai_movie_editor\.venv\Scripts\python.exe"));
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
    reason = sn['top_candidates'][0]['reason'] if sn.get('top_candidates') else ''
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

fn resolve_srt_or_transcribe(srt: Option<&Path>, voice: &str, out_dir: &Path) -> Result<PathBuf> {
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Commands::PlanBlueprint { project_name, video_title, srt, voice, bgm, cartridge, out } => {
            let spec = CartridgeSpec::load(&cartridge)?;
            let out_dir = out.parent().unwrap_or(Path::new("."));
            let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, out_dir)?;
            let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
            bp.save(&out)?;
            println!("Compiled DirectorBlueprint ({} nodes) -> {}", bp.nodes.len(), out.display());
        }
        Commands::HuntSources { topic, manifest, media_dir, local_dir, photos, videos, cookies, cookies_browser, no_video } => {
            let mut args = vec![
                "--mode".into(), "hunt-topic".into(),
                "--topic".into(), topic,
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--photos".into(), photos.to_string(),
                "--videos".into(), videos.to_string(),
            ];
            if let Some(ld) = local_dir {
                args.push("--local-dir".into());
                args.push(ld.to_string_lossy().to_string());
            }
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            if no_video {
                args.push("--no-video".into());
            }
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
        }
        Commands::HuntGaps { solved, manifest, vault_dir, blueprint, cartridge, media_dir, siglip_threshold, max_beats, cookies, cookies_browser, no_video } => {
            let mut args = vec![
                "--mode".into(), "hunt-gaps".into(),
                "--solved".into(), solved.to_string_lossy().to_string(),
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--siglip-threshold".into(), format!("{siglip_threshold:.3}"),
                "--max-beats".into(), max_beats.to_string(),
            ];
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            if no_video {
                args.push("--no-video".into());
            }
            let hunt_out = run_source_hunter(&args)?;
            println!("HuntGaps -> {}", hunt_out.trim());

            let mf = SourceManifest::load(&manifest)?;
            let old_vs = VaultStore::load(&vault_dir.join("vault.json"))?;
            let vs = build_deep_vault(&mf, &vault_dir, &old_vs.model_id, 0, false, false)?;
            let bp = DirectorBlueprint::load(&blueprint)?;
            let spec = CartridgeSpec::load(&cartridge)?;
            let work = solved.parent().unwrap_or(Path::new(".")).join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let new_solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
            new_solved.save(&solved)?;
            println!("Re-solved after gap refill [{}]: {} vault atoms -> {}", spec.name, vs.atoms.len(), solved.display());
        }
        Commands::IngestUrls { urls, cue, scope, phase, manifest, vault_dir, media_dir, slice_sec, cookies, cookies_browser } => {
            let mut args = vec![
                "--mode".into(), "ingest-urls".into(),
                "--urls".into(), urls,
                "--cue".into(), cue,
                "--scope".into(), scope,
                "--phase".into(), phase,
                "--manifest".into(), manifest.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--slice-sec".into(), slice_sec.to_string(),
            ];
            if let Some(ck) = cookies {
                args.push("--cookies".into());
                args.push(ck.to_string_lossy().to_string());
            }
            if let Some(br) = cookies_browser {
                args.push("--cookies-from-browser".into());
                args.push(br);
            }
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
            if let Some(vd) = vault_dir {
                let mf = SourceManifest::load(&manifest)?;
                let model = if vd.join("vault.json").is_file() {
                    VaultStore::load(&vd.join("vault.json"))?.model_id
                } else {
                    "google/siglip2-so400m-patch14-384".to_string()
                };
                let vs = build_deep_vault(&mf, &vd, &model, 0, false, false)?;
                println!("Incremental Vault updated: {} total atoms -> {}", vs.atoms.len(), vd.join("vault.json").display());
            }
        }
        Commands::HuntBgm { mood, out_dir } => {
            let args = vec![
                "--mode".into(), "hunt-bgm".into(),
                "--mood".into(), mood,
                "--out-dir".into(), out_dir.to_string_lossy().to_string(),
            ];
            let out = run_source_hunter(&args)?;
            println!("{}", out.trim());
        }
        Commands::VaultIngest { manifest, vault_dir, model, max_shots, no_whisper, force_rebuild } => {
            let mf = SourceManifest::load(&manifest)?;
            let store = build_deep_vault(&mf, &vault_dir, &model, max_shots, no_whisper, force_rebuild)?;
            let clean_cnt = store.atoms.iter().filter(|a| a.clean).count();
            let emb_cnt = store.atoms.iter().filter(|a| !a.embedding.is_empty()).count();
            let speech_cnt = store.atoms.iter().filter(|a| a.has_lip_flap).count();
            let cropped_cnt = store.atoms.iter().filter(|a| a.crop_zoom > 1.01).count();
            println!(
                "Vault Ingest Complete: {} atoms ({} clean, {} SigLIP2-indexed, {} speech, {} auto-crop) -> {}",
                store.atoms.len(), clean_cnt, emb_cnt, speech_cnt, cropped_cnt, vault_dir.join("vault.json").display()
            );
        }
        Commands::Solve { blueprint, vault, cartridge, plugin, plugins_dir, out, beam_width } => {
            let bp = DirectorBlueprint::load(&blueprint)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let work = out.parent().unwrap_or(Path::new(".")).join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let solved = solve_sequence(&bp, &vs, &spec, Some(&embs), beam_width)?;
            solved.save(&out)?;
            let chosen = solved.nodes.iter().filter(|n| n.chosen_atom_id.is_some()).count();
            println!("Solved [{}]: {}/{} nodes matched -> {}", spec.name, chosen, solved.nodes.len(), out.display());
        }
        Commands::Validate { solved, vault, strict } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let rep = validate_solved_timeline(&tl, &vs, strict)?;
            println!(
                "AUDIT PASS: nodes={} | duration={:.2}s | gaps={}ms | dup_atoms={} | hero_mismatches={} | missing={}",
                rep.total_nodes, rep.total_duration_ms as f64 / 1000.0,
                rep.timeline_gaps_ms, rep.repeated_atoms, rep.hero_mismatches, rep.missing_assets
            );
        }
        Commands::ExportCapcut { solved, vault, cartridge, plugin, plugins_dir, draft_name, register_in_capcut, strict } => {
            let tl = SolvedTimeline::load(&solved)?;
            let vs = VaultStore::load(&vault)?;
            let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
            let ov_dir = solved.parent().unwrap_or(Path::new(".")).join("overlays");
            let res = export_capcut_v9(&tl, &vs, &spec, &ov_dir, None, draft_name.as_deref(), register_in_capcut, strict)?;
            println!(
                "Exported CapCut [{}]: {}\nTimeline ID: {} | Duration: {:.2}s | V1 segments: {} | Transitions: {}",
                spec.name, res.draft_dir.display(), res.timeline_id,
                res.total_duration_ms as f64 / 1000.0, res.v1_segments, res.transitions
            );
        }
        Commands::RenderProof { solved, vault, out_jpg } => {
            run_proof_renderer(&solved, &vault, &out_jpg)?;
        }
        Commands::RenderVlmSheets { solved, vault, out_dir, rows_per_sheet, only_priority } => {
            run_vlm_sheet_renderer(&solved, &vault, &out_dir, rows_per_sheet, only_priority)?;
        }
        Commands::ApplyDirectorLock { solved, vault, lock_json, out_checklist } => {
            let mut tl = SolvedTimeline::load(&solved)?;
            let mut vs = VaultStore::load(&vault)?;
            let raw = std::fs::read_to_string(&lock_json)?;
            let lock_val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
            let (picked, rejected, notes) = apply_director_lock_impl(&mut tl, &mut vs, &lock_val)?;
            tl.save(&solved)?;
            vs.save(&vault)?;
            let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
            if let Some(p) = out_checklist.parent() {
                if !p.as_os_str().is_empty() {
                    std::fs::create_dir_all(p)?;
                }
            }
            std::fs::write(&out_checklist, &md)?;
            println!(
                "Applied Director Lock: picks={}, rejected_atoms={}, missing_checklist_items={} -> {}",
                picked, rejected, weak_cnt, out_checklist.display()
            );
        }
        Commands::MissingReport { solved, vault: _, siglip_threshold, out_md } => {
            let tl = SolvedTimeline::load(&solved)?;
            let (weak_cnt, md) = build_missing_checklist_md(&tl, siglip_threshold, &HashMap::new());
            if let Some(p) = out_md {
                if let Some(par) = p.parent() {
                    if !par.as_os_str().is_empty() {
                        std::fs::create_dir_all(par)?;
                    }
                }
                std::fs::write(&p, &md)?;
                println!("Missing-Source Report ({} beat(s) < {:.3}) -> {}", weak_cnt, siglip_threshold, p.display());
            } else {
                println!("{md}");
            }
        }
        Commands::ServeUi { solved, vault, blueprint, manifest, cartridge, cartridges_dir, media_dir, addr } => {
            let tl = SolvedTimeline::load(&solved)?;
            let default_cart = cartridge.unwrap_or_else(|| cartridges_dir.join(format!("{}.toml", tl.cartridge_name)));
            serve_director_ui(&StudioConfig {
                solved_path: solved,
                vault_path: vault,
                blueprint_path: blueprint,
                manifest_path: manifest,
                cartridge_path: default_cart,
                cartridges_dir,
                media_dir,
                addr,
            })?;
        }
        Commands::RunProject { project_dir, topic, video_title, srt, voice, bgm, local_dir, cartridge, draft_name, no_video_hunt } => {
            std::fs::create_dir_all(&project_dir)?;
            let spec = CartridgeSpec::load(&cartridge)?;
            let project_name = project_dir.file_name().and_then(|s| s.to_str()).unwrap_or("CineCore_Project").to_string();
            let bp_path = project_dir.join("blueprint.json");
            let mf_path = project_dir.join("sources.json");
            let vault_dir = project_dir.join("vault");
            let media_dir = project_dir.join("hunted_media");
            let solved_path = project_dir.join("solved.json");

            let srt_p = resolve_srt_or_transcribe(srt.as_deref(), &voice, &project_dir)?;
            let bp = compile_blueprint_from_srt(&project_name, &video_title, &srt_p, &voice, &bgm, &spec)?;
            bp.save(&bp_path)?;

            if !mf_path.is_file() {
                let mut args = vec![
                    "--mode".into(), "hunt-topic".into(),
                    "--topic".into(), topic,
                    "--manifest".into(), mf_path.to_string_lossy().to_string(),
                    "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                    "--photos".into(), "6".into(),
                    "--videos".into(), "3".into(),
                ];
                if let Some(ld) = local_dir {
                    args.push("--local-dir".into());
                    args.push(ld.to_string_lossy().to_string());
                }
                if no_video_hunt {
                    args.push("--no-video".into());
                }
                let _ = run_source_hunter(&args)?;
            }

            let mf = SourceManifest::load(&mf_path)?;
            let vs = build_deep_vault(&mf, &vault_dir, "google/siglip2-so400m-patch14-384", 0, false, false)?;
            let work = project_dir.join("solver_tmp");
            let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
            let mut solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
            solved.save(&solved_path)?;

            // Closed-loop 1-pass gap refill for weak beats
            let mut gap_args = vec![
                "--mode".into(), "hunt-gaps".into(),
                "--solved".into(), solved_path.to_string_lossy().to_string(),
                "--manifest".into(), mf_path.to_string_lossy().to_string(),
                "--media-dir".into(), media_dir.to_string_lossy().to_string(),
                "--siglip-threshold".into(), "0.085".into(),
                "--max-beats".into(), "5".into(),
            ];
            if no_video_hunt {
                gap_args.push("--no-video".into());
            }
            let _ = run_source_hunter(&gap_args);
            let mf2 = SourceManifest::load(&mf_path)?;
            let vs2 = build_deep_vault(&mf2, &vault_dir, &vs.model_id, 0, false, false)?;
            solved = solve_sequence(&bp, &vs2, &spec, Some(&embs), 8)?;
            solved.save(&solved_path)?;

            let exp = export_capcut_v9(&solved, &vs2, &spec, &project_dir.join("overlays"), None, draft_name.as_deref(), true, true)?;
            run_proof_renderer(&solved_path, &vault_dir.join("vault.json"), &project_dir.join("proof.jpg"))?;
            println!("RunProject Complete -> {} (ID: {})", exp.draft_dir.display(), exp.timeline_id);
        }
        Commands::IndexFilm { vault, out_bible, sheets_dir, srt, film_title, whisper_cache_dir, max_scenes } => {
            let bible = index_film_to_story_bible(
                &vault,
                &out_bible,
                &sheets_dir,
                srt.as_deref(),
                &film_title,
                &whisper_cache_dir,
                max_scenes,
            )?;
            println!(
                "Story Bible Indexed [{}]: {} scenes | {} character clusters -> {} (sheets: {})",
                bible.film_title,
                bible.scenes.len(),
                bible.character_map.len(),
                out_bible.display(),
                sheets_dir.display()
            );
        }
        Commands::EnrichBible { bible, vault, enrichment } => {
            let (cu, su) = enrich_story_bible(&bible, &vault, &enrichment)?;
            println!(
                "Enriched Story Bible: {} character name(s), {} scene summary(ies) updated.",
                cu, su
            );
        }
        Commands::DenseSlice { bible, vault, scene_id, cue, max_clips } => {
            let created = dense_slice_scene_2fps(&bible, &vault, &scene_id, &cue, max_clips)?;
            println!(
                "Dense 2fps Action Slice [{}]: created {} peak-action atom(s) -> {}",
                scene_id,
                created.len(),
                vault.display()
            );
        }
        Commands::ListPlugins { plugins_dir } => {
            let plugins = list_style_plugins(&plugins_dir)?;
            println!("Style Plugins ({}):", plugins.len());
            for p in plugins {
                println!(
                    "  - {} ({}) [quote_break={}, story_lock={}] — {}",
                    p.name, p.display_name, p.quote_break_enabled, p.default_story_lock, p.description
                );
            }
        }
        Commands::VirtualSearch { query, out, limit } => {
            let idx = virtual_search(&query, &out, limit)?;
            println!(
                "Virtual Web Index [0 MB media downloaded]: {} item(s) -> {}",
                idx.items.len(),
                out.display()
            );
        }
        Commands::VirtualMaterialize { index, picks, manifest, media_dir } => {
            let added = virtual_materialize(&index, &picks, &manifest, &media_dir)?;
            println!("Virtual Materialize: downloaded/cached {} new slice(s) -> {}", added, manifest.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{BeatTier, MediaAtom, MediaMode, Mood, ShotSize, StoryNode};

    fn dummy_atom(id: &str, size: ShotSize, lip_flap: bool, sim_vec: Vec<f32>, motion: f32) -> MediaAtom {
        MediaAtom {
            atom_id: id.into(), source_id: format!("src_{id}"), source_title: id.into(),
            uri: "dummy.mp4".into(), kind: "video".into(), phase: "then".into(),
            start_ms: 0, end_ms: 4000, width: 1920, height: 1080, luma: 0.45,
            motion_energy: motion, shot_size: size, has_lip_flap: lip_flap,
            transcript: "".into(), action_caption: "".into(), phash: format!("{:016x}", id.len() as u64 + 100),
            clean: true, tags: vec![], embedding: sim_vec, thumb_path: "".into(),
            crop_zoom: 1.0, has_corner_bug: false, letterbox_ratio: 0.0,
            scene_id: "".into(), characters: vec![], dense_labels: vec![], virtual_url: None,
        }
    }

    fn mk_story_node(
        id: usize, start_ms: u64, end_ms: u64, narration: &str, visual_cue: &str,
        tier: BeatTier, media_mode: MediaMode, mood: Mood,
    ) -> StoryNode {
        StoryNode {
            id, start_ms, end_ms, narration: narration.into(), visual_cue: visual_cue.into(),
            tier, media_mode, mood, section_number: None, section_title: "".into(),
            is_hook: false, is_title_card: false, is_section_start: false,
            lower_third_label: "".into(), required_source_id: None,
            required_scope: None, required_phase: None, quote_keywords: vec![],
            required_scene_id: None, preferred_scene_ids: vec![],
            required_characters: vec![], dense_2fps_action: false, narrative_arc: None,
        }
    }

    #[test]
    fn test_beam_avoids_lip_flap_on_broll_and_picks_speech_on_quote() {
        let mut a1 = dummy_atom("talker", ShotSize::CU, true, vec![1.0, 0.0], 0.05);
        a1.phash = "0000000000000001".into();
        let mut a2 = dummy_atom("silent_broll", ShotSize::MS, false, vec![0.95, 0.1], 0.05);
        a2.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "test".into(), model_id: "test".into(), atoms: vec![a1, a2] };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                mk_story_node(1, 0, 3000, "Narrator line", "quiet room", BeatTier::Broll, MediaMode::Film, Mood::Reflective),
                mk_story_node(2, 3000, 6000, "Movie quote", "actor talking", BeatTier::Quote, MediaMode::Film, Mood::Neutral),
            ],
        };
        let spec = CartridgeSpec {
            name: "docu".into(), description: "".into(), min_width: 640, min_clip_ms: 1800,
            max_clip_ms: 4500, hero_max_clip_ms: 6000, forbid_lip_flap_on_broll: true,
            chronological_weight: 0.0, semantic_weight: 20.0, transcript_weight: 1.0,
            motion_match_weight: 3.0, shot_variety_penalty: 2.5, luma_jump_penalty: 2.0,
            same_source_penalty: 2.0, dissolve_on_section: true, dissolve_on_photo_shift: true,
            dissolve_all: false, dissolve_ms: 400, show_section_titles: true,
            show_lower_thirds: true, grain_opacity: 0.2, vignette_opacity: 0.8,
            bgm_volume: 0.14, quote_volume: 0.9, watermark_opacity: 0.35,
        };
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("silent_broll"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("talker"));
    }

    #[test]
    fn test_hero_strict_source_and_zero_repeat() {
        let mut a1 = dummy_atom("a1", ShotSize::WS, false, vec![1.0, 0.0], 0.05);
        a1.source_id = "exact_hero_src".into();
        a1.phash = "0000000000000000".into();
        let mut a2 = dummy_atom("a2", ShotSize::MS, false, vec![1.0, 0.0], 0.05);
        a2.source_id = "other_src".into();
        a2.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "test".into(), model_id: "test".into(), atoms: vec![a1, a2] };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    required_source_id: Some("exact_hero_src".into()),
                    ..mk_story_node(1, 0, 3500, "Hero", "hero", BeatTier::Hero, MediaMode::Film, Mood::Nostalgic)
                },
                mk_story_node(2, 3500, 7000, "Broll", "broll", BeatTier::Broll, MediaMode::Film, Mood::Neutral),
            ],
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let solved = solve_sequence(&bp, &vault, &spec, None, 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("a1"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("a2"));
    }

    #[test]
    fn test_srt_blueprint_compiler_sections_now_quotes_and_zero_gaps() {
        let tmp = std::env::temp_dir().join("cinecore_test_srt_1.srt");
        std::fs::write(&tmp, "\
1
00:00:00,200 --> 00:00:03,000
In 1990 this classic holiday film surprised everyone.

2
00:00:03,400 --> 00:00:07,000
Number 1. The Battle Plan was improvised quickly.

3
00:00:07,500 --> 00:00:11,000
He screamed in shock after slapping on aftershave.

4
00:00:11,500 --> 00:00:15,500
Today in 2026 Macaulay Culkin still celebrates at his reunion.
").unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"top15_docu\"\n").unwrap();
        let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(bp.nodes.len(), 4);
        assert_eq!(bp.nodes[0].start_ms, 0);
        for w in bp.nodes.windows(2) {
            assert_eq!(w[0].end_ms, w[1].start_ms, "0ms gap invariant violated");
        }
        assert!(bp.nodes[1].is_section_start);
        assert_eq!(bp.nodes[1].section_number, Some(1));
        assert_eq!(bp.nodes[2].tier, BeatTier::Quote);
        assert_eq!(bp.nodes[3].media_mode, MediaMode::Photo);
        assert_eq!(bp.nodes[3].tier, BeatTier::Hero);
    }

    #[test]
    fn test_blueprint_inline_visual_tag_parsing() {
        let tmp = std::env::temp_dir().join("cinecore_test_srt_2.srt");
        std::fs::write(&tmp, "\
1
00:00:00,000 --> 00:00:04,000
Behind every hit stands grit. [VISUAL: Snowy brick house glowing at night] [HERO: src_house]
").unwrap();
        let spec: CartridgeSpec = toml::from_str("name = \"tstudio\"\n").unwrap();
        let bp = compile_blueprint_from_srt("Demo", "Title", &tmp, "", "", &spec).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(bp.nodes[0].narration, "Behind every hit stands grit.");
        assert_eq!(bp.nodes[0].visual_cue, "Snowy brick house glowing at night");
        assert_eq!(bp.nodes[0].required_source_id.as_deref(), Some("src_house"));
        assert_eq!(bp.nodes[0].tier, BeatTier::Hero);
    }

    #[test]
    fn test_solver_penalizes_corner_bug_tiebreaker() {
        let mut dirty = dummy_atom("dirty_logo", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        dirty.has_corner_bug = true;
        dirty.crop_zoom = 1.12;
        dirty.phash = "0000000000000001".into();

        let mut clean = dummy_atom("clean_frame", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        clean.has_corner_bug = false;
        clean.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![dirty, clean] };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![mk_story_node(1, 0, 3000, "Scene", "Scene", BeatTier::Broll, MediaMode::Film, Mood::Neutral)],
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let embs = vec![vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("clean_frame"));
    }

    #[test]
    fn test_export_applies_ken_burns_crop_zoom_and_quote_bgm_ducking() {
        let base = std::env::temp_dir().join("cinecore_export_test_unit");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let dummy_img = base.join("pic.jpg");
        let dummy_bgm = base.join("bgm.wav");
        // Write 1x1 JPEG-like header & simple WAV via existing test files isn't even needed if probe falls back,
        // wait validate_solved_timeline checks is_file(), so let's generate real tiny image & wav via ffmpeg
        let st1 = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=320x180:d=1", "-frames:v", "1"])
            .arg(&dummy_img).status().unwrap();
        assert!(st1.success());
        let st2 = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=44100:cl=mono:d=6", "-c:a", "pcm_s16le"])
            .arg(&dummy_bgm).status().unwrap();
        assert!(st2.success());

        let mut a_vid = dummy_atom("vid_bug", ShotSize::WS, true, vec![1.0, 0.0], 0.02);
        a_vid.uri = dummy_img.to_string_lossy().to_string(); // valid file on disk for probe
        a_vid.kind = "video".into();
        a_vid.crop_zoom = 1.18;

        let mut a_pho = dummy_atom("pho_now", ShotSize::CU, false, vec![1.0, 0.0], 0.0);
        a_pho.uri = dummy_img.to_string_lossy().to_string();
        a_pho.kind = "photo".into();
        a_pho.phase = "now".into();
        a_pho.phash = "1234567890abcdef".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![a_vid, a_pho] };
        let tl = SolvedTimeline {
            project_name: "TestProj".into(),
            video_title: "Test".into(),
            cartridge_name: "tstudio_tribute".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: dummy_bgm.to_string_lossy().to_string(),
            watermark_label: "CC".into(),
            nodes: vec![
                cinecore_ir::SolvedNode {
                    node: mk_story_node(1, 0, 2500, "Quote!", "", BeatTier::Quote, MediaMode::Film, Mood::Neutral),
                    chosen_atom_id: Some("vid_bug".into()),
                    top_candidates: vec![],
                },
                cinecore_ir::SolvedNode {
                    node: mk_story_node(2, 2500, 5000, "Today look.", "", BeatTier::Hero, MediaMode::Photo, Mood::Reflective),
                    chosen_atom_id: Some("pho_now".into()),
                    top_candidates: vec![],
                },
            ],
        };
        let spec: CartridgeSpec = toml::from_str("name = \"tstudio_tribute\"\nbgm_volume = 0.20\n").unwrap();
        let drafts_root = base.join("drafts");
        let ov_dir = base.join("overlays");
        let res = export_capcut_v9(&tl, &vault, &spec, &ov_dir, Some(&drafts_root), Some("UnitDraft"), false, true).unwrap();

        let dc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(res.draft_dir.join("draft_content.json")).unwrap()).unwrap();
        let tracks = dc["tracks"].as_array().unwrap();
        let v1_segs = tracks[0]["segments"].as_array().unwrap();
        assert!((v1_segs[0]["clip"]["scale"]["x"].as_f64().unwrap() - 1.18).abs() < 0.01);
        assert_eq!(v1_segs[1]["common_keyframes"].as_array().unwrap().len(), 2);

        let a2_segs = tracks[7]["segments"].as_array().unwrap();
        assert_eq!(a2_segs.len(), 2);
        assert!(a2_segs[0]["volume"].as_f64().unwrap() < a2_segs[1]["volume"].as_f64().unwrap());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_adaptive_max_shots_for_full_movie_vs_short_clip() {
        use cinecore_vault::adaptive_max_shots;
        assert_eq!(adaptive_max_shots(120_000, 0), 48);
        assert_eq!(adaptive_max_shots(900_000, 0), 320);
        assert_eq!(adaptive_max_shots(5_400_000, 0), 1500);
        assert_eq!(adaptive_max_shots(5_400_000, 50), 50);
    }

    #[test]
    fn test_apply_director_lock_marks_rejected_unclean_and_updates_pick() {
        let mut a1 = dummy_atom("old_bad", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        a1.clean = true;
        let a2 = dummy_atom("good_pick", ShotSize::MS, false, vec![1.0, 0.0], 0.02);
        let mut vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![a1, a2] };
        let mut tl = SolvedTimeline {
            project_name: "LockTest".into(),
            video_title: "LockTest".into(),
            cartridge_name: "top15_docu".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: "".into(),
            watermark_label: "CC".into(),
            nodes: vec![cinecore_ir::SolvedNode {
                node: mk_story_node(8, 0, 3000, "Kevin eats ice cream", "Boy eating big ice cream", BeatTier::Broll, MediaMode::Film, Mood::Nostalgic),
                chosen_atom_id: Some("old_bad".into()),
                top_candidates: vec![],
            }],
        };
        let lock_json = serde_json::json!({
            "picks": { "8": "good_pick" },
            "reject_atoms": ["old_bad"],
            "missing_notes": { "8": "Need 1990 ice cream scene" }
        });
        let (picked, rejected, notes) = apply_director_lock_impl(&mut tl, &mut vault, &lock_json).unwrap();
        assert_eq!(picked, 1);
        assert_eq!(rejected, 1);
        assert!(!vault.atoms[0].clean);
        assert_eq!(tl.nodes[0].chosen_atom_id.as_deref(), Some("good_pick"));
        let (weak_cnt, md) = build_missing_checklist_md(&tl, 0.085, &notes);
        assert_eq!(weak_cnt, 1);
        assert!(md.contains("Need 1990 ice cream scene"));
    }

    #[test]
    fn test_scope_isolation_prevents_cross_actor_leak() {
        let mut wrong_star = dummy_atom("culkin_high_sim", ShotSize::WS, false, vec![1.0, 0.0], 0.02);
        wrong_star.tags = vec!["char_35".into()];
        wrong_star.phash = "0000000000000001".into();

        let mut right_star = dummy_atom("mara_then_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
        right_star.tags = vec!["char_34".into()];
        right_star.phase = "then".into();
        right_star.phash = "1111111111111111".into();

        let mut right_now = dummy_atom("mara_now_clip", ShotSize::MS, false, vec![0.4, 0.1], 0.02);
        right_now.tags = vec!["char_34".into()];
        right_now.phase = "now".into();
        right_now.phash = "ffffffffffffffff".into();

        let vault = VaultStore { topic: "t".into(), model_id: "t".into(), atoms: vec![wrong_star, right_star, right_now] };
        let bp = DirectorBlueprint {
            project_name: "p".into(), video_title: "t".into(), watermark_label: "W".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    section_number: Some(34), section_title: "Mara Wilson".into(), is_section_start: true,
                    required_scope: Some("char_34".into()), required_phase: Some("then".into()),
                    ..mk_story_node(1, 0, 3000, "Mara in Matilda 1996", "Matilda", BeatTier::Broll, MediaMode::Film, Mood::Nostalgic)
                },
                StoryNode {
                    section_number: Some(34), section_title: "Mara Wilson".into(),
                    required_scope: Some("char_34".into()), required_phase: Some("now".into()),
                    ..mk_story_node(2, 3000, 6000, "In 2026 Mara narrates books", "Mara 2026", BeatTier::Broll, MediaMode::Film, Mood::Reflective)
                },
            ],
        };
        let spec: CartridgeSpec = toml::from_str("name = \"t\"\n").unwrap();
        let embs = vec![vec![1.0, 0.0], vec![1.0, 0.0]];
        let solved = solve_sequence(&bp, &vault, &spec, Some(&embs), 4).unwrap();
        assert_eq!(solved.nodes[0].chosen_atom_id.as_deref(), Some("mara_then_clip"));
        assert_eq!(solved.nodes[1].chosen_atom_id.as_deref(), Some("mara_now_clip"));
    }
}

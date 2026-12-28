use anyhow::{anyhow, Result};
use cinecore_export::export_capcut_v9;
use cinecore_ir::{
    CartridgeSpec, DirectorBlueprint, MediaAtom, SolvedTimeline, SourceManifest, VaultStore,
};
use cinecore_solver::solve_sequence;
use cinecore_vault::{build_deep_vault, encode_blueprint_cues, run_source_hunter};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct StudioConfig {
    pub solved_path: PathBuf,
    pub vault_path: PathBuf,
    pub blueprint_path: Option<PathBuf>,
    pub manifest_path: Option<PathBuf>,
    pub cartridge_path: PathBuf,
    pub cartridges_dir: PathBuf,
    pub media_dir: PathBuf,
    pub addr: String,
}

#[derive(Deserialize)]
struct SwapReq {
    node_id: usize,
    atom_id: String,
}

#[derive(Deserialize)]
struct CueReq {
    node_id: usize,
    visual_cue: String,
}

#[derive(Deserialize, Default)]
struct ActionReq {
    cartridge: Option<String>,
    siglip_threshold: Option<f64>,
    max_beats: Option<usize>,
    draft_name: Option<String>,
    local_dir: Option<String>,
    urls: Option<String>,
    cue: Option<String>,
    scope: Option<String>,
    phase: Option<String>,
    cookies_browser: Option<String>,
    out_dir: Option<String>,
    #[serde(default)]
    register_in_capcut: bool,
}

/// Locate the Studio project root from a solved plan path.
fn studio_project_root(cfg: &StudioConfig) -> Result<PathBuf> {
    cfg.solved_path
        .ancestors()
        .find(|p| p.join("studio.json").is_file() && p.join("blueprint.json").is_file())
        .map(Path::to_owned)
        .ok_or_else(|| anyhow!("Studio project root not found near {}", cfg.solved_path.display()))
}

fn read_body_json<T: for<'de> Deserialize<'de>>(req: &mut tiny_http::Request) -> Result<T> {
    let mut buf = String::new();
    req.as_reader().read_to_string(&mut buf)?;
    Ok(serde_json::from_str(&buf)?)
}

fn json_resp(val: serde_json::Value, code: u16) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_string(val.to_string())
        .with_status_code(code)
        .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap())
}

fn list_cartridges(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push(stem.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

fn build_state_json(cfg: &StudioConfig) -> Result<serde_json::Value> {
    let solved = SolvedTimeline::load(&cfg.solved_path)?;
    let vault = VaultStore::load(&cfg.vault_path)?;
    let amap: HashMap<&str, &MediaAtom> = vault.atoms.iter().map(|a| (a.atom_id.as_str(), a)).collect();

    let (avg_siglip, measured)=solved.measured_similarity();
    let mut weak_beats = 0usize;
    let mut auto_crops = 0usize;
    let mut total_ms = 0u64;
    let mut nodes_json = Vec::with_capacity(solved.nodes.len());

    for sn in &solved.nodes {
        let n = &sn.node;
        total_ms = total_ms.max(n.end_ms);
        let chosen = sn.chosen_atom_id.as_deref().and_then(|id| amap.get(id).copied());
        let sig=sn.chosen_similarity();
        let needs_review=chosen.is_none() || sn.needs_visual_review() ||
            chosen.is_some_and(|a|!n.cast_matches(a)|| !n.accepts_take(a)||n.spoken_conflict(a));
        if needs_review {
            weak_beats += 1;
        }
        if let Some(a) = chosen {
            if a.crop_zoom > 1.01 {
                auto_crops += 1;
            }
        }
        nodes_json.push(json!({
            "node": n,
            "shot_role": n.shot_role(),
            "action_at_ms": n.action_ms().ok().flatten().map(|t|n.start_ms+t),
            "needs_review": needs_review,
            "reason": sn.refill_reason,
            "chosen_atom_id": sn.chosen_atom_id,
            "chosen_atom": chosen.map(|a| json!({
                "atom_id": a.atom_id,
                "source_id": a.source_id,
                "kind": a.kind,
                "phase": a.phase,
                "start_ms": a.start_ms,
                "end_ms": a.end_ms,
                "shot_size": a.shot_size,
                "motion_energy": a.motion_energy,
                "crop_zoom": a.crop_zoom,
                "has_corner_bug": a.has_corner_bug,
                "siglip": sig,
            })),
            "top_candidates": sn.top_candidates,
        }));
    }

    Ok(json!({
        "project_name": solved.project_name,
        "video_title": solved.video_title,
        "cartridge_name": solved.cartridge_name,
        "available_cartridges": list_cartridges(&cfg.cartridges_dir),
        "has_blueprint": cfg.blueprint_path.as_ref().is_some_and(|p| p.is_file()),
        "has_manifest": cfg.manifest_path.as_ref().is_some_and(|p| p.is_file()),
        "is_studio": solved.studio.is_some(),
        "stats": {
            "nodes": solved.nodes.len(),
            "vault_atoms": vault.atoms.len(),
            "duration_s": (total_ms as f64) / 1000.0,
            "avg_siglip": avg_siglip,
            "measured": measured,
            "premixed": solved.premixed,
            "weak_beats": weak_beats,
            "auto_crops": auto_crops,
        },
        "nodes": nodes_json,
    }))
}

fn serve_media_range(req: tiny_http::Request, path: &Path, kind: &str) {
    let Ok(mut file) = File::open(path) else {
        let _ = req.respond(tiny_http::Response::from_string("Media missing").with_status_code(404));
        return;
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let ctype = if kind == "photo" {
        if path.extension().and_then(|e| e.to_str()).unwrap_or("").eq_ignore_ascii_case("png") {
            "image/png"
        } else {
            "image/jpeg"
        }
    } else {
        "video/mp4"
    };

    let range_hdr = req
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Range"))
        .map(|h| h.value.as_str().to_string());

    if let Some(rh) = range_hdr {
        if let Some(spec) = rh.strip_prefix("bytes=") {
            let parts: Vec<&str> = spec.split('-').collect();
            if parts.len() == 2 && size > 0 {
                let start: u64 = parts[0].parse().unwrap_or(0).min(size.saturating_sub(1));
                let end: u64 = if parts[1].is_empty() {
                    (start + 2_097_151).min(size - 1)
                } else {
                    parts[1].parse().unwrap_or(size - 1).min(size - 1)
                };
                let len = (end - start + 1) as usize;
                let mut buf = vec![0u8; len];
                if file.seek(SeekFrom::Start(start)).is_ok() && file.read_exact(&mut buf).is_ok() {
                    let resp = tiny_http::Response::from_data(buf)
                        .with_status_code(206)
                        .with_header(tiny_http::Header::from_bytes("Content-Type", ctype).unwrap())
                        .with_header(tiny_http::Header::from_bytes("Accept-Ranges", "bytes").unwrap())
                        .with_header(
                            tiny_http::Header::from_bytes(
                                "Content-Range",
                                format!("bytes {start}-{end}/{size}"),
                            )
                            .unwrap(),
                        );
                    let _ = req.respond(resp);
                    return;
                }
            }
        }
    }

    let mut all = Vec::new();
    if file.read_to_end(&mut all).is_ok() {
        let resp = tiny_http::Response::from_data(all)
            .with_header(tiny_http::Header::from_bytes("Content-Type", ctype).unwrap())
            .with_header(tiny_http::Header::from_bytes("Accept-Ranges", "bytes").unwrap());
        let _ = req.respond(resp);
    } else {
        let _ = req.respond(tiny_http::Response::from_string("Read error").with_status_code(500));
    }
}

const STUDIO_HTML: &str = r#"<!doctype html>
<html lang="vi">
<head>
<meta charset="utf-8"/>
<title>CineCore v0.10.0 Director Studio</title>
<style>
  :root { --bg:#0d0f14; --panel:#161a23; --card:#1f2430; --accent:#facc15; --cyan:#38bdf8; --red:#f87171; --green:#34d399; --txt:#e5e7eb; --muted:#9ca3af; }
  * { box-sizing:border-box; }
  body { margin:0; background:var(--bg); color:var(--txt); font-family:Inter,system-ui,sans-serif; }
  header { position:sticky; top:0; z-index:20; background:rgba(13,15,20,0.95); backdrop-filter:blur(8px); border-bottom:1px solid #2b3140; padding:14px 20px; display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:12px; }
  .brand h1 { margin:0; font-size:18px; color:var(--accent); }
  .stats { display:flex; gap:10px; flex-wrap:wrap; font-size:12px; margin-top:4px; }
  .pill { background:var(--card); border:1px solid #2f3646; border-radius:999px; padding:3px 10px; }
  .actions { display:flex; gap:8px; flex-wrap:wrap; align-items:center; }
  .local-bar { background:#11151d; border-bottom:1px solid #2b3140; padding:10px 20px; display:flex; gap:8px; align-items:center; flex-wrap:wrap; }
  .missing-banner { background:#451a03; border:1px solid #d97706; color:#fde68a; border-radius:8px; padding:12px 16px; margin-bottom:14px; font-size:13px; display:none; }
  select, button, input { background:#1c212c; color:var(--txt); border:1px solid #353d4f; border-radius:6px; padding:7px 11px; font-size:13px; }
  button { cursor:pointer; font-weight:600; transition:0.15s; }
  button:hover { border-color:var(--accent); }
  .btn-primary { background:var(--accent); color:#111; border-color:var(--accent); }
  .btn-hunt { background:#0ea5e9; color:#fff; border-color:#0ea5e9; }
  .btn-export { background:var(--green); color:#052e16; border-color:var(--green); }
  #toast { position:fixed; bottom:18px; right:18px; background:#1e293b; border:1px solid var(--accent); padding:10px 16px; border-radius:8px; display:none; z-index:50; max-width:440px; font-size:13px; }
  main { padding:16px 20px; max-width:1480px; margin:0 auto; }
  .beat { background:var(--panel); border:1px solid #272c38; border-radius:10px; padding:14px; margin-bottom:14px; display:grid; grid-template-columns:340px 1fr; gap:16px; }
  .beat-left { display:flex; flex-direction:column; gap:8px; }
  .badges { display:flex; gap:6px; flex-wrap:wrap; font-size:11px; }
  .b { padding:2px 8px; border-radius:4px; font-weight:700; background:#2a303d; }
  .b-hero { background:#facc15; color:#111; }
  .b-quote { background:#38bdf8; color:#082f49; }
  .b-weak { background:#991b1b; color:#fecaca; }
  .b-clean { background:#065f46; color:#a7f3d0; }
  .cue-row { display:flex; gap:6px; }
  .cue-row input { flex:1; font-size:12px; }
  .cands { display:grid; grid-template-columns:repeat(auto-fill, minmax(195px,1fr)); gap:10px; }
  .cand { background:var(--card); border:2px solid transparent; border-radius:8px; padding:8px; display:flex; flex-direction:column; gap:6px; }
  .cand.active { border-color:var(--accent); }
  .cand img { width:100%; aspect-ratio:16/9; object-fit:cover; border-radius:5px; cursor:pointer; }
  .cand-meta { font-size:11px; color:var(--muted); line-height:1.35; word-break:break-word; }
  .modal { position:fixed; inset:0; background:rgba(0,0,0,0.8); display:none; align-items:center; justify-content:center; z-index:40; }
  .modal-box { background:var(--panel); border:1px solid #353d4f; border-radius:10px; padding:16px; width:min(920px,92vw); max-height:88vh; overflow:auto; }
  .vault-grid { display:grid; grid-template-columns:repeat(auto-fill, minmax(170px,1fr)); gap:10px; margin-top:12px; }
</style>
</head>
<body>
<header>
  <div class="brand">
    <h1 id="title">CineCore v0.10.0 Director Studio</h1>
    <div class="stats" id="stats"></div>
  </div>
  <div class="actions">
    <select id="cartSelect"></select>
    <button onclick="resolveAll()">Re-Solve</button>
    <button class="btn-hunt" onclick="huntGaps()">Hunt Gaps (Săn bù cảnh yếu)</button>
    <button id="exportBtn" class="btn-export" onclick="exportCapcut()" title="Legacy export for non-Studio timelines">Export CapCut (legacy)</button>
  </div>
</header>
<div class="local-bar">
  <span style="font-size:12px;color:#9ca3af">Thư mục phim gốc / ảnh mới của bạn:</span>
  <input id="localDirInput" placeholder="VD: local_sources" style="min-width:340px;flex:1"/>
  <button class="btn-primary" onclick="ingestLocal()">Ingest Local Movie / Folder</button>
</div>
<div class="local-bar">
  <span style="font-size:12px;color:#38bdf8;font-weight:700">Paste Any URLs (Zero-Download Stream Sniper):</span>
  <input id="urlsInput" placeholder="Dán 1 hoặc nhiều link (YouTube, Archive, Vimeo, X, TikTok, MP4/JPG...)" style="min-width:300px;flex:2"/>
  <input id="urlsCueInput" placeholder="Visual cue để soi đúng giây (VD: Christian Bale Batman)" style="min-width:220px;flex:1"/>
  <input id="urlsScopeInput" placeholder="Scope (VD: char_33)" style="width:120px"/>
  <select id="urlsPhaseSelect">
    <option value="now">now</option>
    <option value="adult_film">adult_film</option>
    <option value="then">then</option>
  </select>
  <select id="cookiesBrowserSelect" title="Browser session for yt-dlp">
    <option value="">Cookies: None</option>
    <option value="chrome">Chrome</option>
    <option value="edge">Edge</option>
    <option value="firefox">Firefox</option>
  </select>
  <button class="btn-hunt" onclick="ingestUrls()">Snipe &amp; Ingest URLs</button>
</div>
<main>
  <div id="missingBanner" class="missing-banner"></div>
  <div id="timeline"></div>
</main>
<div id="toast"></div>

<div class="modal" id="previewModal" onclick="if(event.target===this)closeModal('previewModal')">
  <div class="modal-box">
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:10px">
      <b id="previewTitle">Preview</b>
      <button onclick="closeModal('previewModal')">Close</button>
    </div>
    <div id="previewBody"></div>
  </div>
</div>

<div class="modal" id="vaultModal" onclick="if(event.target===this)closeModal('vaultModal')">
  <div class="modal-box">
    <div style="display:flex;gap:8px;align-items:center">
      <b>Browse Entire Vault</b>
      <input id="vaultSearch" placeholder="Filter by id, title, transcript, tag..." oninput="renderVaultGrid()" style="flex:1"/>
      <button onclick="closeModal('vaultModal')">Close</button>
    </div>
    <div class="vault-grid" id="vaultGrid"></div>
  </div>
</div>

<script>
let STATE = null, VAULT = null, VAULT_NODE_ID = null;

function toast(msg, isErr=false) {
  const el = document.getElementById('toast');
  el.style.borderColor = isErr ? '#f87171' : '#facc15';
  el.textContent = msg;
  el.style.display = 'block';
  clearTimeout(window._t);
  window._t = setTimeout(()=> el.style.display='none', 5500);
}

async function api(url, body=null) {
  const opts = body ? {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body)} : {};
  const r = await fetch(url, opts);
  const data = await r.json();
  if (!r.ok) throw new Error(data.error || JSON.stringify(data));
  return data;
}

async function loadState() {
  STATE = await api('/api/state');
  document.getElementById('title').textContent = `${STATE.project_name} — ${STATE.video_title || STATE.cartridge_name}`;
  const exportBtn = document.getElementById('exportBtn');
  if (STATE.is_studio) {
    exportBtn.textContent = 'Studio Export (gated)';
    exportBtn.title = 'Rechecks Studio evidence, rights, hashes and timing before export';
    exportBtn.onclick = exportStudio;
    const legacy = document.getElementById('legacyProduceBtn');
    if (legacy) {
      legacy.disabled = true;
      legacy.title = 'Disabled for Studio projects. Use Studio Export (gated).';
    }
  }
  const st = STATE.stats;
  document.getElementById('stats').innerHTML = `
    <span class="pill">Nodes: <b>${st.nodes}</b></span>
    <span class="pill">Vault Atoms: <b>${st.vault_atoms}</b></span>
    <span class="pill">Duration: <b>${st.duration_s.toFixed(1)}s</b></span>
    <span class="pill">Avg SigLIP2: <b>${similarityText(st.avg_siglip)} · ${st.measured}/${st.nodes}</b></span>
    <span class="pill">Weak (&lt;0.085): <b style="color:${st.weak_beats>0?'#f87171':'#34d399'}">${st.weak_beats}</b></span>
    <span class="pill">Auto-Crops: <b>${st.auto_crops}</b></span>
  `;
  const sel = document.getElementById('cartSelect');
  sel.innerHTML = (STATE.available_cartridges || [STATE.cartridge_name]).map(c =>
    `<option value="${c}" ${c===STATE.cartridge_name?'selected':''}>${c}</option>`
  ).join('');
  await loadMissingBanner();
  renderTimeline();
}

async function loadMissingBanner() {
  const el = document.getElementById('missingBanner');
  try {
    const m = await api('/api/missing');
    if (m.weak_beats && m.weak_beats.length > 0) {
      el.style.display = 'block';
      el.innerHTML = `<b>Cần người cấp thêm nguồn sạch cho ${m.weak_beats.length} beat yếu (SigLIP &lt; 0.085):</b><br/>` +
        m.weak_beats.map(w => `• <b>#N${String(w.node_id).padStart(2,'0')}</b> (${w.timecode}, SigLIP=${similarityText(w.siglip)}): ${w.cue}`).join('<br/>') +
        `<div style="margin-top:6px;font-size:12px;color:#fcd34d">→ Hãy thả file phim gốc (kèm .srt nếu có) hoặc ảnh sạch vào thư mục trên thanh công cụ rồi bấm <b>Ingest Local Movie / Folder</b>.</div>`;
    } else {
      el.style.display = 'none';
    }
  } catch(e) { el.style.display = 'none'; }
}

async function ingestLocal() {
  const dir = (document.getElementById('localDirInput').value || '').trim();
  if (!dir) { toast('Hãy nhập đường dẫn thư mục chứa phim hoặc ảnh!', true); return; }
  toast('Scanning local folder + Full-Movie Adaptive Ingest + Re-Solving...');
  try {
    const cart = document.getElementById('cartSelect').value;
    const r = await api('/api/ingest-local', {local_dir:dir, cartridge:cart});
    toast(`Ingest xong! Tổng Vault=${r.vault_atoms} atoms (Avg SigLIP=${similarityText(r.avg_siglip)})`);
    VAULT = null;
    await loadState();
  } catch(e) { toast(e.message, true); }
}

async function ingestUrls() {
  const urls = (document.getElementById('urlsInput').value || '').trim();
  if (!urls) { toast('Hãy dán ít nhất 1 URL công khai!', true); return; }
  const cue = (document.getElementById('urlsCueInput').value || '').trim();
  const scope = (document.getElementById('urlsScopeInput').value || '').trim();
  const phase = document.getElementById('urlsPhaseSelect').value;
  const cookies_browser = document.getElementById('cookiesBrowserSelect').value;
  const cart = document.getElementById('cartSelect').value;
  toast('Sniping stream keyframes in RAM -> cutting best 12s slice -> Incremental Vault + Re-Solve...');
  try {
    const r = await api('/api/ingest-urls', {urls, cue, scope, phase, cookies_browser, cartridge:cart});
    toast(`Sniped ${r.added_count} URL source(s)! Vault=${r.vault_atoms} atoms (Avg SigLIP=${similarityText(r.avg_siglip)})`);
    VAULT = null;
    await loadState();
  } catch(e) { toast(e.message, true); }
}

function similarityText(score) {
  return Number.isFinite(score) ? score.toFixed(3) : 'chưa đo';
}
function renderTimeline() {
  const wrap = document.getElementById('timeline');
  wrap.innerHTML = STATE.nodes.map(item => {
    const n = item.node, ca = item.chosen_atom;
    const sig = ca?.siglip;
    const tierCls = n.tier === 'hero' ? 'b-hero' : (n.tier === 'quote' ? 'b-quote' : '');
    const weakBadge = item.needs_review ? `<span class="b b-weak">Cần xem · ${similarityText(sig)}</span>` : `<span class="b b-clean">SigLIP ${similarityText(sig)}</span>`;
    const action = item.action_at_ms == null ? '' : ` · ${(item.action_at_ms/1000).toFixed(3)}s`;
    const cropBadge = ca && ca.crop_zoom > 1.01 ? `<span class="b">AutoCrop ${ca.crop_zoom.toFixed(2)}x</span>` : '';
    const candsHtml = (item.top_candidates || []).map(c => {
      const act = c.atom_id === item.chosen_atom_id ? 'active' : '';
      return `<div class="cand ${act}">
        <img src="/thumb/${encodeURIComponent(c.atom_id)}" onclick="previewAtom('${c.atom_id}')" title="Click to preview clip"/>
        <div class="cand-meta"><b>${c.atom_id}</b><br/>${c.reason}</div>
        <div style="display:flex;gap:6px;margin-top:auto">
          <button style="flex:1" onclick="swapAtom(${n.id}, '${c.atom_id}')">${act?'Selected':'Select'}</button>
          <button onclick="previewAtom('${c.atom_id}')">Play</button>
        </div>
      </div>`;
    }).join('');
    return `<div class="beat">
      <div class="beat-left">
        <div class="badges">
          <span class="b">#${n.id} ${(n.start_ms/1000).toFixed(1)}s–${(n.end_ms/1000).toFixed(1)}s</span>
          <span class="b ${tierCls}">${n.tier.toUpperCase()}</span>
          <span class="b">${n.media_mode} / ${n.mood}</span>
          <span class="b">${item.shot_role}${action}</span>
          ${weakBadge}${cropBadge}
        </div>
        <div style="font-size:13px;line-height:1.4"><b>VO:</b> ${n.narration}</div>
        <div class="cue-row">
          <input id="cue_${n.id}" value="${(n.visual_cue||'').replace(/"/g,'&quot;')}" placeholder="Visual cue..."/>
          <button onclick="saveCue(${n.id})">Save Cue</button>
        </div>
        <div style="display:flex;gap:8px;margin-top:4px">
          ${ca ? `<button onclick="previewAtom('${ca.atom_id}')">Preview Chosen</button>` : ''}
          <button onclick="openVault(${n.id})">Browse Vault</button>
        </div>
      </div>
      <div class="cands">${candsHtml}</div>
    </div>`;
  }).join('');
}

async function swapAtom(nodeId, atomId) {
  try { await api('/api/swap', {node_id:nodeId, atom_id:atomId}); toast(`Swapped Beat #${nodeId} -> ${atomId}`); await loadState(); }
  catch(e) { toast(e.message, true); }
}

async function saveCue(nodeId) {
  const val = document.getElementById('cue_'+nodeId).value;
  try { await api('/api/update-cue', {node_id:nodeId, visual_cue:val}); toast(`Đã lưu cảnh #${nodeId}. Chọn Re-Solve để chấm lại.`); await loadState(); }
  catch(e) { toast(e.message, true); }
}

async function resolveAll() {
  toast('Re-solving timeline with SigLIP2 + Beam Search...');
  try {
    const cart = document.getElementById('cartSelect').value;
    const r = await api('/api/resolve', {cartridge:cart});
    toast(`Solved [${r.cartridge}]: avg SigLIP = ${similarityText(r.avg_siglip)}`);
    await loadState();
  } catch(e) { toast(e.message, true); }
}

async function huntGaps() {
  toast('Hunting clean sources for weak beats (<0.085) + incremental vault ingest... Wait 15-40s');
  try {
    const cart = document.getElementById('cartSelect').value;
    const r = await api('/api/hunt-gaps', {cartridge:cart, siglip_threshold:0.085, max_beats:5});
    toast(`Hunt Gaps complete! Added ${r.added_count} sources, Vault=${r.vault_atoms} atoms.`);
    VAULT = null;
    await loadState();
  } catch(e) { toast(e.message, true); }
}

async function exportCapcut() {
  toast('Exporting strict 9-layer CapCut 9.x draft...');
  try {
    const cart = document.getElementById('cartSelect').value;
    const r = await api('/api/export-capcut', {cartridge:cart});
    toast(`Exported CapCut: ${r.draft_dir} (${r.transitions} transitions)`);
  } catch(e) { toast(e.message, true); }
}

async function exportStudio() {
  const out = window.prompt('Thư mục xuất Studio mới (để trống dùng mặc định):', 'studio-export');
  if (out === null) return;
  toast('Đang chạy Studio release gate và xuất CapCut + XML…');
  try {
    const r = await api('/api/export-studio', {out_dir: out.trim(), register_in_capcut: false});
    toast(`Studio export PASS: ${r.output} · ${r.draft_dir}`);
  } catch(e) { toast(e.message, true); }
}

async function openVault(nodeId) {
  VAULT_NODE_ID = nodeId;
  if (!VAULT) VAULT = await api('/api/vault');
  document.getElementById('vaultModal').style.display = 'flex';
  renderVaultGrid();
}

function renderVaultGrid() {
  const q = (document.getElementById('vaultSearch').value || '').toLowerCase();
  const list = (VAULT?.atoms || []).filter(a =>
    !q || `${a.atom_id} ${a.source_title} ${a.transcript} ${(a.tags||[]).join(' ')}`.toLowerCase().includes(q)
  ).slice(0, 48);
  document.getElementById('vaultGrid').innerHTML = list.map(a => `
    <div class="cand">
      <img src="/thumb/${encodeURIComponent(a.atom_id)}" onclick="previewAtom('${a.atom_id}')"/>
      <div class="cand-meta"><b>${a.atom_id}</b><br/>${a.shot_size} | mot=${a.motion_energy.toFixed(2)} | crop=${a.crop_zoom.toFixed(2)}x</div>
      <button onclick="swapAtom(${VAULT_NODE_ID}, '${a.atom_id}'); closeModal('vaultModal')">Pick</button>
    </div>
  `).join('');
}

async function previewAtom(atomId) {
  if (!VAULT) VAULT = await api('/api/vault');
  const a = (VAULT.atoms || []).find(x => x.atom_id === atomId);
  document.getElementById('previewTitle').textContent = `${atomId} (${a ? a.kind : ''})`;
  const body = document.getElementById('previewBody');
  if (a && a.kind === 'photo') {
    body.innerHTML = `<img src="/media/${encodeURIComponent(atomId)}" style="max-width:100%;max-height:70vh;border-radius:8px"/>`;
  } else {
    const s = a ? (a.start_ms/1000).toFixed(2) : 0;
    const e = a ? (a.end_ms/1000).toFixed(2) : 5;
    body.innerHTML = `<video controls autoplay style="width:100%;max-height:70vh;border-radius:8px" src="/media/${encodeURIComponent(atomId)}#t=${s},${e}"></video>
      <p style="font-size:12px;color:#9ca3af">Segment: ${s}s – ${e}s | Crop Zoom: ${a ? a.crop_zoom : 1}x</p>`;
  }
  document.getElementById('previewModal').style.display = 'flex';
}

function closeModal(id) {
  document.getElementById(id).style.display = 'none';
  if (id === 'previewModal') document.getElementById('previewBody').innerHTML = '';
}

loadState();
</script>
</body>
</html>
"#;

pub fn serve_director_ui(cfg: &StudioConfig) -> Result<()> {
    let server = tiny_http::Server::http(&cfg.addr)
        .map_err(|e| anyhow!("Failed to bind Studio Web UI at {}: {e}", cfg.addr))?;
    println!("CineCore v0.10.0 Director Studio listening on http://{} (Ctrl+C to exit)", cfg.addr);

    for mut req in server.incoming_requests() {
        let method = req.method().as_str().to_uppercase();
        let url = req.url().split('?').next().unwrap_or("/").to_string();

        if method == "GET" && url == "/" {
            let page = STUDIO_HTML
                .replace("<main>", &format!("{}\n<main>", crate::studio_wizard::wizard_html()))
                .replace("loadState();", &format!("{}\nloadState();", crate::studio_wizard::wizard_js()));
            let resp = tiny_http::Response::from_string(page)
                .with_header(tiny_http::Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap());
            let _ = req.respond(resp);
        } else if method == "GET" && url == "/api/state" {
            match build_state_json(cfg) {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "GET" && url == "/api/missing" {
            let res: Result<_> = (|| {
                let tl = SolvedTimeline::load(&cfg.solved_path)?;
                let mut weak = Vec::new();
                for sn in &tl.nodes {
                    let n = &sn.node;
                    let sig=sn.chosen_similarity();
                    if sn.needs_visual_review() {
                        weak.push(json!({
                            "node_id": n.id,
                            "timecode": format!("{:.1}s-{:.1}s", n.start_ms as f64 / 1000.0, n.end_ms as f64 / 1000.0),
                            "siglip": sig,
                            "cue": n.effective_cue(),
                        }));
                    }
                }
                Ok(json!({"weak_beats": weak}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "GET" && url == "/api/vault" {
            match VaultStore::load(&cfg.vault_path) {
                Ok(vs) => {
                    let slim: Vec<_> = vs.atoms.iter().map(|a| json!({
                        "atom_id": a.atom_id, "source_id": a.source_id, "source_title": a.source_title,
                        "kind": a.kind, "phase": a.phase, "start_ms": a.start_ms, "end_ms": a.end_ms,
                        "shot_size": a.shot_size, "motion_energy": a.motion_energy, "transcript": a.transcript,
                        "tags": a.tags, "crop_zoom": a.crop_zoom, "has_corner_bug": a.has_corner_bug
                    })).collect();
                    let _ = req.respond(json_resp(json!({"atoms": slim}), 200));
                }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "GET" && url.starts_with("/thumb/") {
            let aid = url.strip_prefix("/thumb/").unwrap_or("");
            if let Ok(vs) = VaultStore::load(&cfg.vault_path) {
                if let Some(a) = vs.atoms.iter().find(|x| x.atom_id == aid) {
                    if let Ok(bytes) = fs::read(&a.thumb_path) {
                        let resp = tiny_http::Response::from_data(bytes)
                            .with_header(tiny_http::Header::from_bytes("Content-Type", "image/jpeg").unwrap());
                        let _ = req.respond(resp);
                        continue;
                    }
                }
            }
            let _ = req.respond(tiny_http::Response::from_string("Not found").with_status_code(404));
        } else if method == "GET" && url.starts_with("/media/") {
            let aid = url.strip_prefix("/media/").unwrap_or("");
            if let Ok(vs) = VaultStore::load(&cfg.vault_path) {
                if let Some(a) = vs.atoms.iter().find(|x| x.atom_id == aid) {
                    serve_media_range(req, Path::new(&a.uri), &a.kind);
                    continue;
                }
            }
            let _ = req.respond(tiny_http::Response::from_string("Not found").with_status_code(404));
        } else if method == "POST" && url == "/api/swap" {
            let res: Result<_> = (|| {
                let body: SwapReq = read_body_json(&mut req)?;
                let mut solved = SolvedTimeline::load(&cfg.solved_path)?;
                let vs = VaultStore::load(&cfg.vault_path)?;
                let atoms=vs.atoms.iter().map(|a|(a.atom_id.as_str(),a)).collect();
                let proposal=solved.proposed_take(body.node_id,&body.atom_id,true,&atoms)?;
                let sn=solved.nodes.iter_mut().find(|sn|sn.node.id==body.node_id)
                    .ok_or_else(||anyhow::anyhow!("Unknown beat"))?;
                *sn=proposal;
                solved.save(&cfg.solved_path)?;
                Ok(json!({"ok": true}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 400)); }
            }
        } else if method == "POST" && url == "/api/update-cue" {
            let res: Result<_> = (|| {
                let body: CueReq = read_body_json(&mut req)?;
                let mut solved = SolvedTimeline::load(&cfg.solved_path)?;
                let sn=solved.nodes.iter_mut().find(|s|s.node.id==body.node_id)
                    .ok_or_else(||anyhow::anyhow!("Unknown beat"))?;
                if sn.node.visual_cue!=body.visual_cue {
                    sn.node.visual_cue=body.visual_cue.clone();
                    sn.invalidate_selection_score();
                }
                solved.save(&cfg.solved_path)?;
                if let Some(bp_p) = &cfg.blueprint_path {
                    if bp_p.is_file() {
                        let mut bp = DirectorBlueprint::load(bp_p)?;
                        if let Some(n) = bp.nodes.iter_mut().find(|n| n.id == body.node_id) {
                            n.visual_cue = body.visual_cue;
                        }
                        bp.save(bp_p)?;
                    }
                }
                Ok(json!({"ok": true}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 400)); }
            }
        } else if method == "POST" && url == "/api/resolve" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req).unwrap_or_default();
                let cart_p = body.cartridge.as_deref()
                    .map(|c| cfg.cartridges_dir.join(format!("{c}.toml")))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| cfg.cartridge_path.clone());
                let spec = CartridgeSpec::load(&cart_p)?;
                let vs = VaultStore::load(&cfg.vault_path)?;
                // Changes in Studio refer to the currently edited beat ids,
                // including any revised timing and explicit take locks.
                let bp = SolvedTimeline::load(&cfg.solved_path)?.as_edit_blueprint();
                let work = cfg.solved_path.parent().unwrap_or(Path::new(".")).join("solver_tmp");
                let embs = encode_blueprint_cues(&bp, &work, &vs.model_id)?;
                let solved = solve_sequence(&bp, &vs, &spec, Some(&embs), 8)?;
                solved.save(&cfg.solved_path)?;
                let (avg,_) = solved.measured_similarity();
                Ok(json!({"cartridge": spec.name, "avg_siglip": avg}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "POST" && url == "/api/hunt-gaps" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req).unwrap_or_default();
                let Some(mf_p) = cfg.manifest_path.as_ref().filter(|p| p.is_file()) else {
                    return Err(anyhow!("Studio started without --manifest; cannot run hunt-gaps."));
                };
                let args = vec![
                    "--mode".into(), "hunt-gaps".into(),
                    "--solved".into(), cfg.solved_path.to_string_lossy().to_string(),
                    "--manifest".into(), mf_p.to_string_lossy().to_string(),
                    "--media-dir".into(), cfg.media_dir.to_string_lossy().to_string(),
                    "--siglip-threshold".into(), format!("{:.3}", body.siglip_threshold.unwrap_or(0.085)),
                    "--max-beats".into(), format!("{}", body.max_beats.unwrap_or(5)),
                ];
                let raw_out = run_source_hunter(&args)?;
                let hunt_json: serde_json::Value = serde_json::from_str(raw_out.trim().lines().last().unwrap_or("{}"))?;
                let mf = SourceManifest::load(mf_p)?;
                let vault_dir = cfg.vault_path.parent().unwrap_or(Path::new("."));
                let old_vs = VaultStore::load(&cfg.vault_path)?;
                let new_vs = build_deep_vault(&mf, vault_dir, &old_vs.model_id, 0, false, false)?;
                let cart_p = body.cartridge.as_deref()
                    .map(|c| cfg.cartridges_dir.join(format!("{c}.toml")))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| cfg.cartridge_path.clone());
                let spec = CartridgeSpec::load(&cart_p)?;
                let old_tl = SolvedTimeline::load(&cfg.solved_path)?;
                let bp=old_tl.as_edit_blueprint();
                let work = cfg.solved_path.parent().unwrap_or(Path::new(".")).join("solver_tmp");
                let embs = encode_blueprint_cues(&bp, &work, &new_vs.model_id)?;
                let solved = solve_sequence(&bp, &new_vs, &spec, Some(&embs), 8)?;
                solved.save(&cfg.solved_path)?;
                let added_cnt = hunt_json.get("added_sources").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                Ok(json!({"added_count": added_cnt, "vault_atoms": new_vs.atoms.len()}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "POST" && url == "/api/ingest-local" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req)?;
                let local_dir = body.local_dir.ok_or_else(|| anyhow!("Missing local_dir"))?;
                let Some(mf_p) = cfg.manifest_path.as_ref().filter(|p| p.is_file()) else {
                    return Err(anyhow!("Studio started without --manifest; cannot ingest local folder."));
                };
                let old_tl = SolvedTimeline::load(&cfg.solved_path)?;
                let args = vec![
                    "--mode".into(), "hunt-topic".into(),
                    "--topic".into(), old_tl.project_name.clone(),
                    "--manifest".into(), mf_p.to_string_lossy().to_string(),
                    "--local-dir".into(), local_dir,
                    "--photos".into(), "0".into(),
                    "--videos".into(), "0".into(),
                ];
                let _ = run_source_hunter(&args)?;
                let mf = SourceManifest::load(mf_p)?;
                let vault_dir = cfg.vault_path.parent().unwrap_or(Path::new("."));
                let old_vs = VaultStore::load(&cfg.vault_path)?;
                let new_vs = build_deep_vault(&mf, vault_dir, &old_vs.model_id, 0, false, false)?;
                let cart_p = body.cartridge.as_deref()
                    .map(|c| cfg.cartridges_dir.join(format!("{c}.toml")))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| cfg.cartridge_path.clone());
                let spec = CartridgeSpec::load(&cart_p)?;
                let bp=old_tl.as_edit_blueprint();
                let work = cfg.solved_path.parent().unwrap_or(Path::new(".")).join("solver_tmp");
                let embs = encode_blueprint_cues(&bp, &work, &new_vs.model_id)?;
                let solved = solve_sequence(&bp, &new_vs, &spec, Some(&embs), 8)?;
                solved.save(&cfg.solved_path)?;
                let (avg,_) = solved.measured_similarity();
                Ok(json!({"vault_atoms": new_vs.atoms.len(), "avg_siglip": avg}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "POST" && url == "/api/ingest-urls" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req)?;
                let urls = body.urls.ok_or_else(|| anyhow!("Missing urls"))?;
                let Some(mf_p) = cfg.manifest_path.as_ref().filter(|p| p.is_file()) else {
                    return Err(anyhow!("Studio started without --manifest; cannot ingest URLs."));
                };
                let mut args = vec![
                    "--mode".into(), "ingest-urls".into(),
                    "--urls".into(), urls,
                    "--cue".into(), body.cue.unwrap_or_default(),
                    "--scope".into(), body.scope.unwrap_or_default(),
                    "--phase".into(), body.phase.unwrap_or_else(|| "now".to_string()),
                    "--manifest".into(), mf_p.to_string_lossy().to_string(),
                    "--media-dir".into(), cfg.media_dir.to_string_lossy().to_string(),
                    "--slice-sec".into(), "12".into(),
                ];
                if let Some(br) = body.cookies_browser.filter(|b| !b.is_empty()) {
                    args.push("--cookies-from-browser".into());
                    args.push(br);
                }
                let raw_out = run_source_hunter(&args)?;
                let hunt_json: serde_json::Value = serde_json::from_str(raw_out.trim().lines().last().unwrap_or("{}"))?;
                let mf = SourceManifest::load(mf_p)?;
                let vault_dir = cfg.vault_path.parent().unwrap_or(Path::new("."));
                let old_vs = VaultStore::load(&cfg.vault_path)?;
                let new_vs = build_deep_vault(&mf, vault_dir, &old_vs.model_id, 0, false, false)?;
                let cart_p = body.cartridge.as_deref()
                    .map(|c| cfg.cartridges_dir.join(format!("{c}.toml")))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| cfg.cartridge_path.clone());
                let spec = CartridgeSpec::load(&cart_p)?;
                let old_tl = SolvedTimeline::load(&cfg.solved_path)?;
                let bp=old_tl.as_edit_blueprint();
                let work = cfg.solved_path.parent().unwrap_or(Path::new(".")).join("solver_tmp");
                let embs = encode_blueprint_cues(&bp, &work, &new_vs.model_id)?;
                let solved = solve_sequence(&bp, &new_vs, &spec, Some(&embs), 8)?;
                solved.save(&cfg.solved_path)?;
                let (avg,_) = solved.measured_similarity();
                let added_cnt = hunt_json.get("added_sources").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                Ok(json!({"added_count": added_cnt, "vault_atoms": new_vs.atoms.len(), "avg_siglip": avg}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "POST" && url == "/api/export-capcut" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req).unwrap_or_default();
                cinecore_studio::guard_legacy(&cfg.solved_path)?;
                let tl = SolvedTimeline::load(&cfg.solved_path)?;
                let vs = VaultStore::load(&cfg.vault_path)?;
                let cart_p = body.cartridge.as_deref()
                    .map(|c| cfg.cartridges_dir.join(format!("{c}.toml")))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| cfg.cartridge_path.clone());
                let spec = CartridgeSpec::load(&cart_p)?;
                let ov_dir = cfg.solved_path.parent().unwrap_or(Path::new(".")).join("overlays");
                let dname = body.draft_name.unwrap_or_else(|| format!("{}_{}", tl.project_name, spec.name));
                let exp = export_capcut_v9(&tl, &vs, &spec, &ov_dir, None, Some(&dname), true, true)?;
                Ok(json!({"draft_dir": exp.draft_dir, "timeline_id": exp.timeline_id, "transitions": exp.transitions}))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else if method == "POST" && url == "/api/export-studio" {
            let res: Result<_> = (|| {
                let body: ActionReq = read_body_json(&mut req)?;
                let root = studio_project_root(cfg)?;
                let out = body
                    .out_dir
                    .filter(|v| !v.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| root.join("studio-export"));
                let out = if out.is_absolute() { out } else { root.join(out) };
                let release = cinecore_studio::Release::authorize(&root, &cfg.solved_path)?;
                let result = cinecore_export::studio::export(
                    &release,
                    &out,
                    None,
                    body.register_in_capcut,
                )?;
                Ok(json!({
                    "output": out,
                    "draft_dir": result.draft_dir,
                    "revision": release.report().revision,
                    "registered": body.register_in_capcut
                }))
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 400)); }
            }
        } else if method == "POST" && url == "/api/produce" {
            let res: Result<_> = (|| {
                let body: crate::studio_wizard::ProduceReq = read_body_json(&mut req)?;
                crate::studio_wizard::handle_produce(body, cfg)
            })();
            match res {
                Ok(v) => { let _ = req.respond(json_resp(v, 200)); }
                Err(e) => { let _ = req.respond(json_resp(json!({"error": e.to_string()}), 500)); }
            }
        } else {
            let _ = req.respond(tiny_http::Response::from_string("404").with_status_code(404));
        }
    }
    Ok(())
}

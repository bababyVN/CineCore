use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::studio_ui::StudioConfig;

#[derive(Deserialize)]
pub(crate) struct ProduceReq {
    pub project_dir: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub media_dir: String,
    #[serde(default)]
    pub cartridge: String,
    #[serde(default)]
    pub style_dna: String,
    #[serde(default)]
    pub auto_hunt: bool,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub aspect: String,
}

pub(crate) fn wizard_html() -> &'static str {
    r#"<div class="local-bar" style="border-color:#22c55e;background:#0f172a">
  <span style="font-size:12px;color:#4ade80;font-weight:700">1-Click Produce (v0.8.2):</span>
  <input id="wizProjectDir" placeholder="Project Dir (VD: projects\my_docu)" style="min-width:190px;flex:1"/>
  <input id="wizVoice" placeholder="Voice MP3/WAV hoặc Film" style="min-width:180px;flex:1"/>
  <input id="wizMedia" placeholder="Media Folder (tùy chọn)" style="min-width:150px;flex:1"/>
  <input id="wizStyleDna" placeholder="StyleDNA JSON (tùy chọn)" style="min-width:140px"/>
  <select id="wizAspect"><option value="16:9">16:9 YouTube</option><option value="9:16">9:16 Shorts</option></select>
  <select id="wizBackend"><option value="auto">Local + Auto</option><option value="local">0đ Pure Local</option><option value="openai">OpenAI Astra</option><option value="gemini">Gemini BYOK</option></select>
  <label style="font-size:11px;color:#cbd5e1;display:flex;align-items:center;gap:4px"><input type="checkbox" id="wizHunt"/>Auto-Hunt</label>
  <button class="btn-export" onclick="runProduceWizard()">Build CapCut + XML</button>
</div>"#
}

pub(crate) fn wizard_js() -> &'static str {
    r#"async function runProduceWizard() {
  const project_dir = document.getElementById('wizProjectDir').value.trim();
  if (!project_dir) { toast('Nhập Project Dir để chạy 1-Click Produce', true); return; }
  toast('Đang chạy pipeline 1-Click Produce (sẽ mất 1–2 phút)...');
  const res = await fetch('/api/produce', {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({
      project_dir,
      voice: document.getElementById('wizVoice').value.trim(),
      media_dir: document.getElementById('wizMedia').value.trim(),
      style_dna: document.getElementById('wizStyleDna').value.trim(),
      cartridge: document.getElementById('cartSelect').value || 'top15_docu',
      aspect: document.getElementById('wizAspect').value,
      backend: document.getElementById('wizBackend').value,
      auto_hunt: document.getElementById('wizHunt').checked
    })
  });
  const data = await res.json();
  if (data.error) { toast(data.error, true); return; }
  toast('Hoàn tất Produce! Kiểm tra CapCut + timeline.xml trong ' + project_dir);
}"#
}

pub(crate) fn handle_produce(req: ProduceReq, cfg: &StudioConfig) -> anyhow::Result<Value> {
    let exe = std::env::current_exe()?;
    let plugin = if req.cartridge.trim().is_empty() {
        cfg.cartridge_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("top15_docu")
            .to_string()
    } else {
        req.cartridge.trim().to_string()
    };
    let title = if req.title.trim().is_empty() {
        PathBuf::from(&req.project_dir)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("CineCore_Studio")
            .to_string()
    } else {
        req.title.trim().to_string()
    };
    let mut cmd_args = vec![
        "produce".to_string(),
        "--project-dir".into(),
        req.project_dir.clone(),
        "--title".into(),
        title.clone(),
        "--topic".into(),
        if req.topic.trim().is_empty() { title } else { req.topic },
        "--plugin".into(),
        plugin,
        "--aspect".into(),
        if req.aspect.trim().is_empty() { "16:9".into() } else { req.aspect },
        "--backend".into(),
        if req.backend.trim().is_empty() { "auto".into() } else { req.backend },
        "--export-xml".into(),
    ];
    if !req.voice.trim().is_empty() {
        cmd_args.extend(["--voice".into(), req.voice.trim().into()]);
    }
    if !req.media_dir.trim().is_empty() {
        cmd_args.extend(["--media-dir".into(), req.media_dir.trim().into()]);
    }
    if !req.style_dna.trim().is_empty() {
        cmd_args.extend(["--style-dna".into(), req.style_dna.trim().into()]);
    }
    if req.auto_hunt {
        cmd_args.push("--auto-hunt".into());
    }
    let out = std::process::Command::new(exe).args(&cmd_args).output()?;
    if !out.status.success() {
        anyhow::bail!(
            "produce failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(json!({
        "ok": true,
        "project_dir": req.project_dir,
        "stdout": String::from_utf8_lossy(&out.stdout).to_string()
    }))
}

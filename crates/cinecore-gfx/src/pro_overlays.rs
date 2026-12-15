use serde_json::Value;

#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub name: &'static str,
    pub surface_bg: &'static str,
    pub surface_border: &'static str,
    pub text_primary: &'static str,
    pub text_muted: &'static str,
    pub accent: &'static str,
    pub accent_alt: &'static str,
    pub danger: &'static str,
    pub highlight_fill: &'static str,
    pub highlight_text: &'static str,
    pub font_display: &'static str,
    pub font_body: &'static str,
    pub font_mono: &'static str,
    pub glow: &'static str,
    pub shadow: &'static str,
}

pub fn resolve_theme_name(data: &Value, plugin_hint: Option<&str>) -> &'static str {
    let raw = data["theme"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let candidate = if !raw.is_empty() && raw != "auto" {
        raw.as_str()
    } else if let Some(hint) = plugin_hint {
        let h = hint.trim().to_ascii_lowercase();
        if h.contains("investigative") || h.contains("archive") || h.contains("paper") || h.contains("news") {
            "paper_archive"
        } else if h.contains("recap") || h.contains("drama") || h.contains("shorts") || h.contains("energy") {
            "high_energy"
        } else {
            "editorial_dark"
        }
    } else {
        "editorial_dark"
    };
    match candidate {
        "paper_archive" | "paper" | "archive" | "investigative" => "paper_archive",
        "high_energy" | "energy" | "shorts" | "recap" | "punch" => "high_energy",
        _ => "editorial_dark",
    }
}

pub fn theme_tokens(theme_name: &str) -> ThemeTokens {
    match theme_name {
        "paper_archive" => ThemeTokens {
            name: "paper_archive",
            surface_bg: "rgba(244, 237, 225, 0.96)",
            surface_border: "rgba(24, 24, 27, 0.24)",
            text_primary: "#18181b",
            text_muted: "#52525b",
            accent: "#b45309",
            accent_alt: "#facc15",
            danger: "#dc2626",
            highlight_fill: "rgba(250, 204, 21, 0.85)",
            highlight_text: "#18181b",
            font_display: "'Cambria', 'Times New Roman', 'Segoe UI', serif",
            font_body: "'Segoe UI', 'Helvetica Neue', Arial, sans-serif",
            font_mono: "'Consolas', 'Courier New', monospace",
            glow: "0 10px 28px rgba(0,0,0,0.28)",
            shadow: "0 22px 54px rgba(0,0,0,0.42)",
        },
        "high_energy" => ThemeTokens {
            name: "high_energy",
            surface_bg: "rgba(9, 9, 11, 0.92)",
            surface_border: "rgba(250, 204, 21, 0.65)",
            text_primary: "#ffffff",
            text_muted: "#d4d4d8",
            accent: "#facc15",
            accent_alt: "#a3e635",
            danger: "#ef4444",
            highlight_fill: "#facc15",
            highlight_text: "#09090b",
            font_display: "'Segoe UI Black', 'Impact', 'Arial Black', sans-serif",
            font_body: "'Segoe UI', 'Inter', Arial, sans-serif",
            font_mono: "'Consolas', monospace",
            glow: "0 0 26px rgba(250, 204, 21, 0.55)",
            shadow: "0 18px 46px rgba(0,0,0,0.68)",
        },
        _ => ThemeTokens {
            name: "editorial_dark",
            surface_bg: "rgba(11, 17, 32, 0.90)",
            surface_border: "rgba(56, 189, 248, 0.42)",
            text_primary: "#f8fafc",
            text_muted: "#94a3b8",
            accent: "#38bdf8",
            accent_alt: "#f59e0b",
            danger: "#ef4444",
            highlight_fill: "rgba(56, 189, 248, 0.30)",
            highlight_text: "#f8fafc",
            font_display: "'Segoe UI', 'Inter', Arial, sans-serif",
            font_body: "'Segoe UI', 'Inter', Arial, sans-serif",
            font_mono: "'Consolas', 'Cascadia Code', monospace",
            glow: "0 0 24px rgba(56, 189, 248, 0.45)",
            shadow: "0 22px 56px rgba(2, 6, 23, 0.65)",
        },
    }
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn is_vertical_aspect(data: &Value) -> bool {
    let a = data["aspect"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    a == "9:16" || a == "vertical" || a == "shorts" || a == "portrait"
}

/// 1. `kinetic_caption`: Word-synced dynamic captions (4 styles: pop_highlight, karaoke_glow, impact_slam, typewriter_redacted).
pub fn build_kinetic_caption_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, None);
    let t = theme_tokens(theme_name);
    let vertical = is_vertical_aspect(data);
    let style = data["style"]
        .as_str()
        .unwrap_or(if theme_name == "high_energy" {
            "pop_highlight"
        } else if theme_name == "paper_archive" {
            "typewriter_redacted"
        } else {
            "karaoke_glow"
        })
        .trim()
        .to_ascii_lowercase();
    let text = data["text"]
        .as_str()
        .or_else(|| data["narration"].as_str())
        .unwrap_or("ĐÂY LÀ PHỤ ĐỀ ĐỘNG CHUẨN EDITOR CHUYÊN NGHIỆP");
    let words_inline = data["words"].clone();
    let pos_override = data["position"].as_str().unwrap_or("auto");

    let text_json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let words_json = serde_json::to_string(&words_inline).unwrap_or_else(|_| "null".into());
    let style_json = serde_json::to_string(&style).unwrap_or_else(|_| "\"pop_highlight\"".into());
    let accent = data["accent"].as_str().unwrap_or(t.accent);
    let accent_alt = data["accent_alt"].as_str().unwrap_or(t.accent_alt);
    let vertical_js = if vertical { "true" } else { "false" };

    let pos_css = match pos_override {
        "center" => "top: 50%; transform: translateY(-50%);",
        "top" => "top: 14%;",
        _ => {
            if vertical {
                "bottom: 24%;"
            } else {
                "bottom: 7.5%;"
            }
        }
    };

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  font-family: {font_disp};
  -webkit-font-smoothing: antialiased;
}}
.stage {{
  position: fixed; left: 0; right: 0; {pos_css}
  display: flex; justify-content: center; align-items: center;
  padding: 0 7vw;
}}
@media (max-aspect-ratio: 1/1) {{
  .stage {{ padding: 0 11vw 0 7vw; bottom: 24%; top: auto; transform: none; }}
}}
.cap-wrap {{
  display: inline-flex; flex-wrap: wrap; justify-content: center; align-items: baseline;
  gap: 12px 16px;
  max-width: 92%;
  padding: 18px 30px;
  border-radius: 18px;
  line-height: 1.38;
  text-align: center;
}}
.cap-wrap.style-pop_highlight {{
  background: rgba(9, 13, 24, 0.56);
  backdrop-filter: blur(8px);
  border: 1px solid rgba(255,255,255,0.14);
  box-shadow: {shadow};
}}
.cap-wrap.style-karaoke_glow {{
  background: {surface_bg};
  border: 1.5px solid {surface_border};
  box-shadow: {shadow};
}}
.cap-wrap.style-impact_slam {{
  background: transparent;
  padding: 12px 18px;
}}
.cap-wrap.style-typewriter_redacted {{
  background: {surface_bg};
  border: 2px solid {surface_border};
  border-radius: 8px;
  font-family: {font_mono};
  box-shadow: {shadow};
}}
.w {{
  display: inline-block;
  font-size: clamp(36px, 4.1vw, 66px);
  font-weight: 900;
  color: {text_primary};
  padding: 4px 10px;
  border-radius: 10px;
  transform-origin: center bottom;
  text-shadow: 0 4px 14px rgba(0,0,0,0.85), -2px -2px 0 rgba(0,0,0,0.75), 2px 2px 0 rgba(0,0,0,0.75);
}}
@media (max-aspect-ratio: 1/1) {{
  .w {{ font-size: clamp(44px, 6.0vw, 70px); }}
}}
.style-typewriter_redacted .w {{
  font-size: clamp(30px, 3.2vw, 52px);
  font-weight: 800;
  text-shadow: none;
  border-radius: 4px;
}}
.w.future {{ opacity: 0.42; }}
.w.spoken {{ opacity: 0.96; color: {text_primary}; }}
.w.active-pop {{
  opacity: 1;
  background: {accent};
  color: #09090b;
  text-shadow: none;
  box-shadow: {glow};
}}
.w.active-glow {{
  opacity: 1;
  color: {accent};
  text-shadow: 0 0 22px {accent}, 0 4px 14px rgba(0,0,0,0.9);
}}
.w.active-slam {{
  opacity: 1;
  color: {accent};
  font-size: clamp(54px, 6.0vw, 92px);
  letter-spacing: 1px;
  text-transform: uppercase;
  text-shadow: 0 8px 26px rgba(0,0,0,0.92), -3px -3px 0 #09090b, 3px -3px 0 #09090b, -3px 3px 0 #09090b, 3px 3px 0 #09090b;
}}
.w.redacted {{
  background: #09090b;
  color: transparent;
  opacity: 0.92;
  user-select: none;
}}
.w.revealed {{
  background: {highlight_fill};
  color: {highlight_text};
  opacity: 1;
}}
.cursor {{
  display: inline-block; width: 10px; height: 0.95em;
  background: {accent_alt}; margin-left: 4px; vertical-align: middle;
}}
</style></head>
<body>
<div class="stage"><div id="cap" class="cap-wrap"></div></div>
<script>
const RAW_TEXT = {text_json};
const INLINE_WORDS = {words_json};
const STYLE = {style_json};
const FORCE_VERT = {vertical_js};

function buildWordTimings(wordEvents) {{
  const src = (Array.isArray(wordEvents) && wordEvents.length) ? wordEvents
            : (Array.isArray(INLINE_WORDS) && INLINE_WORDS.length) ? INLINE_WORDS
            : null;
  if (src) {{
    const minS = Math.min(...src.map(x => Number(x.start_ms || 0)));
    const maxE = Math.max(...src.map(x => Number(x.end_ms || (x.start_ms || 0) + 250)));
    const span = Math.max(400, maxE - minS);
    return src.map(x => {{
      const s = Number(x.start_ms || 0);
      const e = Math.max(s + 120, Number(x.end_ms || s + 250));
      return {{
        word: String(x.word || x.w || ''),
        p0: (s - minS) / span,
        p1: (e - minS) / span,
      }};
    }}).filter(x => x.word.trim().length > 0);
  }}
  const parts = String(RAW_TEXT || '').trim().split(/\s+/).filter(Boolean);
  const n = Math.max(1, parts.length);
  return parts.map((w, i) => ({{ word: w, p0: i / n, p1: (i + 1) / n }}));
}}

window.renderFrame = function(tSec, p, idx, totalFrames, wordEvents) {{
  const isVert = FORCE_VERT || (window.innerHeight > window.innerWidth);
  const words = buildWordTimings(wordEvents);
  const cap = document.getElementById('cap');
  cap.className = 'cap-wrap style-' + STYLE;
  if (!words.length) {{ cap.innerHTML = ''; return; }}

  const chunkSize = STYLE === 'impact_slam' ? (isVert ? 2 : 3) : (isVert ? 4 : 7);
  let activeIdx = words.findIndex(w => p >= w.p0 && p < w.p1);
  if (activeIdx < 0) activeIdx = p >= 0.99 ? words.length - 1 : 0;

  const pageIdx = Math.floor(activeIdx / chunkSize);
  const pageStart = pageIdx * chunkSize;
  const pageWords = words.slice(pageStart, pageStart + chunkSize);

  const inAlpha = Math.min(1, p / 0.08);
  const outAlpha = p > 0.94 ? Math.max(0, (1 - p) / 0.06) : 1;
  cap.style.opacity = String(inAlpha * outAlpha);

  cap.innerHTML = '';
  pageWords.forEach((wObj, localI) => {{
    const gIdx = pageStart + localI;
    const span = document.createElement('span');
    span.className = 'w';
    span.textContent = wObj.word;

    const wSpan = Math.max(0.01, wObj.p1 - wObj.p0);
    const wp = Math.max(0, Math.min(1, (p - wObj.p0) / wSpan));
    const spring = 1 + 0.16 * Math.sin(Math.min(1, wp * 2.2) * Math.PI);

    if (STYLE === 'impact_slam') {{
      if (gIdx === activeIdx) {{
        span.classList.add('active-slam');
        const slamS = 1.28 - 0.28 * Math.min(1, wp * 3.5);
        span.style.transform = `scale(${{slamS.toFixed(3)}})`;
      }} else if (gIdx < activeIdx) {{
        span.classList.add('spoken');
      }} else {{
        span.classList.add('future');
      }}
    }} else if (STYLE === 'typewriter_redacted') {{
      if (gIdx < activeIdx) {{
        span.classList.add('spoken');
      }} else if (gIdx === activeIdx) {{
        span.classList.add('revealed');
      }} else {{
        span.classList.add('redacted');
      }}
    }} else if (STYLE === 'karaoke_glow') {{
      if (gIdx < activeIdx) {{
        span.classList.add('spoken');
      }} else if (gIdx === activeIdx) {{
        span.classList.add('active-glow');
        span.style.transform = `scale(${{Math.min(1.12, spring).toFixed(3)}})`;
      }} else {{
        span.classList.add('future');
      }}
    }} else {{
      if (gIdx === activeIdx) {{
        span.classList.add('active-pop');
        span.style.transform = `scale(${{spring.toFixed(3)}}) translateY(-3px)`;
      }} else if (gIdx < activeIdx) {{
        span.classList.add('spoken');
      }} else {{
        span.classList.add('future');
      }}
    }}
    cap.appendChild(span);
  }});
  if (STYLE === 'typewriter_redacted') {{
    const cur = document.createElement('span');
    cur.className = 'cursor';
    cur.style.opacity = (Math.floor(p * 16) % 2 === 0) ? '1' : '0.15';
    cap.appendChild(cur);
  }}
}};
window.renderFrame(0, 0.5, 0, 1, []);
</script></body></html>"##,
        bg_css = bg_css,
        font_disp = t.font_display,
        font_mono = t.font_mono,
        pos_css = pos_css,
        shadow = t.shadow,
        surface_bg = t.surface_bg,
        surface_border = t.surface_border,
        text_primary = t.text_primary,
        accent = accent,
        accent_alt = accent_alt,
        glow = t.glow,
        highlight_fill = t.highlight_fill,
        highlight_text = t.highlight_text,
        text_json = text_json,
        words_json = words_json,
        style_json = style_json,
        vertical_js = vertical_js,
    )
}

/// 2. `lower_third_pro`: Animated editorial lower-third replacing plain CapCut static T2 text.
pub fn build_lower_third_pro_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, None);
    let t = theme_tokens(theme_name);
    let vertical = is_vertical_aspect(data);
    let title = escape_html(
        data["title"]
            .as_str()
            .or_else(|| data["label"].as_str())
            .unwrap_or("HỒ SƠ ĐIỀU TRA"),
    );
    let subtitle = escape_html(data["subtitle"].as_str().unwrap_or("Nguồn kiểm chứng • CineCore"));
    let badge = escape_html(data["badge"].as_str().unwrap_or("LIVE BRIEF"));
    let accent = data["accent"].as_str().unwrap_or(t.accent);
    let pos = data["position"].as_str().unwrap_or(if vertical { "top_left" } else { "bottom_left" });

    let pos_css = match pos {
        "top_left" => "top: 13%; left: 6%;",
        "bottom_center" => if vertical { "bottom: 34%; left: 50%; transform: translateX(-50%);" } else { "bottom: 10%; left: 50%; transform: translateX(-50%);" },
        _ => if vertical { "bottom: 34%; left: 6%;" } else { "bottom: 10%; left: 5.5%;" },
    };

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  font-family: {font_body};
  -webkit-font-smoothing: antialiased;
}}
.l3-anchor {{
  position: fixed; {pos_css}
  max-width: 82vw;
}}
.l3-card {{
  display: flex; align-items: stretch;
  border-radius: 14px;
  overflow: hidden;
  background: {surface_bg};
  border: 1.5px solid {surface_border};
  box-shadow: {shadow};
  backdrop-filter: blur(12px);
}}
.l3-bar {{
  width: 10px;
  background: linear-gradient(180deg, {accent}, {accent_alt});
  flex-shrink: 0;
}}
.l3-body {{
  padding: 18px 28px 18px 22px;
  display: flex; flex-direction: column; gap: 6px;
}}
.l3-badge {{
  display: inline-block; align-self: flex-start;
  font-family: {font_mono};
  font-size: 15px; font-weight: 800; letter-spacing: 2.2px;
  text-transform: uppercase;
  color: {accent};
}}
.l3-title {{
  font-family: {font_disp};
  font-size: clamp(28px, 2.5vw, 42px);
  font-weight: 900;
  color: {text_primary};
  line-height: 1.24;
}}
.l3-sub {{
  font-size: clamp(17px, 1.4vw, 23px);
  font-weight: 600;
  color: {text_muted};
  line-height: 1.3;
}}
@media (max-aspect-ratio: 1/1) {{
  .l3-title {{ font-size: clamp(32px, 4.4vw, 46px); }}
  .l3-sub {{ font-size: clamp(20px, 2.8vw, 28px); }}
}}
</style></head>
<body>
<div class="l3-anchor" id="anchor">
  <div class="l3-card" id="card">
    <div class="l3-bar" id="bar"></div>
    <div class="l3-body" id="body">
      <div class="l3-badge">{badge}</div>
      <div class="l3-title">{title}</div>
      <div class="l3-sub">{subtitle}</div>
    </div>
  </div>
</div>
<script>
const easeOutCubic = x => 1 - Math.pow(1 - Math.max(0, Math.min(1, x)), 3);
window.renderFrame = function(tSec, p) {{
  const enter = easeOutCubic(p / 0.16);
  const exit = p > 0.84 ? easeOutCubic((1 - p) / 0.16) : 1;
  const vis = enter * exit;
  const card = document.getElementById('card');
  const body = document.getElementById('body');
  card.style.opacity = String(vis.toFixed(4));
  const slideX = (1 - enter) * -52 + (1 - exit) * -36;
  card.style.transform = `translateX(${{slideX.toFixed(1)}}px)`;
  const clipRight = ((1 - vis) * 100).toFixed(2);
  body.style.clipPath = `inset(0 ${{clipRight}}% 0 0)`;
}};
window.renderFrame(0, 0.5);
</script></body></html>"##,
        bg_css = bg_css,
        font_body = t.font_body,
        font_disp = t.font_display,
        font_mono = t.font_mono,
        pos_css = pos_css,
        surface_bg = t.surface_bg,
        surface_border = t.surface_border,
        shadow = t.shadow,
        accent = accent,
        accent_alt = t.accent_alt,
        text_primary = t.text_primary,
        text_muted = t.text_muted,
        badge = badge,
        title = title,
        subtitle = subtitle,
    )
}

/// 3. `svg_annotator`: Smooth animated vector draw-on shapes (circle, arrow, underline, box, bracket) over footage.
pub fn build_svg_annotator_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, None);
    let t = theme_tokens(theme_name);
    let vertical = is_vertical_aspect(data);
    let default_shapes = serde_json::json!([
        { "kind": "circle", "x": 0.42, "y": 0.36, "w": 0.22, "h": 0.24, "label": "ĐIỂM BẤT THƯỜNG", "color": t.danger, "start_p": 0.08 },
        { "kind": "arrow", "x1": 0.24, "y1": 0.22, "x2": 0.41, "y2": 0.35, "color": t.accent, "start_p": 0.22 }
    ]);
    let shapes = data["shapes"].as_array().unwrap_or_else(|| default_shapes.as_array().unwrap());
    let shapes_json = serde_json::to_string(shapes).unwrap_or_else(|_| "[]".into());
    let def_accent = data["accent"].as_str().unwrap_or(t.danger);
    let vertical_js = if vertical { "true" } else { "false" };

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  font-family: {font_body};
}}
svg#canvas {{
  position: fixed; inset: 0; width: 100vw; height: 100vh;
}}
.tag-pill {{
  position: fixed;
  padding: 10px 18px;
  border-radius: 10px;
  background: {surface_bg};
  border: 2px solid {def_accent};
  color: {text_primary};
  font-family: {font_mono};
  font-size: 22px; font-weight: 800; letter-spacing: 1px;
  box-shadow: {shadow};
  white-space: nowrap;
  opacity: 0;
}}
</style></head>
<body>
<svg id="canvas" viewBox="0 0 1920 1080" preserveAspectRatio="none"></svg>
<div id="labels"></div>
<script>
const SHAPES = {shapes_json};
const DEF_COLOR = "{def_accent}";
const FORCE_VERT = {vertical_js};
const NS = 'http://www.w3.org/2000/svg';

function mkEl(tag, attrs) {{
  const el = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}}

let items = [];
let built = false;
function buildScene() {{
  const isVert = FORCE_VERT || (window.innerHeight > window.innerWidth);
  const W = isVert ? 1080 : 1920;
  const H = isVert ? 1920 : 1080;
  const svg = document.getElementById('canvas');
  svg.setAttribute('viewBox', `0 0 ${{W}} ${{H}}`);
  svg.innerHTML = '';
  const lwrap = document.getElementById('labels');
  lwrap.innerHTML = '';
  items = [];

  const defs = mkEl('defs', {{}});
  const filt = mkEl('filter', {{ id: 'softGlow', x: '-20%', y: '-20%', width: '140%', height: '140%' }});
  filt.appendChild(mkEl('feDropShadow', {{ dx: 0, dy: 4, stdDeviation: 6, 'flood-color': '#000', 'flood-opacity': '0.55' }}));
  defs.appendChild(filt);
  svg.appendChild(defs);

  SHAPES.forEach((s, idx) => {{
    const kind = String(s.kind || 'circle').toLowerCase();
    const col = String(s.color || DEF_COLOR);
    const sw = Number(s.stroke_width || (isVert ? 9 : 8));
    const startP = Number(s.start_p ?? (0.06 + idx * 0.14));
    const durP = Number(s.dur_p ?? 0.28);
    let d = '';
    let lx = 0, ly = 0;

    if (kind === 'circle') {{
      const cx = Number(s.x ?? 0.5) * W;
      const cy = Number(s.y ?? 0.5) * H;
      const rx = Number(s.w ?? 0.22) * W * 0.5;
      const ry = Number(s.h ?? 0.22) * H * 0.5;
      d = `M ${{cx - rx}} ${{cy}} C ${{cx - rx}} ${{cy - ry * 1.08}}, ${{cx + rx * 1.04}} ${{cy - ry * 1.02}}, ${{cx + rx}} ${{cy + ry * 0.04}} C ${{cx + rx * 0.96}} ${{cy + ry * 1.06}}, ${{cx - rx * 1.04}} ${{cy + ry * 0.98}}, ${{cx - rx * 0.94}} ${{cy - ry * 0.12}}`;
      lx = cx + rx * 0.65;
      ly = Math.max(48, cy - ry - 48);
    }} else if (kind === 'arrow') {{
      const x1 = Number(s.x1 ?? 0.22) * W, y1 = Number(s.y1 ?? 0.24) * H;
      const x2 = Number(s.x2 ?? 0.48) * W, y2 = Number(s.y2 ?? 0.44) * H;
      const mx = (x1 + x2) * 0.5 + (y1 - y2) * 0.14;
      const my = (y1 + y2) * 0.5 + (x2 - x1) * 0.10;
      const ang = Math.atan2(y2 - my, x2 - mx);
      const hl = isVert ? 34 : 30;
      const ax1 = x2 - hl * Math.cos(ang - 0.52), ay1 = y2 - hl * Math.sin(ang - 0.52);
      const ax2 = x2 - hl * Math.cos(ang + 0.52), ay2 = y2 - hl * Math.sin(ang + 0.52);
      d = `M ${{x1}} ${{y1}} Q ${{mx}} ${{my}} ${{x2}} ${{y2}} M ${{ax1}} ${{ay1}} L ${{x2}} ${{y2}} L ${{ax2}} ${{ay2}}`;
      lx = x1; ly = Math.max(44, y1 - 54);
    }} else if (kind === 'underline') {{
      const x = Number(s.x ?? 0.25) * W, y = Number(s.y ?? 0.62) * H, w = Number(s.w ?? 0.5) * W;
      d = `M ${{x}} ${{y}} Q ${{x + w * 0.5}} ${{y - 10}} ${{x + w}} ${{y + 3}}`;
      lx = x; ly = y + 18;
    }} else if (kind === 'bracket') {{
      const x = Number(s.x ?? 0.3) * W, y = Number(s.y ?? 0.25) * H;
      const w = Number(s.w ?? 0.4) * W, h = Number(s.h ?? 0.4) * H;
      const L = Math.min(w, h) * 0.22;
      d = `M ${{x}} ${{y+L}} L ${{x}} ${{y}} L ${{x+L}} ${{y}} M ${{x+w-L}} ${{y}} L ${{x+w}} ${{y}} L ${{x+w}} ${{y+L}} M ${{x}} ${{y+h-L}} L ${{x}} ${{y+h}} L ${{x+L}} ${{y+h}} M ${{x+w-L}} ${{y+h}} L ${{x+w}} ${{y+h}} L ${{x+w}} ${{y+h-L}}`;
      lx = x; ly = Math.max(44, y - 52);
    }} else {{
      const x = Number(s.x ?? 0.3) * W, y = Number(s.y ?? 0.25) * H;
      const w = Number(s.w ?? 0.4) * W, h = Number(s.h ?? 0.38) * H;
      d = `M ${{x}} ${{y}} L ${{x+w}} ${{y}} L ${{x+w}} ${{y+h}} L ${{x}} ${{y+h}} Z`;
      lx = x; ly = Math.max(44, y - 54);
    }}

    const path = mkEl('path', {{
      d, fill: 'none', stroke: col, 'stroke-width': sw,
      'stroke-linecap': 'round', 'stroke-linejoin': 'round',
      filter: 'url(#softGlow)'
    }});
    svg.appendChild(path);
    const len = path.getTotalLength ? Math.max(10, path.getTotalLength()) : 1200;
    path.setAttribute('stroke-dasharray', String(len));
    path.setAttribute('stroke-dashoffset', String(len));

    let tagEl = null;
    if (s.label) {{
      tagEl = document.createElement('div');
      tagEl.className = 'tag-pill';
      tagEl.textContent = String(s.label);
      tagEl.style.borderColor = col;
      tagEl.style.left = `${{Math.min(W - 340, Math.max(36, lx)).toFixed(0)}}px`;
      tagEl.style.top = `${{Math.min(H - 120, Math.max(48, ly)).toFixed(0)}}px`;
      lwrap.appendChild(tagEl);
    }}
    items.push({{ path, len, startP, durP, trigger: String(s.trigger_word || '').toLowerCase(), tagEl }});
  }});
  built = true;
}}

window.renderFrame = function(tSec, p, idx, totalFrames, wordEvents) {{
  if (!built) buildScene();
  const exitAlpha = p > 0.90 ? Math.max(0, (1 - p) / 0.10) : 1;
  items.forEach(it => {{
    let sp = it.startP;
    if (it.trigger && Array.isArray(wordEvents) && wordEvents.length) {{
      const hit = wordEvents.find(w => String(w.word || '').toLowerCase().includes(it.trigger));
      if (hit) {{
        const maxE = Math.max(...wordEvents.map(w => Number(w.end_ms || 1000)));
        const minS = Math.min(...wordEvents.map(w => Number(w.start_ms || 0)));
        sp = Math.max(0.02, (Number(hit.start_ms || 0) - minS) / Math.max(400, maxE - minS));
      }}
    }}
    const prog = Math.max(0, Math.min(1, (p - sp) / Math.max(0.05, it.durP)));
    const eased = 1 - Math.pow(1 - prog, 3);
    it.path.setAttribute('stroke-dashoffset', String((it.len * (1 - eased)).toFixed(2)));
    it.path.style.opacity = String(exitAlpha);
    if (it.tagEl) {{
      const lp = Math.max(0, Math.min(1, (prog - 0.35) / 0.45));
      it.tagEl.style.opacity = String((lp * exitAlpha).toFixed(3));
      it.tagEl.style.transform = `translateY(${{((1 - lp) * 14).toFixed(1)}}px)`;
    }}
  }});
}};
window.renderFrame(0, 0.6, 0, 1, []);
</script></body></html>"##,
        bg_css = bg_css,
        font_body = t.font_body,
        font_mono = t.font_mono,
        surface_bg = t.surface_bg,
        def_accent = def_accent,
        text_primary = t.text_primary,
        shadow = t.shadow,
        shapes_json = shapes_json,
        vertical_js = vertical_js,
    )
}

/// 4. `highlighter_doc`: Floating editorial document / news clipping with animated highlighter marker sweep + stamp.
pub fn build_highlighter_doc_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, Some("paper_archive"));
    let t = theme_tokens(theme_name);
    let source = escape_html(data["source"].as_str().unwrap_or("HỒ SƠ BÁO CHÍ • ARCHIVE"));
    let date = escape_html(data["date"].as_str().unwrap_or("08 MAR 2014"));
    let headline = escape_html(data["headline"].as_str().unwrap_or("BÁO CÁO ĐIỀU TRA CHÍNH THỨC"));
    let excerpt = data["excerpt"]
        .as_str()
        .or_else(|| data["body"].as_str())
        .unwrap_or("Dữ liệu radar quân sự ghi nhận mục tiêu đổi hướng đột ngột lúc 01:21 và biến mất khỏi màn hình dân sự.");
    let highlight = data["highlight"].as_str().unwrap_or("đổi hướng đột ngột lúc 01:21");
    let stamp = escape_html(data["stamp"].as_str().unwrap_or(""));

    let excerpt_html = if !highlight.trim().is_empty() {
        if let Some(pos) = excerpt.to_lowercase().find(&highlight.to_lowercase()) {
            let end = pos + highlight.len();
            if excerpt.is_char_boundary(pos) && excerpt.is_char_boundary(end) {
                format!(
                    "{}<span class=\"hl-mark\" id=\"hlMark\">{}</span>{}",
                    escape_html(&excerpt[..pos]),
                    escape_html(&excerpt[pos..end]),
                    escape_html(&excerpt[end..])
                )
            } else {
                escape_html(excerpt)
            }
        } else {
            escape_html(excerpt)
        }
    } else {
        escape_html(excerpt)
    };

    let has_stamp = !stamp.is_empty();
    let stamp_html = if !has_stamp {
        String::new()
    } else {
        format!(r#"<div class="doc-stamp" id="stamp">{stamp}</div>"#)
    };
    let extra_pad = if has_stamp { "padding-bottom: 74px;" } else { "" };

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
  font-family: {font_body};
}}
.doc-card {{
  position: relative;
  width: min(86vw, 1080px);
  padding: 44px 52px;
  {extra_pad}
  border-radius: 12px;
  background: {surface_bg};
  border: 2px solid {surface_border};
  box-shadow: {shadow};
  color: {text_primary};
}}
@media (max-aspect-ratio: 1/1) {{
  .doc-card {{ width: 88vw; padding: 36px 34px; {extra_pad} margin-bottom: 10vh; }}
}}
.doc-meta {{
  display: flex; justify-content: space-between; align-items: center;
  border-bottom: 2px solid {surface_border};
  padding-bottom: 14px; margin-bottom: 22px;
  font-family: {font_mono}; font-size: 18px; font-weight: 800;
  letter-spacing: 2px; color: {text_muted}; text-transform: uppercase;
}}
.doc-head {{
  font-family: {font_disp};
  font-size: clamp(32px, 3.1vw, 48px);
  font-weight: 900; line-height: 1.24;
  margin-bottom: 22px;
}}
.doc-body {{
  font-size: clamp(24px, 2.1vw, 34px);
  line-height: 1.56;
  color: {text_primary};
}}
.hl-mark {{
  display: inline;
  padding: 2px 7px;
  border-radius: 5px;
  font-weight: 800;
  color: {highlight_text};
  background-image: linear-gradient(90deg, {highlight_fill}, {highlight_fill});
  background-repeat: no-repeat;
  background-size: 0% 100%;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
}}
.doc-stamp {{
  position: absolute; bottom: 22px; right: 42px;
  padding: 7px 18px; border: 4px solid {danger}; border-radius: 8px;
  color: {danger}; font-family: {font_mono};
  font-size: 22px; font-weight: 900; letter-spacing: 3px;
  transform: rotate(-8deg) scale(1.55);
  opacity: 0;
}}
</style></head>
<body>
<div class="doc-card" id="card">
  <div class="doc-meta"><span>{source}</span><span>{date}</span></div>
  <div class="doc-head">{headline}</div>
  <div class="doc-body">{excerpt_html}</div>
  {stamp_html}
</div>
<script>
const easeOut = x => 1 - Math.pow(1 - Math.max(0, Math.min(1, x)), 3);
window.renderFrame = function(tSec, p) {{
  const enter = easeOut(p / 0.18);
  const exit = p > 0.88 ? easeOut((1 - p) / 0.12) : 1;
  const card = document.getElementById('card');
  const tilt = -1.6 + p * 1.4;
  const yOff = (1 - enter) * 48;
  const sc = 0.94 + 0.06 * enter + p * 0.02;
  card.style.opacity = String((enter * exit).toFixed(4));
  card.style.transform = `translateY(${{yOff.toFixed(1)}}px) rotate(${{tilt.toFixed(2)}}deg) scale(${{sc.toFixed(4)}})`;

  const hlMark = document.getElementById('hlMark');
  if (hlMark) {{
    const hp = easeOut((p - 0.24) / 0.34);
    hlMark.style.backgroundSize = `${{(hp * 100).toFixed(1)}}% 100%`;
  }}
  const st = document.getElementById('stamp');
  if (st) {{
    const sp = easeOut((p - 0.56) / 0.14);
    st.style.opacity = String((sp * 0.92).toFixed(3));
    st.style.transform = `rotate(-8deg) scale(${{(1.55 - 0.55 * sp).toFixed(3)}})`;
  }}
}};
window.renderFrame(0, 0.65);
</script></body></html>"##,
        bg_css = bg_css,
        extra_pad = extra_pad,
        font_body = t.font_body,
        font_disp = t.font_display,
        font_mono = t.font_mono,
        surface_bg = t.surface_bg,
        surface_border = t.surface_border,
        shadow = t.shadow,
        text_primary = t.text_primary,
        text_muted = t.text_muted,
        highlight_fill = t.highlight_fill,
        highlight_text = t.highlight_text,
        danger = t.danger,
        source = source,
        date = date,
        headline = headline,
        excerpt_html = excerpt_html,
        stamp_html = stamp_html,
    )
}

/// 5. `counter_ticker`: Sleek floating numeric HUD counter with delta badge + animated progress bar.
pub fn build_counter_ticker_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, None);
    let t = theme_tokens(theme_name);
    let vertical = is_vertical_aspect(data);
    let label = escape_html(data["label"].as_str().unwrap_or("QUY MÔ TÌM KIẾM"));
    let sublabel = escape_html(data["sublabel"].as_str().unwrap_or("Số liệu cập nhật thực tế"));
    let prefix = escape_html(data["prefix"].as_str().unwrap_or(""));
    let suffix = escape_html(data["suffix"].as_str().unwrap_or(""));
    let delta = escape_html(data["delta"].as_str().unwrap_or(""));
    let from_v = data["from"].as_f64().unwrap_or(0.0);
    let to_v = data["to"].as_f64().or_else(|| data["value"].as_f64()).unwrap_or(120000.0);
    let decimals = data["decimals"].as_u64().unwrap_or(0) as usize;
    let accent = data["accent"].as_str().unwrap_or(t.accent);
    let pos = data["position"].as_str().unwrap_or(if vertical { "top_center" } else { "top_right" });

    let pos_css = match pos {
        "center" => "top: 50%; left: 50%; transform: translate(-50%, -50%);",
        "top_center" => "top: 13%; left: 50%; transform: translateX(-50%);",
        "bottom_right" => if vertical { "bottom: 34%; right: 8%;" } else { "bottom: 10%; right: 5.5%;" },
        _ => "top: 9%; right: 5.5%;",
    };

    let delta_html = if delta.is_empty() {
        String::new()
    } else {
        format!(r#"<span class="delta-pill">{delta}</span>"#)
    };

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  font-family: {font_body};
}}
.hud-card {{
  position: fixed; {pos_css}
  min-width: 420px; max-width: 86vw;
  padding: 28px 34px;
  border-radius: 18px;
  background: {surface_bg};
  border: 1.5px solid {surface_border};
  box-shadow: {shadow};
  backdrop-filter: blur(12px);
}}
.hud-top {{
  display: flex; justify-content: space-between; align-items: center; gap: 16px;
  margin-bottom: 10px;
}}
.hud-lbl {{
  font-family: {font_mono}; font-size: 17px; font-weight: 800;
  letter-spacing: 2px; text-transform: uppercase; color: {text_muted};
}}
.delta-pill {{
  padding: 5px 12px; border-radius: 999px;
  background: {accent}; color: #09090b;
  font-family: {font_mono}; font-size: 16px; font-weight: 900;
}}
.hud-num {{
  font-family: {font_disp};
  font-size: clamp(54px, 5.2vw, 86px);
  font-weight: 900; line-height: 1.12;
  color: {text_primary};
  font-variant-numeric: tabular-nums;
  text-shadow: {glow};
}}
.hud-sub {{
  margin-top: 8px; font-size: 19px; font-weight: 600; color: {text_muted};
}}
.bar-track {{
  margin-top: 18px; height: 10px; width: 100%;
  background: rgba(148,163,184,0.22); border-radius: 999px; overflow: hidden;
}}
.bar-fill {{
  height: 100%; width: 0%;
  background: linear-gradient(90deg, {accent}, {accent_alt});
  border-radius: 999px;
}}
</style></head>
<body>
<div class="hud-card" id="card">
  <div class="hud-top"><span class="hud-lbl">{label}</span>{delta_html}</div>
  <div class="hud-num" id="num">{prefix}{from_v}{suffix}</div>
  <div class="hud-sub">{sublabel}</div>
  <div class="bar-track"><div class="bar-fill" id="bar"></div></div>
</div>
<script>
const FROM_V = {from_v};
const TO_V = {to_v};
const DEC = {decimals};
const PREFIX = "{prefix}";
const SUFFIX = "{suffix}";
const easeOutQuart = x => 1 - Math.pow(1 - Math.max(0, Math.min(1, x)), 4);
function fmt(val) {{
  const fixed = DEC > 0 ? val.toFixed(DEC) : String(Math.round(val));
  const parts = fixed.split('.');
  parts[0] = parts[0].replace(/\B(?=(\d{{3}})+(?!\d))/g, ',');
  return PREFIX + parts.join('.') + SUFFIX;
}}
window.renderFrame = function(tSec, p) {{
  const enter = easeOutQuart(p / 0.16);
  const exit = p > 0.88 ? easeOutQuart((1 - p) / 0.12) : 1;
  const roll = easeOutQuart((p - 0.08) / 0.66);
  const cur = FROM_V + (TO_V - FROM_V) * roll;
  document.getElementById('num').textContent = fmt(cur);
  document.getElementById('bar').style.width = `${{(roll * 100).toFixed(2)}}%`;
  const card = document.getElementById('card');
  card.style.opacity = String((enter * exit).toFixed(4));
}};
window.renderFrame(0, 0.72);
</script></body></html>"##,
        bg_css = bg_css,
        font_body = t.font_body,
        font_disp = t.font_display,
        font_mono = t.font_mono,
        pos_css = pos_css,
        surface_bg = t.surface_bg,
        surface_border = t.surface_border,
        shadow = t.shadow,
        text_primary = t.text_primary,
        text_muted = t.text_muted,
        accent = accent,
        accent_alt = t.accent_alt,
        glow = t.glow,
        label = label,
        delta_html = delta_html,
        prefix = prefix,
        suffix = suffix,
        from_v = from_v,
        to_v = to_v,
        decimals = decimals,
        sublabel = sublabel,
    )
}

/// 6. `chat_social_card`: Sequential chat bubbles (`chat`), social post card (`post`), or mobile alert (`notification`).
pub fn build_chat_social_card_html(data: &Value, bg_css: &str) -> String {
    let theme_name = resolve_theme_name(data, None);
    let t = theme_tokens(theme_name);
    let variant = data["variant"]
        .as_str()
        .unwrap_or("chat")
        .trim()
        .to_ascii_lowercase();
    let accent = data["accent"].as_str().unwrap_or(t.accent);

    if variant == "notification" {
        let app = escape_html(data["app"].as_str().unwrap_or("BREAKING ALERT"));
        let title = escape_html(data["title"].as_str().unwrap_or("Tín hiệu khẩn cấp"));
        let body = escape_html(
            data["body"]
                .as_str()
                .or_else(|| data["text"].as_str())
                .unwrap_or("Radar vừa mất liên lạc hoàn toàn với mục tiêu."),
        );
        let time = escape_html(data["time"].as_str().unwrap_or("bây giờ"));
        return format!(
            r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{ width: 100vw; height: 100vh; overflow: hidden; {bg_css} font-family: {font_body}; }}
.notif {{
  position: fixed; top: 12%; left: 50%; transform: translateX(-50%);
  width: min(88vw, 760px);
  padding: 22px 28px; border-radius: 24px;
  background: {surface_bg}; border: 1.5px solid {surface_border};
  box-shadow: {shadow}; backdrop-filter: blur(18px);
  display: flex; align-items: center; gap: 20px;
}}
.ico {{
  width: 60px; height: 60px; border-radius: 16px; flex-shrink: 0;
  background: linear-gradient(135deg, {accent}, {accent_alt});
  display: flex; align-items: center; justify-content: center;
  font-size: 30px; font-weight: 900; color: #09090b;
}}
.nf-body {{ flex: 1; }}
.nf-top {{ display: flex; justify-content: space-between; font-size: 16px; font-weight: 800; color: {accent}; letter-spacing: 1px; text-transform: uppercase; }}
.nf-title {{ font-size: 26px; font-weight: 900; color: {text_primary}; margin-top: 4px; line-height: 1.25; }}
.nf-text {{ font-size: 21px; color: {text_muted}; margin-top: 4px; line-height: 1.35; }}
</style></head>
<body>
<div class="notif" id="nf">
  <div class="ico">!</div>
  <div class="nf-body">
    <div class="nf-top"><span>{app}</span><span>{time}</span></div>
    <div class="nf-title">{title}</div>
    <div class="nf-text">{body}</div>
  </div>
</div>
<script>
const easeOutBack = x => {{ const c = 1.70158; const t = Math.max(0, Math.min(1, x)) - 1; return 1 + (c + 1) * t * t * t + c * t * t; }};
window.renderFrame = function(tSec, p) {{
  const enter = easeOutBack(p / 0.18);
  const exit = p > 0.86 ? Math.max(0, (1 - p) / 0.14) : 1;
  const nf = document.getElementById('nf');
  nf.style.opacity = String(Math.min(1, enter * exit).toFixed(4));
  nf.style.transform = `translate(-50%, ${{-80 * (1 - enter)}}px)`;
}};
window.renderFrame(0, 0.5);
</script></body></html>"##,
            bg_css = bg_css,
            font_body = t.font_body,
            surface_bg = t.surface_bg,
            surface_border = t.surface_border,
            shadow = t.shadow,
            accent = accent,
            accent_alt = t.accent_alt,
            text_primary = t.text_primary,
            text_muted = t.text_muted,
            app = app,
            time = time,
            title = title,
            body = body,
        );
    }

    if variant == "post" {
        let author = escape_html(data["author"].as_str().unwrap_or("Aviation Desk"));
        let handle = escape_html(data["handle"].as_str().unwrap_or("@aviation_archive"));
        let body = escape_html(
            data["body"]
                .as_str()
                .or_else(|| data["text"].as_str())
                .unwrap_or("Mọi tín hiệu liên lạc đã ngắt hoàn toàn đúng thời điểm bàn giao vùng thông báo bay."),
        );
        let time = escape_html(data["time"].as_str().unwrap_or("01:21 AM • 08 Mar 2014"));
        let likes = escape_html(data["likes"].as_str().unwrap_or("128.4K"));
        let shares = escape_html(data["shares"].as_str().unwrap_or("42.1K"));
        let initials: String = author
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect();
        return format!(
            r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{ width: 100vw; height: 100vh; overflow: hidden; {bg_css} display: flex; align-items: center; justify-content: center; font-family: {font_body}; }}
.post {{
  width: min(86vw, 820px); padding: 34px 38px; border-radius: 22px;
  background: {surface_bg}; border: 1.5px solid {surface_border};
  box-shadow: {shadow}; backdrop-filter: blur(14px);
}}
.p-head {{ display: flex; align-items: center; gap: 16px; margin-bottom: 18px; }}
.av {{
  width: 62px; height: 62px; border-radius: 50%;
  background: linear-gradient(135deg, {accent}, {accent_alt});
  color: #09090b; font-weight: 900; font-size: 24px;
  display: flex; align-items: center; justify-content: center;
}}
.p-name {{ font-size: 26px; font-weight: 900; color: {text_primary}; }}
.p-handle {{ font-size: 18px; color: {text_muted}; }}
.p-body {{ font-size: clamp(24px, 2.3vw, 34px); line-height: 1.46; color: {text_primary}; margin-bottom: 20px; }}
.p-foot {{ display: flex; justify-content: space-between; border-top: 1px solid {surface_border}; padding-top: 14px; font-family: {font_mono}; font-size: 17px; color: {text_muted}; }}
</style></head>
<body>
<div class="post" id="post">
  <div class="p-head">
    <div class="av">{initials}</div>
    <div><div class="p-name">{author}</div><div class="p-handle">{handle}</div></div>
  </div>
  <div class="p-body">{body}</div>
  <div class="p-foot"><span>{time}</span><span>♥ {likes} &nbsp;•&nbsp; ↻ {shares}</span></div>
</div>
<script>
const easeOut = x => 1 - Math.pow(1 - Math.max(0, Math.min(1, x)), 3);
window.renderFrame = function(tSec, p) {{
  const enter = easeOut(p / 0.18);
  const exit = p > 0.88 ? easeOut((1 - p) / 0.12) : 1;
  const el = document.getElementById('post');
  el.style.opacity = String((enter * exit).toFixed(4));
  el.style.transform = `translateY(${{((1 - enter) * 36).toFixed(1)}}px) scale(${{(0.94 + 0.06 * enter).toFixed(4)}})`;
}};
window.renderFrame(0, 0.5);
</script></body></html>"##,
            bg_css = bg_css,
            font_body = t.font_body,
            font_mono = t.font_mono,
            surface_bg = t.surface_bg,
            surface_border = t.surface_border,
            shadow = t.shadow,
            accent = accent,
            accent_alt = t.accent_alt,
            text_primary = t.text_primary,
            text_muted = t.text_muted,
            initials = initials,
            author = author,
            handle = handle,
            body = body,
            time = time,
            likes = likes,
            shares = shares,
        );
    }

    let default_msgs = serde_json::json!([
        { "sender": "ATC Kuala Lumpur", "text": "Malaysian Three Seven Zero, contact Ho Chi Minh 120.9.", "side": "left", "time": "01:19" },
        { "sender": "MH370 Cockpit", "text": "Good night, Malaysian Three Seven Zero.", "side": "right", "time": "01:19" },
        { "sender": "System", "text": "Transponder signal lost.", "side": "left", "time": "01:21" }
    ]);
    let msgs = data["messages"].as_array().unwrap_or_else(|| default_msgs.as_array().unwrap());
    let mut bubbles_html = String::new();
    for (i, m) in msgs.iter().enumerate() {
        let side = m["side"].as_str().unwrap_or(if i % 2 == 1 { "right" } else { "left" });
        let sender = escape_html(m["sender"].as_str().unwrap_or(""));
        let txt = escape_html(m["text"].as_str().unwrap_or(""));
        let tm = escape_html(m["time"].as_str().unwrap_or(""));
        let cls = if side == "right" { "bub right" } else { "bub left" };
        bubbles_html.push_str(&format!(
            r#"<div class="{cls}" id="b{i}"><div class="b-meta"><span>{sender}</span><span>{tm}</span></div><div class="b-txt">{txt}</div></div>"#
        ));
    }
    let count = msgs.len().max(1);

    format!(
        r##"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{
  width: 100vw; height: 100vh; overflow: hidden;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
  font-family: {font_body};
}}
.chat-wrap {{
  width: min(86vw, 860px);
  display: flex; flex-direction: column; gap: 18px;
  padding: 20px;
}}
@media (max-aspect-ratio: 1/1) {{
  .chat-wrap {{ width: 92vw; padding: 20px 11vw 20px 5vw; margin-bottom: 12vh; }}
}}
.bub {{
  max-width: 82%;
  padding: 20px 26px;
  border-radius: 22px;
  box-shadow: {shadow};
  backdrop-filter: blur(12px);
  opacity: 0;
}}
.bub.left {{
  align-self: flex-start;
  background: {surface_bg};
  border: 1.5px solid {surface_border};
  border-bottom-left-radius: 6px;
  color: {text_primary};
}}
.bub.right {{
  align-self: flex-end;
  background: {accent};
  border-bottom-right-radius: 6px;
  color: #09090b;
}}
.b-meta {{
  display: flex; justify-content: space-between; gap: 18px;
  font-family: {font_mono}; font-size: 15px; font-weight: 800;
  opacity: 0.78; margin-bottom: 6px; text-transform: uppercase;
}}
.b-txt {{ font-size: clamp(22px, 2.0vw, 31px); font-weight: 700; line-height: 1.38; }}
</style></head>
<body>
<div class="chat-wrap">{bubbles_html}</div>
<script>
const COUNT = {count};
const easeOutBack = x => {{ const c = 1.4; const t = Math.max(0, Math.min(1, x)) - 1; return 1 + (c + 1) * t * t * t + c * t * t; }};
window.renderFrame = function(tSec, p) {{
  const exit = p > 0.88 ? Math.max(0, (1 - p) / 0.12) : 1;
  for (let i = 0; i < COUNT; i++) {{
    const el = document.getElementById('b' + i);
    if (!el) continue;
    const sp = 0.06 + (i / Math.max(1, COUNT)) * 0.62;
    const lp = Math.max(0, Math.min(1, (p - sp) / 0.16));
    const e = easeOutBack(lp);
    el.style.opacity = String((Math.min(1, lp * 1.4) * exit).toFixed(4));
    el.style.transform = `translateY(${{((1 - e) * 26).toFixed(1)}}px) scale(${{(0.92 + 0.08 * e).toFixed(4)}})`;
  }}
}};
window.renderFrame(0, 0.8);
</script></body></html>"##,
        bg_css = bg_css,
        font_body = t.font_body,
        font_mono = t.font_mono,
        shadow = t.shadow,
        surface_bg = t.surface_bg,
        surface_border = t.surface_border,
        text_primary = t.text_primary,
        accent = accent,
        bubbles_html = bubbles_html,
        count = count,
    )
}

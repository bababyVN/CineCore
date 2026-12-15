use anyhow::{bail, Result};
use serde_json::Value;

/// Escape HTML special characters cleanly without altering UTF-8 Unicode text.
fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Find a case-insensitive substring span `(start_byte, end_byte)` strictly along UTF-8 char boundaries.
fn find_case_insensitive_span(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    let n_trim = needle.trim();
    if n_trim.is_empty() {
        return None;
    }
    if let Some(pos) = haystack.find(n_trim) {
        return Some((pos, pos + n_trim.len()));
    }
    let needle_lc: Vec<char> = n_trim.chars().flat_map(|c| c.to_lowercase()).collect();
    if needle_lc.is_empty() {
        return None;
    }
    for (start_byte, _) in haystack.char_indices() {
        let mut h_iter = haystack[start_byte..].char_indices();
        let mut n_idx = 0usize;
        let mut end_byte = start_byte;
        let mut matched_all = true;
        while n_idx < needle_lc.len() {
            let Some((rel_b, ch)) = h_iter.next() else {
                matched_all = false;
                break;
            };
            let mut ch_lc = ch.to_lowercase();
            let mut ok_char = true;
            for lc in &mut ch_lc {
                if n_idx >= needle_lc.len() || lc != needle_lc[n_idx] {
                    ok_char = false;
                    break;
                }
                n_idx += 1;
            }
            if !ok_char {
                matched_all = false;
                break;
            }
            end_byte = start_byte + rel_b + ch.len_utf8();
        }
        if matched_all && n_idx == needle_lc.len() {
            return Some((start_byte, end_byte));
        }
    }
    None
}

/// Wrap `phrase` (case-insensitive, UTF-8 safe) in `<span class="hl-sweep">...</span>` with HTML escaping.
fn highlight_phrase_html(raw: &str, phrase: &str) -> (String, bool) {
    if let Some((s, e)) = find_case_insensitive_span(raw, phrase) {
        let out = format!(
            "{}<span class=\"hl-sweep\">{}</span>{}",
            escape_html(&raw[..s]),
            escape_html(&raw[s..e]),
            escape_html(&raw[e..])
        );
        (out, true)
    } else {
        (escape_html(raw), false)
    }
}

/// Generate deterministic broadcast-grade HTML5/SVG templates driven by `window.renderFrame(tSec, progress)`.
/// Supported templates: `stat_bar`, `timeline`, `quote_card`, `comparison`, `map_route`, `headline_card`, `kinetic_metaphor`.
pub fn render_template_html(
    template_name: &str,
    data: &Value,
    transparent: bool,
) -> Result<String> {
    let bg_css = if transparent {
        "background: transparent;"
    } else {
        "background: radial-gradient(circle at 20% 20%, #162238 0%, #090d16 65%, #05070c 100%);"
    };

    match template_name.trim().to_ascii_lowercase().as_str() {
        "stat_bar" | "stats" | "chart" => Ok(build_stat_bar_html(data, bg_css)),
        "timeline" => Ok(build_timeline_html(data, bg_css)),
        "quote_card" | "quote" => Ok(build_quote_card_html(data, bg_css)),
        "comparison" | "vs" => Ok(build_comparison_html(data, bg_css)),
        "map_route" | "map" | "route" => Ok(build_map_route_html(data, bg_css)),
        "headline_card" | "headline" | "news_card" | "evidence" => {
            Ok(build_headline_card_html(data, bg_css))
        }
        "kinetic_metaphor" | "kinetic" | "metaphor" | "statement" => {
            Ok(build_kinetic_metaphor_html(data, bg_css))
        }
        "parallax_25d" | "parallax" | "depth_parallax" => Ok(build_parallax_25d_html(data, bg_css)),
        "archival_frame" | "archival_crt" | "glass_pillarbox" => {
            Ok(build_archival_frame_html(data, bg_css))
        }
        "split_diptych" | "diptych" => Ok(build_split_diptych_html(data, bg_css)),
        "tracked_callout" | "callout" => Ok(build_tracked_callout_html(data, bg_css)),
        "kinetic_caption" | "caption" | "subtitles" => {
            Ok(crate::pro_overlays::build_kinetic_caption_html(data, bg_css))
        }
        "lower_third_pro" | "lower_third" | "l3" => {
            Ok(crate::pro_overlays::build_lower_third_pro_html(data, bg_css))
        }
        "svg_annotator" | "annotator" | "arrow" | "circle_callout" => {
            Ok(crate::pro_overlays::build_svg_annotator_html(data, bg_css))
        }
        "highlighter_doc" | "doc_highlight" | "news_highlight" => {
            Ok(crate::pro_overlays::build_highlighter_doc_html(data, bg_css))
        }
        "counter_ticker" | "counter" | "metric_hud" => {
            Ok(crate::pro_overlays::build_counter_ticker_html(data, bg_css))
        }
        "chat_social_card" | "chat_card" | "social_card" | "notification" => {
            Ok(crate::pro_overlays::build_chat_social_card_html(data, bg_css))
        }
        other => bail!(
            "Unknown HTML GFX template '{other}'. Expected: stat_bar | timeline | quote_card | comparison | map_route | headline_card | kinetic_metaphor | parallax_25d | archival_frame | split_diptych | tracked_callout | kinetic_caption | lower_third_pro | svg_annotator | highlighter_doc | counter_ticker | chat_social_card"
        ),
    }
}

fn build_stat_bar_html(data: &Value, bg_css: &str) -> String {
    let title = escape_html(data["title"].as_str().unwrap_or("KEY DATA BREAKDOWN"));
    let subtitle = escape_html(data["subtitle"].as_str().unwrap_or("Verified Comparative Metric"));
    let source = escape_html(data["source"].as_str().unwrap_or("CINECORE DATA DESK"));
    let unit = escape_html(data["unit"].as_str().unwrap_or(""));

    let default_bars = serde_json::json!([
        { "label": "2018 Baseline", "value": 34, "accent": false },
        { "label": "2022 Surge", "value": 68, "accent": false },
        { "label": "2026 Peak", "value": 94, "accent": true }
    ]);
    let bars = data["bars"].as_array().unwrap_or_else(|| default_bars.as_array().unwrap());
    let max_val = bars
        .iter()
        .filter_map(|b| b["value"].as_f64())
        .fold(1.0f64, f64::max)
        .max(1.0);

    let mut rows_html = String::new();
    for (idx, b) in bars.iter().take(6).enumerate() {
        let lbl = escape_html(b["label"].as_str().unwrap_or("Metric"));
        let val = b["value"].as_f64().unwrap_or(0.0);
        let pct = ((val / max_val) * 100.0).clamp(4.0, 100.0);
        let row_prefix = escape_html(b["prefix"].as_str().unwrap_or(""));
        let row_unit = escape_html(b["unit"].as_str().unwrap_or(unit.as_str()));
        let accent_str = b["accent"].as_str().map(|s| s.trim());
        let is_acc = b["accent"]
            .as_bool()
            .unwrap_or_else(|| accent_str.is_none() && (idx + 1 == bars.len()));
        let fill_style = match accent_str {
            Some(hex) if hex.starts_with('#') => {
                let hex_clean = escape_html(hex);
                format!(r#" style="background: linear-gradient(90deg, {hex_clean}, {hex_clean}cc);""#)
            }
            _ => String::new(),
        };
        let is_int = (val.fract()).abs() < 0.01;
        let val_fmt = if is_int {
            format!("{row_prefix}{}{row_unit}", val.round() as i64)
        } else {
            format!("{row_prefix}{val:.1}{row_unit}")
        };
        rows_html.push_str(&format!(
            r#"<div class="bar-row" data-idx="{idx}" data-pct="{pct:.2}" data-val="{val:.4}" data-is-int="{is_int}" data-prefix="{row_prefix}" data-unit="{row_unit}">
                <div class="bar-label">{lbl}</div>
                <div class="bar-track">
                    <div class="bar-fill {cls}"{fill_style}></div>
                </div>
                <div class="bar-value">{val_fmt}</div>
            </div>"#,
            cls = if is_acc { "accent" } else { "" }
        ));
    }

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', 'Arial', sans-serif; color: #f8fafc;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
}}
.grid-bg {{
  position: absolute; inset: 0; opacity: 0.12;
  background-image: linear-gradient(#94a3b8 1px, transparent 1px), linear-gradient(90deg, #94a3b8 1px, transparent 1px);
  background-size: 64px 64px;
}}
.panel {{
  position: relative; width: 1520px; padding: 72px 84px;
  background: rgba(15, 23, 42, 0.90);
  border: 2px solid rgba(250, 204, 21, 0.35);
  border-radius: 24px;
  box-shadow: 0 40px 100px rgba(0,0,0,0.65);
  transform-origin: center center;
}}
.eyebrow {{
  font-size: 22px; letter-spacing: 5px; font-weight: 700;
  color: #facc15; text-transform: uppercase; margin-bottom: 14px;
}}
.title {{ font-size: 64px; font-weight: 800; line-height: 1.08; margin-bottom: 12px; }}
.subtitle {{ font-size: 30px; color: #94a3b8; margin-bottom: 52px; }}
.bars {{ display: flex; flex-direction: column; gap: 34px; }}
.bar-row {{ display: grid; grid-template-columns: 360px 1fr 190px; align-items: center; gap: 28px; opacity: 0; }}
.bar-label {{ font-size: 32px; font-weight: 600; color: #e2e8f0; }}
.bar-track {{ height: 50px; background: rgba(255,255,255,0.08); border-radius: 12px; overflow: hidden; }}
.bar-fill {{ height: 100%; width: 0%; border-radius: 12px; background: linear-gradient(90deg, #38bdf8, #0284c7); }}
.bar-fill.accent {{ background: linear-gradient(90deg, #f59e0b, #facc15); }}
.bar-value {{ font-size: 38px; font-weight: 800; text-align: right; color: #ffffff; font-variant-numeric: tabular-nums; }}
.footer {{ margin-top: 44px; display: flex; justify-content: space-between; font-size: 22px; color: #64748b; border-top: 1px solid rgba(148,163,184,0.2); padding-top: 22px; }}
</style></head>
<body>
<div class="grid-bg"></div>
<div class="panel" id="panel">
  <div class="eyebrow">DOCUMENTARY ANALYTICS</div>
  <div class="title">{title}</div>
  <div class="subtitle">{subtitle}</div>
  <div class="bars">{rows_html}</div>
  <div class="footer"><span>SOURCE: {source}</span><span>CINECORE GRAPHICS</span></div>
</div>
<script>
const easeOutCubic = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
const findCueSec = (txt, wordEvents) => {{
  if (!Array.isArray(wordEvents) || !wordEvents.length || !txt) return null;
  const toks = txt.toLowerCase().split(/[^a-z0-9\u00C0-\u1EF9]+/).filter(w => w.length >= 2);
  if (!toks.length) return null;
  for (const ev of wordEvents) {{
    const w = String(ev.word || '').toLowerCase().replace(/[^a-z0-9\u00C0-\u1EF9]+/g, '');
    if (w && toks.includes(w)) return (Number(ev.start_ms) || 0) / 1000.0;
  }}
  return null;
}};
window.renderFrame = function(tSec, p, _idx, _tot, wordEvents) {{
  const panel = document.getElementById('panel');
  const intro = easeOutCubic(Math.min(1, p / 0.18));
  panel.style.opacity = String(intro);
  panel.style.transform = `translateY(${{(1 - intro) * 36}}px) scale(${{0.96 + intro * 0.04}})`;
  const rows = document.querySelectorAll('.bar-row');
  rows.forEach((row, i) => {{
    const lblTxt = row.querySelector('.bar-label') ? row.querySelector('.bar-label').textContent : '';
    const hitSec = findCueSec(lblTxt, wordEvents);
    const local = hitSec !== null
      ? easeOutCubic((tSec - hitSec) / 0.45)
      : easeOutCubic((p - (0.06 + i * 0.06)) / 0.24);
    row.style.opacity = String(Math.min(1, local * 2.5));
    const targetPct = parseFloat(row.dataset.pct);
    const fill = row.querySelector('.bar-fill');
    fill.style.width = (targetPct * local).toFixed(2) + '%';
    const targetVal = parseFloat(row.dataset.val);
    const curVal = targetVal * local;
    const prefix = row.dataset.prefix || '';
    const unit = row.dataset.unit || '';
    const isInt = row.dataset.isInt === 'true';
    const txt = prefix + (isInt ? Math.round(curVal) : curVal.toFixed(1)) + unit;
    row.querySelector('.bar-value').textContent = txt;
  }});
}};
window.renderFrame(0, 0, 0, 1, []);
</script></body></html>"##
    )
}

fn build_timeline_html(data: &Value, bg_css: &str) -> String {
    let title = escape_html(data["title"].as_str().unwrap_or("CHRONOLOGY OF EVENTS"));
    let default_events = serde_json::json!([
        { "year": "2012", "label": "Initial Launch" },
        { "year": "2018", "label": "Global Tipping Point" },
        { "year": "2024", "label": "Mass Adoption" },
        { "year": "2026", "label": "Present Era" }
    ]);
    let events = data["events"]
        .as_array()
        .unwrap_or_else(|| default_events.as_array().unwrap());
    let n = events.len().clamp(2, 5);
    let mut nodes_html = String::new();
    for (i, ev) in events.iter().take(5).enumerate() {
        let yr = escape_html(ev["year"].as_str().unwrap_or("YEAR"));
        let lb = escape_html(ev["label"].as_str().unwrap_or("Milestone"));
        let x_pct = 12.0 + (76.0 * i as f64) / ((n - 1).max(1) as f64);
        nodes_html.push_str(&format!(
            r#"<div class="node" data-idx="{i}" style="left: {x_pct:.2}%">
                <div class="dot"></div>
                <div class="year">{yr}</div>
                <div class="desc">{lb}</div>
            </div>"#
        ));
    }
    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', 'Arial', sans-serif; color: #f8fafc;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
}}
.wrap {{ position: relative; width: 1640px; height: 740px; background: rgba(15,23,42,0.88); border: 2px solid rgba(56,189,248,0.35); border-radius: 24px; padding: 64px 80px; }}
.title {{ font-size: 58px; font-weight: 800; letter-spacing: 1px; margin-bottom: 18px; color: #f8fafc; }}
.sub {{ font-size: 24px; color: #38bdf8; letter-spacing: 4px; text-transform: uppercase; font-weight: 700; margin-bottom: 40px; }}
.track-wrap {{ position: relative; height: 420px; margin-top: 60px; }}
.line-bg {{ position: absolute; left: 10%; right: 10%; top: 150px; height: 6px; background: rgba(255,255,255,0.14); border-radius: 3px; }}
.line-fg {{ position: absolute; left: 10%; width: 0%; top: 150px; height: 6px; background: linear-gradient(90deg, #38bdf8, #facc15); border-radius: 3px; }}
.node {{ position: absolute; top: 118px; transform: translateX(-50%); width: 280px; text-align: center; opacity: 0; }}
.dot {{ width: 42px; height: 42px; border-radius: 50%; background: #0f172a; border: 6px solid #facc15; margin: 12px auto 26px; box-shadow: 0 0 24px rgba(250,204,21,0.55); }}
.year {{ font-size: 46px; font-weight: 900; color: #facc15; margin-bottom: 10px; }}
.desc {{ font-size: 26px; color: #e2e8f0; line-height: 1.3; font-weight: 600; }}
</style></head>
<body>
<div class="wrap">
  <div class="sub">HISTORICAL TIMELINE</div>
  <div class="title">{title}</div>
  <div class="track-wrap">
    <div class="line-bg"></div>
    <div class="line-fg" id="lineFg"></div>
    {nodes_html}
  </div>
</div>
<script>
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const barP = easeOut(Math.min(1, p / 0.72));
  document.getElementById('lineFg').style.width = (80 * barP).toFixed(2) + '%';
  const nodes = document.querySelectorAll('.node');
  nodes.forEach((nd, i) => {{
    const st = 0.08 + (i / Math.max(1, nodes.length)) * 0.55;
    const lp = easeOut((p - st) / 0.22);
    nd.style.opacity = String(lp);
    nd.style.transform = `translateX(-50%) translateY(${{(1 - lp) * 24}}px)`;
  }});
}};
window.renderFrame(0, 0);
</script></body></html>"##
    )
}

fn build_quote_card_html(data: &Value, bg_css: &str) -> String {
    let quote = escape_html(data["quote"].as_str().unwrap_or("Every number tells a human story."));
    let author = escape_html(data["author"].as_str().unwrap_or("Documented Record"));
    let outlet = escape_html(data["outlet"].as_str().unwrap_or("ARCHIVE EVIDENCE"));
    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{ width: 1920px; height: 1080px; overflow: hidden; font-family: 'Georgia', serif; color: #0f172a; {bg_css} display: flex; align-items: center; justify-content: center; }}
.paper {{ width: 1460px; padding: 90px 104px; background: #faf6ed; border-left: 16px solid #dc2626; border-radius: 16px; box-shadow: 0 40px 90px rgba(0,0,0,0.55); opacity: 0; }}
.outlet {{ font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; font-size: 24px; letter-spacing: 4px; font-weight: 800; color: #b91c1c; margin-bottom: 32px; }}
.q {{ font-size: 56px; line-height: 1.35; font-weight: 700; color: #111827; margin-bottom: 44px; }}
.sweep {{ background: linear-gradient(90deg, rgba(250,204,21,0.55) 100%, transparent 0%); background-repeat: no-repeat; background-size: 0% 100%; padding: 4px 10px; border-radius: 6px; }}
.author {{ font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; font-size: 30px; font-weight: 700; color: #475569; }}
</style></head>
<body>
<div class="paper" id="paper">
  <div class="outlet">{outlet}</div>
  <div class="q">“<span class="sweep" id="sweep">{quote}</span>”</div>
  <div class="author">— {author}</div>
</div>
<script>
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const paper = document.getElementById('paper');
  const intro = easeOut(p / 0.25);
  paper.style.opacity = String(intro);
  paper.style.transform = `scale(${{0.94 + intro * 0.06}})`;
  const hl = easeOut((p - 0.18) / 0.45);
  document.getElementById('sweep').style.backgroundSize = (hl * 100).toFixed(1) + '% 100%';
}};
window.renderFrame(0, 0);
</script></body></html>"##
    )
}

fn build_comparison_html(data: &Value, bg_css: &str) -> String {
    let title = escape_html(data["title"].as_str().unwrap_or("HEAD-TO-HEAD COMPARISON"));
    let left_label = escape_html(data["left_label"].as_str().unwrap_or("BEFORE"));
    let left_val = escape_html(data["left_value"].as_str().unwrap_or("12%"));
    let right_label = escape_html(data["right_label"].as_str().unwrap_or("AFTER"));
    let right_val = escape_html(data["right_value"].as_str().unwrap_or("91%"));
    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{ width: 1920px; height: 1080px; overflow: hidden; font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; color: #f8fafc; {bg_css} display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 48px; }}
.title {{ font-size: 56px; font-weight: 800; letter-spacing: 1px; }}
.grid {{ display: grid; grid-template-columns: 640px 120px 640px; align-items: center; }}
.card {{ background: rgba(15,23,42,0.92); border-radius: 24px; padding: 68px 54px; text-align: center; border: 2px solid rgba(148,163,184,0.3); opacity: 0; }}
.card.right {{ border-color: rgba(250,204,21,0.7); }}
.lbl {{ font-size: 32px; letter-spacing: 3px; color: #94a3b8; font-weight: 700; margin-bottom: 24px; }}
.val {{ font-size: 112px; font-weight: 900; color: #38bdf8; }}
.card.right .val {{ color: #facc15; }}
.vs {{ text-align: center; font-size: 42px; font-weight: 900; color: #facc15; }}
</style></head>
<body>
<div class="title">{title}</div>
<div class="grid">
  <div class="card left" id="cL"><div class="lbl">{left_label}</div><div class="val">{left_val}</div></div>
  <div class="vs">VS</div>
  <div class="card right" id="cR"><div class="lbl">{right_label}</div><div class="val">{right_val}</div></div>
</div>
<script>
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const l = easeOut(p / 0.30);
  const r = easeOut((p - 0.16) / 0.30);
  const cL = document.getElementById('cL');
  const cR = document.getElementById('cR');
  cL.style.opacity = String(l);
  cL.style.transform = `translateX(${{(1 - l) * -60}}px)`;
  cR.style.opacity = String(r);
  cR.style.transform = `translateX(${{(1 - r) * 60}}px)`;
}};
window.renderFrame(0, 0);
</script></body></html>"##
    )
}

fn build_map_route_html(data: &Value, bg_css: &str) -> String {
    let eyebrow = escape_html(data["eyebrow"].as_str().unwrap_or("GEOGRAPHIC TRACE"));
    let title = escape_html(data["title"].as_str().unwrap_or("ROUTE OVERVIEW"));
    let subtitle = escape_html(
        data["subtitle"]
            .as_str()
            .unwrap_or("Cross-Border Transit Corridor"),
    );
    let source = escape_html(data["source"].as_str().unwrap_or("CINECORE CARTOGRAPHY"));

    let default_stops = serde_json::json!([
        { "label": "Origin Hub", "sub": "Departure Point", "x": 16, "y": 62, "accent": false },
        { "label": "Border Crossing", "sub": "Transit Checkpoint", "x": 50, "y": 32, "accent": false },
        { "label": "Target Compound", "sub": "Final Destination", "x": 84, "y": 56, "accent": true }
    ]);
    let stops = data["stops"]
        .as_array()
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| default_stops.as_array().unwrap());
    let stop_count = stops.len().clamp(1, 6);

    let mut raw_xy: Vec<(Option<f64>, Option<f64>)> = Vec::new();
    for st in stops.iter().take(6) {
        raw_xy.push((st["x"].as_f64(), st["y"].as_f64()));
    }
    let needs_norm = raw_xy
        .iter()
        .any(|(ox, oy)| ox.is_some_and(|v| v > 100.0) || oy.is_some_and(|v| v > 100.0));
    let (x_min, x_max) = if needs_norm {
        let xs: Vec<f64> = raw_xy.iter().filter_map(|(ox, _)| *ox).collect();
        let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (lo, hi)
    } else {
        (0.0, 100.0)
    };
    let (y_min, y_max) = if needs_norm {
        let ys: Vec<f64> = raw_xy.iter().filter_map(|(_, oy)| *oy).collect();
        let lo = ys.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (lo, hi)
    } else {
        (0.0, 100.0)
    };

    let mut pts: Vec<(f64, f64, String, String, String, bool)> = Vec::new();
    for (idx, st) in stops.iter().take(6).enumerate() {
        let default_x = if stop_count <= 1 {
            50.0
        } else {
            14.0 + (72.0 * idx as f64) / ((stop_count - 1) as f64)
        };
        let default_y = if idx % 2 == 0 { 62.0 } else { 32.0 };
        let x_pct = match (needs_norm, st["x"].as_f64()) {
            (true, Some(xv)) => {
                if (x_max - x_min).abs() < 1e-6 {
                    default_x
                } else {
                    14.0 + ((xv - x_min) / (x_max - x_min)) * 72.0
                }
            }
            (_, Some(xv)) => xv.clamp(10.0, 90.0),
            (_, None) => default_x,
        };
        let y_pct = match (needs_norm, st["y"].as_f64()) {
            (true, Some(yv)) => {
                if (y_max - y_min).abs() < 1e-6 {
                    default_y
                } else {
                    20.0 + ((yv - y_min) / (y_max - y_min)) * 56.0
                }
            }
            (_, Some(yv)) => yv.clamp(16.0, 82.0),
            (_, None) => default_y,
        };
        let px = (x_pct / 100.0) * 1440.0;
        let py = (y_pct / 100.0) * 520.0;
        let lbl = escape_html(st["label"].as_str().unwrap_or("Waypoint"));
        let sub = escape_html(st["sub"].as_str().unwrap_or(""));
        let accent_str = st["accent"].as_str().map(|s| s.trim());
        let acc_bool = st["accent"]
            .as_bool()
            .unwrap_or_else(|| accent_str.is_some() || idx + 1 == stop_count);
        let color = match accent_str {
            Some(hex) if hex.starts_with('#') => escape_html(hex),
            _ if acc_bool => "#facc15".to_string(),
            _ => "#38bdf8".to_string(),
        };
        pts.push((px, py, lbl, sub, color, acc_bool));
    }

    let mut svg_path = String::new();
    if let Some((x0, y0, _, _, _, _)) = pts.first() {
        svg_path.push_str(&format!("M {x0:.1} {y0:.1}"));
        for w in pts.windows(2) {
            let (ax, ay, _, _, _, _) = w[0];
            let (bx, by, _, _, _, _) = w[1];
            let mx = (ax + bx) * 0.5;
            let my = (ay + by) * 0.5;
            let dy = if (ay - by).abs() < 45.0 { -48.0 } else { -24.0 };
            svg_path.push_str(&format!(" Q {mx:.1} {:.1} {bx:.1} {by:.1}", my + dy));
        }
    }

    // Deterministic label anti-overlap placement pass
    let mut card_layout: Vec<(f64, f64, bool)> = pts
        .iter()
        .enumerate()
        .map(|(idx, (px, py, _, _, _, _))| {
            let left_pct = (*px / 1440.0) * 100.0;
            let top_pct = (*py / 520.0) * 100.0;
            let place_above = *py > 275.0 || (idx % 2 == 1 && *py > 190.0);
            (left_pct, top_pct, place_above)
        })
        .collect();
    for i in 0..card_layout.len() {
        for j in 0..i {
            let (lx_i, ty_i, ab_i) = card_layout[i];
            let (lx_j, ty_j, ab_j) = card_layout[j];
            if ab_i == ab_j && (lx_i - lx_j).abs() < 18.0 && (ty_i - ty_j).abs() < 24.0 {
                card_layout[i].2 = !ab_i;
                if (lx_i - lx_j).abs() < 12.0 {
                    let shift = if lx_i >= lx_j { 8.0 } else { -8.0 };
                    card_layout[i].0 = (lx_i + shift).clamp(11.0, 89.0);
                }
            }
        }
    }

    let mut markers_svg = String::new();
    let mut cards_html = String::new();
    for (idx, (px, py, lbl, sub, color, acc)) in pts.iter().enumerate() {
        let (left_pct, top_pct, place_above) = card_layout[idx];
        let cls = if *acc { "stop-card accent" } else { "stop-card" };
        let pos_cls = if place_above { "above" } else { "below" };
        let sub_html = if sub.is_empty() {
            String::new()
        } else {
            format!("<div class=\"stop-sub\">{sub}</div>")
        };

        markers_svg.push_str(&format!(
            r##"<g class="stop-pin" data-idx="{idx}" style="opacity:0">
                <circle class="stop-pulse" cx="{px:.1}" cy="{py:.1}" r="18" fill="none" stroke="{color}" stroke-width="2.5" opacity="0.55"/>
                <circle cx="{px:.1}" cy="{py:.1}" r="13" fill="#090d16" stroke="{color}" stroke-width="5"/>
                <circle cx="{px:.1}" cy="{py:.1}" r="5" fill="{color}"/>
            </g>"##
        ));

        cards_html.push_str(&format!(
            r#"<div class="{cls} {pos_cls}" data-idx="{idx}" style="left:{left_pct:.2}%; top:{top_pct:.2}%; border-color:{color}; opacity:0">
                <div class="stop-idx" style="color:{color}">0{}</div>
                <div class="stop-label">{lbl}</div>
                {sub_html}
            </div>"#,
            idx + 1
        ));
    }

    let cx = pts.iter().map(|p| p.0).sum::<f64>() / (pts.len().max(1) as f64);
    let cy = pts.iter().map(|p| p.1).sum::<f64>() / (pts.len().max(1) as f64);

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', 'Arial', sans-serif; color: #f8fafc;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
}}
.grid-bg {{
  position: absolute; inset: 0; opacity: 0.10;
  background-image: linear-gradient(#94a3b8 1px, transparent 1px), linear-gradient(90deg, #94a3b8 1px, transparent 1px);
  background-size: 64px 64px;
}}
.panel {{
  position: relative; width: 1620px; padding: 54px 68px;
  background: rgba(11, 18, 34, 0.92);
  border: 2px solid rgba(56, 189, 248, 0.35);
  border-radius: 26px;
  box-shadow: 0 40px 100px rgba(0, 0, 0, 0.65);
}}
.hdr {{ display: flex; justify-content: space-between; align-items: flex-end; gap: 32px; margin-bottom: 28px; }}
.eyebrow {{ font-size: 21px; letter-spacing: 5px; font-weight: 800; color: #38bdf8; text-transform: uppercase; margin-bottom: 10px; }}
.title {{ font-size: 52px; font-weight: 800; line-height: 1.08; margin-bottom: 6px; }}
.subtitle {{ font-size: 26px; color: #94a3b8; }}
.badge {{
  font-size: 20px; font-weight: 800; letter-spacing: 3px; color: #facc15;
  padding: 12px 24px; border-radius: 999px; border: 1.5px solid rgba(250, 204, 21, 0.45);
  background: rgba(250, 204, 21, 0.10); white-space: nowrap; flex-shrink: 0;
}}
.map-stage {{
  position: relative; width: 1480px; height: 520px;
  background: radial-gradient(circle at 50% 50%, rgba(30, 41, 59, 0.65) 0%, rgba(9, 13, 24, 0.96) 100%);
  border: 1.5px solid rgba(148, 163, 184, 0.22);
  border-radius: 20px; overflow: hidden;
}}
.map-svg {{ position: absolute; inset: 0; width: 100%; height: 100%; }}
.stop-card {{
  position: absolute; transform: translateX(-50%);
  min-width: 190px; max-width: 260px; padding: 12px 16px;
  background: rgba(15, 23, 42, 0.94);
  border: 1.5px solid rgba(56, 189, 248, 0.45);
  border-radius: 14px; box-shadow: 0 14px 32px rgba(0, 0, 0, 0.55);
  text-align: center;
}}
.stop-card.accent {{ border-color: rgba(250, 204, 21, 0.85); background: rgba(24, 20, 12, 0.94); }}
.stop-card.above {{ margin-top: -116px; }}
.stop-card.below {{ margin-top: 26px; }}
.stop-idx {{ font-size: 16px; font-weight: 800; letter-spacing: 3px; color: #38bdf8; margin-bottom: 2px; }}
.stop-card.accent .stop-idx {{ color: #facc15; }}
.stop-label {{ font-size: 24px; font-weight: 800; color: #f8fafc; line-height: 1.2; }}
.stop-sub {{ font-size: 18px; color: #cbd5e1; margin-top: 4px; }}
.footer {{
  margin-top: 26px; padding-top: 18px; border-top: 1px solid rgba(148, 163, 184, 0.2);
  display: flex; justify-content: space-between; font-size: 20px; color: #64748b;
}}
</style></head>
<body>
<div class="grid-bg"></div>
<div class="panel" id="panel">
  <div class="hdr">
    <div>
      <div class="eyebrow">{eyebrow}</div>
      <div class="title">{title}</div>
      <div class="subtitle">{subtitle}</div>
    </div>
    <div class="badge">{stop_count} WAYPOINTS</div>
  </div>
  <div class="map-stage">
    <svg class="map-svg" viewBox="0 0 1440 520" preserveAspectRatio="none">
      <defs>
        <linearGradient id="routeGrad" x1="0%" y1="0%" x2="100%" y2="0%">
          <stop offset="0%" stop-color="#38bdf8"/>
          <stop offset="100%" stop-color="#facc15"/>
        </linearGradient>
        <filter id="routeGlow" x="-20%" y="-20%" width="140%" height="140%">
          <feGaussianBlur stdDeviation="5" result="blur"/>
          <feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge>
        </filter>
      </defs>
      <g stroke="rgba(148,163,184,0.12)" stroke-width="1">
        <line x1="0" y1="130" x2="1440" y2="130"/>
        <line x1="0" y1="260" x2="1440" y2="260"/>
        <line x1="0" y1="390" x2="1440" y2="390"/>
        <line x1="360" y1="0" x2="360" y2="520"/>
        <line x1="720" y1="0" x2="720" y2="520"/>
        <line x1="1080" y1="0" x2="1080" y2="520"/>
      </g>
      <g fill="rgba(56,189,248,0.045)" stroke="rgba(56,189,248,0.16)" stroke-width="1.2">
        <path d="M -20 95 Q 190 65 360 120 T 680 185 T 920 110 T 1240 165 L 1460 135 L 1460 0 L -20 0 Z"/>
        <path d="M 110 520 Q 250 380 410 420 T 760 470 T 1120 390 L 1460 440 L 1460 520 Z"/>
      </g>
      <g fill="rgba(148,163,184,0.38)" font-family="monospace" font-size="12">
        <text x="16" y="124">10°N</text><text x="16" y="254">05°N</text><text x="16" y="384">00°EQ</text>
        <text x="366" y="18">95°E</text><text x="726" y="18">100°E</text><text x="1086" y="18">105°E</text>
      </g>
      <g fill="none" stroke="rgba(56,189,248,0.12)" stroke-width="1.5">
        <circle cx="{cx:.1}" cy="{cy:.1}" r="140"/>
        <circle cx="{cx:.1}" cy="{cy:.1}" r="250"/>
        <circle cx="{cx:.1}" cy="{cy:.1}" r="360"/>
      </g>
      <path d="{svg_path}" fill="none" stroke="rgba(56,189,248,0.28)" stroke-width="4" stroke-dasharray="10 10"/>
      <path id="routeFg" d="{svg_path}" fill="none" stroke="url(#routeGrad)" stroke-width="7" stroke-linecap="round" filter="url(#routeGlow)"/>
      <circle id="tracer" cx="0" cy="0" r="9" fill="#ffffff" stroke="#facc15" stroke-width="4" opacity="0"/>
      {markers_svg}
    </svg>
    {cards_html}
  </div>
  <div class="footer"><span>SOURCE: {source}</span><span>CINECORE CARTOGRAPHY</span></div>
</div>
<script>
const easeInOut = t => {{
  const x = Math.max(0, Math.min(1, t));
  return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2;
}};
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const panel = document.getElementById('panel');
  const intro = easeOut(p / 0.16);
  panel.style.opacity = String(intro);
  panel.style.transform = `translateY(${{(1 - intro) * 24}}px) scale(${{0.97 + intro * 0.03}})`;

  const fg = document.getElementById('routeFg');
  const tracer = document.getElementById('tracer');
  const totalLen = Math.max(1, fg.getTotalLength ? fg.getTotalLength() : 1);
  const pathProg = easeInOut((p - 0.12) / 0.68);
  fg.style.strokeDasharray = totalLen.toFixed(2);
  fg.style.strokeDashoffset = (totalLen * (1 - pathProg)).toFixed(2);

  if (fg.getPointAtLength && pathProg > 0.02) {{
    const pt = fg.getPointAtLength(totalLen * pathProg);
    tracer.setAttribute('cx', pt.x.toFixed(1));
    tracer.setAttribute('cy', pt.y.toFixed(1));
    tracer.setAttribute('opacity', pathProg < 0.99 ? '1' : '0');
  }} else {{
    tracer.setAttribute('opacity', '0');
  }}

  const pins = document.querySelectorAll('.stop-pin');
  const cards = document.querySelectorAll('.stop-card');
  const cnt = Math.max(1, pins.length);
  pins.forEach((pin, i) => {{
    const st = 0.10 + (i / Math.max(1, cnt - 1)) * 0.58;
    const lp = easeOut((p - st) / 0.20);
    pin.style.opacity = String(lp);
    const pulse = pin.querySelector('.stop-pulse');
    if (pulse) {{
      const ring = 14 + ((p * 2.4 + i * 0.3) % 1) * 18;
      pulse.setAttribute('r', ring.toFixed(1));
      pulse.setAttribute('opacity', (0.65 * (1 - ((p * 2.4 + i * 0.3) % 1))).toFixed(2));
    }}
  }});
  cards.forEach((card, i) => {{
    const st = 0.12 + (i / Math.max(1, cnt - 1)) * 0.58;
    const lp = easeOut((p - st) / 0.20);
    card.style.opacity = String(lp);
    card.style.transform = `translateX(-50%) translateY(${{(1 - lp) * 14}}px)`;
  }});
}};
window.renderFrame(0, 0);
</script></body></html>"##
    )
}

fn build_headline_card_html(data: &Value, bg_css: &str) -> String {
    let outlet = escape_html(data["outlet"].as_str().unwrap_or("INVESTIGATIVE DESK"));
    let date = escape_html(data["date"].as_str().unwrap_or("2026"));
    let badge = escape_html(data["badge"].as_str().unwrap_or("VERIFIED REPORT"));
    let headline_raw = data["headline"]
        .as_str()
        .unwrap_or("Key Evidence Surfaces in Cross-Border Investigation");
    let snippet_raw = data["snippet"].as_str().unwrap_or("");
    let phrase = data["highlight"].as_str().unwrap_or("");

    let (mut headline_html, hl_in_headline) = highlight_phrase_html(headline_raw, phrase);
    let (snippet_html, hl_in_snippet) = highlight_phrase_html(snippet_raw, phrase);
    if !hl_in_headline && !hl_in_snippet {
        headline_html = format!("<span class=\"hl-sweep\">{}</span>", escape_html(headline_raw));
    }
    let snippet_block = if snippet_raw.trim().is_empty() {
        String::new()
    } else {
        format!("<div class=\"snippet\">{snippet_html}</div>")
    };

    let phrase_attr = escape_html(phrase);
    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', 'Arial', sans-serif; color: #0f172a;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
}}
.paper {{
  position: relative; width: 1480px; padding: 72px 92px;
  background: #faf6ed; border-radius: 18px;
  border-top: 12px solid #b91c1c;
  box-shadow: 0 42px 110px rgba(0, 0, 0, 0.62);
  opacity: 0;
}}
.top-meta {{
  display: flex; justify-content: space-between; align-items: center;
  padding-bottom: 24px; margin-bottom: 34px;
  border-bottom: 2px solid #cbd5e1;
}}
.outlet-group {{ display: flex; align-items: center; gap: 20px; }}
.outlet {{
  background: #b91c1c; color: #ffffff;
  font-size: 22px; font-weight: 800; letter-spacing: 3px;
  padding: 10px 20px; border-radius: 8px; text-transform: uppercase;
}}
.date {{ font-size: 24px; font-weight: 700; color: #475569; }}
.badge {{
  font-size: 20px; font-weight: 800; letter-spacing: 3px;
  color: #991b1b; border: 2px solid rgba(185, 28, 28, 0.4);
  padding: 8px 18px; border-radius: 999px;
}}
.headline {{
  font-size: 54px; font-weight: 900; line-height: 1.24; color: #0f172a;
  margin-bottom: 28px;
}}
.snippet {{
  font-size: 31px; line-height: 1.5; font-weight: 500; color: #334155;
  margin-bottom: 34px;
}}
.hl-sweep {{
  background: linear-gradient(90deg, rgba(250, 204, 21, 0.72) 100%, transparent 0%);
  background-repeat: no-repeat;
  background-size: 0% 100%;
  padding: 2px 8px;
  border-radius: 6px;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
}}
.bottom-rule {{
  padding-top: 22px; border-top: 1px solid #cbd5e1;
  display: flex; justify-content: space-between; font-size: 20px; font-weight: 700; color: #64748b;
  letter-spacing: 2px;
}}
</style></head>
<body>
<div class="paper" id="paper" data-hl="{phrase_attr}">
  <div class="top-meta">
    <div class="outlet-group">
      <div class="outlet">{outlet}</div>
      <div class="date">{date}</div>
    </div>
    <div class="badge">{badge}</div>
  </div>
  <div class="headline">{headline_html}</div>
  {snippet_block}
  <div class="bottom-rule"><span>DOCUMENTARY ARCHIVE RECORD</span><span>CINECORE EVIDENCE DESK</span></div>
</div>
<script>
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
const findCueSec = (txt, wordEvents) => {{
  if (!Array.isArray(wordEvents) || !wordEvents.length || !txt) return null;
  const toks = txt.toLowerCase().split(/[^a-z0-9\u00C0-\u1EF9]+/).filter(w => w.length >= 2);
  if (!toks.length) return null;
  for (const ev of wordEvents) {{
    const w = String(ev.word || '').toLowerCase().replace(/[^a-z0-9\u00C0-\u1EF9]+/g, '');
    if (w && toks.includes(w)) return (Number(ev.start_ms) || 0) / 1000.0;
  }}
  return null;
}};
window.renderFrame = function(tSec, p, _idx, _tot, wordEvents) {{
  const paper = document.getElementById('paper');
  const intro = easeOut(p / 0.24);
  paper.style.opacity = String(intro);
  const creep = 0.95 + intro * 0.05 + p * 0.015;
  paper.style.transform = `translateY(${{(1 - intro) * 28}}px) scale(${{creep.toFixed(4)}})`;
  const hlPhrase = paper.dataset.hl || (document.querySelector('.hl-sweep') ? document.querySelector('.hl-sweep').textContent : '');
  const hitSec = findCueSec(hlPhrase, wordEvents);
  const hl = hitSec !== null ? easeOut((tSec - hitSec) / 0.55) : easeOut((p - 0.20) / 0.48);
  const pct = (hl * 100).toFixed(1) + '% 100%';
  document.querySelectorAll('.hl-sweep').forEach(el => {{
    el.style.backgroundSize = pct;
  }});
}};
window.renderFrame(0, 0, 0, 1, []);
</script></body></html>"##
    )
}

fn build_kinetic_metaphor_html(data: &Value, bg_css: &str) -> String {
    let kicker = escape_html(data["kicker"].as_str().unwrap_or("NARRATIVE THESIS"));
    let subtext = escape_html(data["subtext"].as_str().unwrap_or(""));
    let accent_key = data["accent"].as_str().unwrap_or("amber");
    let accent_hex = match accent_key.trim().to_ascii_lowercase().as_str() {
        "cyan" | "blue" => "#38bdf8",
        "crimson" | "red" => "#f87171",
        _ => "#facc15",
    };

    let mut lines: Vec<String> = Vec::new();
    if let Some(arr) = data["lines"].as_array() {
        for item in arr.iter().take(5) {
            if let Some(s) = item.as_str() {
                if !s.trim().is_empty() {
                    lines.push(s.trim().to_string());
                }
            }
        }
    }
    if lines.is_empty() {
        if let Some(txt) = data["text"].as_str() {
            for part in txt.split(|c| c == '\n' || c == '|') {
                if !part.trim().is_empty() {
                    lines.push(part.trim().to_string());
                }
            }
        }
    }
    if lines.is_empty() {
        lines = vec![
            "WHEN ILLUSION REPLACES REALITY,".into(),
            "EVERY CLICK BECOMES A TRAP.".into(),
        ];
    }

    let emph_idx = data["emphasis_index"]
        .as_u64()
        .map(|v| (v as usize).min(lines.len().saturating_sub(1)))
        .unwrap_or_else(|| lines.len().saturating_sub(1));
    let max_chars = lines.iter().map(|s| s.chars().count()).max().unwrap_or(24);
    let font_px = if lines.len() >= 4 || max_chars > 38 {
        56
    } else if lines.len() == 3 || max_chars > 28 {
        66
    } else {
        78
    };

    let mut lines_html = String::new();
    for (i, ln) in lines.iter().enumerate() {
        let cls = if i == emph_idx { "k-line emph" } else { "k-line" };
        lines_html.push_str(&format!(
            "<div class=\"{cls}\" data-idx=\"{i}\">{}</div>",
            escape_html(ln)
        ));
    }
    let sub_html = if subtext.is_empty() {
        String::new()
    } else {
        format!("<div class=\"sub\" id=\"sub\">{subtext}</div>")
    };

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', 'Arial', sans-serif; color: #f8fafc;
  {bg_css}
  display: flex; align-items: center; justify-content: center;
}}
.bg-svg {{ position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }}
.stage {{
  position: relative; width: 1520px; text-align: center;
  display: flex; flex-direction: column; align-items: center; gap: 24px;
}}
.kicker {{
  font-size: 24px; font-weight: 800; letter-spacing: 6px;
  color: {accent_hex}; text-transform: uppercase; opacity: 0;
}}
.accent-bar {{
  height: 5px; width: 0px; border-radius: 999px;
  background: {accent_hex}; box-shadow: 0 0 24px {accent_hex};
}}
.lines {{ display: flex; flex-direction: column; gap: 18px; margin-top: 8px; }}
.k-line {{
  font-size: {font_px}px; font-weight: 900; line-height: 1.18;
  color: #e2e8f0; letter-spacing: -0.5px; opacity: 0;
}}
.k-line.emph {{
  color: {accent_hex};
  text-shadow: 0 0 42px rgba(250, 204, 21, 0.28);
}}
.sub {{
  margin-top: 16px; font-size: 30px; font-weight: 600; color: #94a3b8;
  max-width: 1180px; line-height: 1.4; opacity: 0;
}}
</style></head>
<body>
<svg class="bg-svg" viewBox="0 0 1920 1080">
  <g stroke="rgba(148,163,184,0.09)" stroke-width="1" fill="none">
    <circle id="ring1" cx="960" cy="540" r="240"/>
    <circle id="ring2" cx="960" cy="540" r="410"/>
    <circle id="ring3" cx="960" cy="540" r="590"/>
  </g>
</svg>
<div class="stage">
  <div class="kicker" id="kicker">{kicker}</div>
  <div class="accent-bar" id="bar"></div>
  <div class="lines">{lines_html}</div>
  {sub_html}
</div>
<script>
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
const findCueSec = (txt, wordEvents) => {{
  if (!Array.isArray(wordEvents) || !wordEvents.length || !txt) return null;
  const toks = txt.toLowerCase().split(/[^a-z0-9\u00C0-\u1EF9]+/).filter(w => w.length >= 2);
  if (!toks.length) return null;
  for (const ev of wordEvents) {{
    const w = String(ev.word || '').toLowerCase().replace(/[^a-z0-9\u00C0-\u1EF9]+/g, '');
    if (w && toks.includes(w)) return (Number(ev.start_ms) || 0) / 1000.0;
  }}
  return null;
}};
window.renderFrame = function(tSec, p, _idx, _tot, wordEvents) {{
  const k = easeOut(p / 0.20);
  const kicker = document.getElementById('kicker');
  kicker.style.opacity = String(k);
  kicker.style.transform = `translateY(${{(1 - k) * 14}}px)`;

  const barP = easeOut((p - 0.05) / 0.25);
  document.getElementById('bar').style.width = (180 * barP).toFixed(1) + 'px';

  document.getElementById('ring1').setAttribute('r', (220 + p * 60).toFixed(1));
  document.getElementById('ring2').setAttribute('r', (390 + p * 85).toFixed(1));
  document.getElementById('ring3').setAttribute('r', (570 + p * 110).toFixed(1));

  const lines = document.querySelectorAll('.k-line');
  lines.forEach((el, i) => {{
    const hitSec = findCueSec(el.textContent || '', wordEvents);
    const lp = hitSec !== null
      ? easeOut((tSec - hitSec) / 0.35)
      : easeOut((p - (0.12 + i * 0.16)) / 0.26);
    el.style.opacity = String(lp);
    el.style.transform = `translateY(${{(1 - lp) * 32}}px) scale(${{0.96 + lp * 0.04}})`;
  }});

  const sub = document.getElementById('sub');
  if (sub) {{
    const sp = easeOut((p - 0.56) / 0.28);
    sub.style.opacity = String(sp);
    sub.style.transform = `translateY(${{(1 - sp) * 16}}px)`;
  }}
}};
window.renderFrame(0, 0, 0, 1, []);
</script></body></html>"##
    )
}

fn encode_base64_bytes(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn load_image_data_uri(path_opt: Option<&str>) -> String {
    let Some(p_str) = path_opt.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    if p_str.starts_with("data:") || p_str.starts_with("http://") || p_str.starts_with("https://") {
        return p_str.to_string();
    }
    let p = std::path::Path::new(p_str);
    let Ok(raw) = std::fs::read(p) else {
        return String::new();
    };
    let mime = match p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    format!("data:{mime};base64,{}", encode_base64_bytes(&raw))
}

fn build_parallax_25d_html(data: &Value, bg_css: &str) -> String {
    let photo_uri = load_image_data_uri(data["photo_path"].as_str().or_else(|| data["image_path"].as_str()));
    let depth_uri = load_image_data_uri(data["depth_path"].as_str());
    let caption = escape_html(data["caption"].as_str().or_else(|| data["title"].as_str()).unwrap_or(""));
    let strength = data["strength"].as_f64().unwrap_or(0.028).clamp(0.005, 0.08);
    let caption_block = if caption.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="cap" id="cap">{caption}</div>"#)
    };

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; color: #f8fafc;
  {bg_css}
  position: relative;
}}
#glCanvas, #c2d {{ position: absolute; inset: 0; width: 1920px; height: 1080px; display: block; }}
.vignette {{
  position: absolute; inset: 0; pointer-events: none;
  background: radial-gradient(circle at 50% 45%, transparent 52%, rgba(2, 6, 14, 0.72) 100%);
}}
.cap {{
  position: absolute; left: 72px; bottom: 54px; max-width: 1200px;
  padding: 14px 24px; border-left: 5px solid #facc15;
  background: rgba(9, 13, 22, 0.78); border-radius: 0 10px 10px 0;
  font-size: 28px; font-weight: 700; color: #f8fafc; letter-spacing: 0.3px;
  opacity: 0;
}}
</style></head>
<body>
<canvas id="glCanvas" width="1920" height="1080"></canvas>
<canvas id="c2d" width="1920" height="1080" style="display:none"></canvas>
<div class="vignette"></div>
{caption_block}
<script>
const PHOTO_URI = {photo_json};
const DEPTH_URI = {depth_json};
const STRENGTH = {strength:.4};

let imgMain = new Image();
let imgDepth = new Image();
let readyMain = false;
let readyDepth = false;
imgMain.onload = () => {{ readyMain = true; }};
if (PHOTO_URI) imgMain.src = PHOTO_URI;
imgDepth.onload = () => {{ readyDepth = true; }};
if (DEPTH_URI) imgDepth.src = DEPTH_URI;

const glCanvas = document.getElementById('glCanvas');
const c2d = document.getElementById('c2d');
const gl = glCanvas.getContext('webgl', {{ preserveDrawingBuffer: true }}) || glCanvas.getContext('experimental-webgl');

let prog = null, texMain = null, texDepth = null, uOffset = null, uScale = null;
if (gl) {{
  const vsSrc = `attribute vec2 aPos; varying vec2 vUv; void main() {{ vUv = vec2((aPos.x+1.0)*0.5, 1.0-(aPos.y+1.0)*0.5); gl_Position = vec4(aPos, 0.0, 1.0); }}`;
  const fsSrc = `precision mediump float; uniform sampler2D uImg; uniform sampler2D uDepth; uniform vec2 uOffset; uniform float uScale; varying vec2 vUv;
    void main() {{
      vec2 baseUv = (vUv - 0.5) / uScale + 0.5;
      float d = texture2D(uDepth, clamp(baseUv, 0.0, 1.0)).r;
      vec2 dispUv = baseUv + (d - 0.45) * uOffset;
      vec2 clamped = clamp(dispUv, 0.002, 0.998);
      vec4 col = texture2D(uImg, clamped);
      gl_FragColor = col;
    }}`;
  const compile = (type, src) => {{ const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; }};
  prog = gl.createProgram();
  gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
  gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
  gl.linkProgram(prog);
  if (gl.getProgramParameter(prog, gl.LINK_STATUS)) {{
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, 1,1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'aPos');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    uOffset = gl.getUniformLocation(prog, 'uOffset');
    uScale = gl.getUniformLocation(prog, 'uScale');
  }} else {{
    prog = null;
  }}
}}

function ensureTextures() {{
  if (!gl || !prog || !readyMain) return false;
  const mkTex = (imgObj, unit) => {{
    const t = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, imgObj);
    return t;
  }};
  if (!texMain) {{
    texMain = mkTex(imgMain, 0);
    gl.uniform1i(gl.getUniformLocation(prog, 'uImg'), 0);
  }}
  if (!texDepth) {{
    if (readyDepth) {{
      texDepth = mkTex(imgDepth, 1);
    }} else {{
      const g = document.createElement('canvas'); g.width = 64; g.height = 64;
      const gctx = g.getContext('2d');
      const gr = gctx.createLinearGradient(0, 0, 0, 64);
      gr.addColorStop(0, '#333333'); gr.addColorStop(1, '#e6e6e6');
      gctx.fillStyle = gr; gctx.fillRect(0, 0, 64, 64);
      texDepth = mkTex(g, 1);
    }}
    gl.uniform1i(gl.getUniformLocation(prog, 'uDepth'), 1);
  }}
  return true;
}}

window.renderFrame = function(tSec, p) {{
  const ease = t => 0.5 - 0.5 * Math.cos(Math.PI * Math.max(0, Math.min(1, t)));
  const e = ease(p);
  const ox = (e - 0.5) * STRENGTH * 1.4;
  const oy = Math.sin(e * Math.PI) * STRENGTH * 0.45;
  const sc = 1.08 + e * 0.06;

  if (ensureTextures()) {{
    c2d.style.display = 'none';
    glCanvas.style.display = 'block';
    gl.viewport(0, 0, 1920, 1080);
    gl.uniform2f(uOffset, ox, oy);
    gl.uniform1f(uScale, sc);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }} else if (readyMain) {{
    glCanvas.style.display = 'none';
    c2d.style.display = 'block';
    const ctx = c2d.getContext('2d');
    ctx.clearRect(0, 0, 1920, 1080);
    const iw = imgMain.width || 1920, ih = imgMain.height || 1080;
    const fit = Math.max(1920 / iw, 1080 / ih) * sc;
    const dw = iw * fit, dh = ih * fit;
    const dx = (1920 - dw) * 0.5 - ox * 900;
    const dy = (1080 - dh) * 0.5 - oy * 500;
    ctx.drawImage(imgMain, dx, dy, dw, dh);
  }}
  const cap = document.getElementById('cap');
  if (cap) {{
    const cp = Math.min(1, p / 0.18);
    cap.style.opacity = String(cp);
    cap.style.transform = `translateY(${{(1 - cp) * 18}}px)`;
  }}
}};
window.renderFrame(0, 0);
</script></body></html>"##,
        photo_json = serde_json::to_string(&photo_uri).unwrap_or_else(|_| "\"\"".into()),
        depth_json = serde_json::to_string(&depth_uri).unwrap_or_else(|_| "\"\"".into()),
    )
}

fn build_archival_frame_html(data: &Value, bg_css: &str) -> String {
    let photo_uri = load_image_data_uri(data["photo_path"].as_str().or_else(|| data["image_path"].as_str()));
    let title = escape_html(data["title"].as_str().unwrap_or("ARCHIVAL RECORD"));
    let date = escape_html(data["date"].as_str().unwrap_or("ARCHIVE"));
    let source = escape_html(data["source"].as_str().unwrap_or("CINECORE VAULT"));
    let style_mode = data["style"].as_str().unwrap_or("glass_pillarbox").to_ascii_lowercase();
    let is_crt = style_mode.contains("crt");
    let crt_overlay = if is_crt {
        r#"<div class="crt-scan"></div>"#
    } else {
        ""
    };
    let bezel_cls = if is_crt { "frame-box crt" } else { "frame-box glass" };

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; color: #f8fafc;
  {bg_css}
  position: relative; display: flex; align-items: center; justify-content: center;
}}
.bg-blur {{
  position: absolute; inset: -60px;
  background-size: cover; background-position: center;
  filter: blur(36px) brightness(0.32) saturate(1.15);
  transform: scale(1.12);
}}
.crt-scan {{
  position: absolute; inset: 0; pointer-events: none; z-index: 4;
  background: repeating-linear-gradient(0deg, rgba(0,0,0,0.22) 0px, rgba(0,0,0,0.22) 2px, transparent 2px, transparent 5px);
}}
.stage {{
  position: relative; z-index: 2; width: 1720px; height: 920px;
  display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 24px;
}}
.frame-box {{
  position: relative; height: 760px; max-width: 1560px; padding: 18px;
  border-radius: 20px; background: rgba(15, 23, 42, 0.78);
  border: 2px solid rgba(148, 163, 184, 0.35);
  box-shadow: 0 36px 90px rgba(0,0,0,0.72);
  display: flex; align-items: center; justify-content: center; overflow: hidden;
}}
.frame-box.crt {{
  border: 8px solid #1e293b; border-radius: 34px;
  box-shadow: 0 0 0 2px rgba(56,189,248,0.25), 0 40px 100px rgba(0,0,0,0.85);
}}
.main-img {{ max-height: 720px; max-width: 1500px; border-radius: 10px; object-fit: contain; }}
.meta-bar {{
  width: 1320px; display: flex; justify-content: space-between; align-items: center;
  padding: 16px 28px; border-radius: 14px;
  background: rgba(15, 23, 42, 0.88); border: 1px solid rgba(250, 204, 21, 0.35);
}}
.badge {{
  font-size: 18px; font-weight: 800; letter-spacing: 3px; color: #facc15;
  text-transform: uppercase;
}}
.ttl {{ font-size: 28px; font-weight: 700; color: #f8fafc; }}
.src {{ font-size: 20px; color: #94a3b8; font-weight: 600; }}
</style></head>
<body>
<div class="bg-blur" id="bgBlur"></div>
{crt_overlay}
<div class="stage">
  <div class="{bezel_cls}" id="fbox">
    <img class="main-img" id="mainImg" alt="">
  </div>
  <div class="meta-bar" id="meta">
    <span class="badge">{date}</span>
    <span class="ttl">{title}</span>
    <span class="src">{source}</span>
  </div>
</div>
<script>
const URI = {uri_json};
if (URI) {{
  document.getElementById('bgBlur').style.backgroundImage = `url("${{URI}}")`;
  document.getElementById('mainImg').src = URI;
}}
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const intro = easeOut(p / 0.20);
  const fbox = document.getElementById('fbox');
  fbox.style.opacity = String(intro);
  const creep = 0.96 + intro * 0.04 + p * 0.02;
  fbox.style.transform = `scale(${{creep.toFixed(4)}})`;
  document.getElementById('bgBlur').style.transform = `scale(${{(1.12 + p * 0.06).toFixed(4)}})`;
  const meta = document.getElementById('meta');
  meta.style.opacity = String(easeOut((p - 0.10) / 0.25));
}};
window.renderFrame(0, 0);
</script></body></html>"##,
        uri_json = serde_json::to_string(&photo_uri).unwrap_or_else(|_| "\"\"".into()),
    )
}

fn build_split_diptych_html(data: &Value, bg_css: &str) -> String {
    let left_uri = load_image_data_uri(data["left_photo_path"].as_str().or_else(|| data["left_image"].as_str()));
    let right_uri = load_image_data_uri(data["right_photo_path"].as_str().or_else(|| data["right_image"].as_str()));
    let title = escape_html(data["title"].as_str().unwrap_or("VISUAL COMPARISON"));
    let left_lbl = escape_html(data["left_label"].as_str().unwrap_or("THEN"));
    let right_lbl = escape_html(data["right_label"].as_str().unwrap_or("NOW"));

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; color: #f8fafc;
  {bg_css}
  display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 30px;
}}
.title {{ font-size: 46px; font-weight: 800; letter-spacing: 1px; color: #f8fafc; }}
.row {{ display: grid; grid-template-columns: 780px 780px; gap: 36px; }}
.pane {{
  position: relative; height: 740px; border-radius: 20px; overflow: hidden;
  border: 2px solid rgba(56,189,248,0.45); background: #0b1220; opacity: 0;
  box-shadow: 0 32px 80px rgba(0,0,0,0.65);
}}
.pane.right {{ border-color: rgba(250,204,21,0.65); }}
.pane img {{ width: 100%; height: 100%; object-fit: cover; }}
.tag {{
  position: absolute; top: 24px; left: 24px; padding: 10px 22px; border-radius: 999px;
  font-size: 22px; font-weight: 800; letter-spacing: 3px;
  background: rgba(15,23,42,0.88); color: #38bdf8; border: 1.5px solid #38bdf8;
}}
.pane.right .tag {{ color: #facc15; border-color: #facc15; }}
</style></head>
<body>
<div class="title" id="ttl">{title}</div>
<div class="row">
  <div class="pane left" id="pL"><img id="imgL" alt=""><div class="tag">{left_lbl}</div></div>
  <div class="pane right" id="pR"><img id="imgR" alt=""><div class="tag">{right_lbl}</div></div>
</div>
<script>
const L_URI = {l_json};
const R_URI = {r_json};
if (L_URI) document.getElementById('imgL').src = L_URI;
if (R_URI) document.getElementById('imgR').src = R_URI;
const easeOut = t => 1 - Math.pow(1 - Math.max(0, Math.min(1, t)), 3);
window.renderFrame = function(tSec, p) {{
  const l = easeOut(p / 0.28);
  const r = easeOut((p - 0.14) / 0.28);
  const pL = document.getElementById('pL');
  const pR = document.getElementById('pR');
  pL.style.opacity = String(l);
  pL.style.transform = `translateX(${{(1 - l) * -50}}px)`;
  pR.style.opacity = String(r);
  pR.style.transform = `translateX(${{(1 - r) * 50}}px)`;
}};
window.renderFrame(0, 0);
</script></body></html>"##,
        l_json = serde_json::to_string(&left_uri).unwrap_or_else(|_| "\"\"".into()),
        r_json = serde_json::to_string(&right_uri).unwrap_or_else(|_| "\"\"".into()),
    )
}

fn build_tracked_callout_html(data: &Value, bg_css: &str) -> String {
    let label = escape_html(data["label"].as_str().unwrap_or("TARGET LOCKED"));
    let sublabel = escape_html(data["sublabel"].as_str().unwrap_or("SAM2 TRACKING"));
    let accent = escape_html(data["accent"].as_str().unwrap_or("#38bdf8"));

    let frames_val: Value = if data["frames"].is_array() {
        data["frames"].clone()
    } else if let Some(tp) = data["track_boxes_path"].as_str() {
        std::fs::read_to_string(tp)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("frames").cloned())
            .unwrap_or_else(|| serde_json::json!([{"idx":0,"bbox":[0.35,0.25,0.28,0.42],"cx":0.49,"cy":0.46}]))
    } else {
        serde_json::json!([{"idx":0,"bbox":[0.35,0.25,0.28,0.42],"cx":0.49,"cy":0.46}])
    };
    let frames_json = serde_json::to_string(&frames_val).unwrap_or_else(|_| "[]".into());

    format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<style>
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
body {{
  width: 1920px; height: 1080px; overflow: hidden;
  font-family: 'Segoe UI', 'Microsoft YaHei', 'Noto Sans', sans-serif; color: #f8fafc;
  {bg_css}
  position: relative;
}}
svg {{ position: absolute; inset: 0; width: 1920px; height: 1080px; }}
.tag-box {{
  position: absolute; min-width: 240px; max-width: 440px;
  padding: 14px 22px; border-radius: 12px;
  background: rgba(9, 14, 26, 0.88);
  border: 2px solid {accent};
  box-shadow: 0 20px 50px rgba(0,0,0,0.65);
  opacity: 0;
}}
.tag-sub {{ font-size: 14px; font-weight: 800; letter-spacing: 2.5px; color: {accent}; text-transform: uppercase; }}
.tag-lbl {{ font-size: 28px; font-weight: 800; color: #f8fafc; margin-top: 3px; }}
</style></head>
<body>
<svg viewBox="0 0 1920 1080">
  <g id="reticle" stroke="{accent}" stroke-width="4" fill="none" stroke-linecap="round">
    <path id="cTL" /><path id="cTR" /><path id="cBL" /><path id="cBR" />
  </g>
  <line id="leader" x1="0" y1="0" x2="0" y2="0" stroke="#facc15" stroke-width="3" stroke-dasharray="6 4" />
  <circle id="dot" cx="960" cy="540" r="8" fill="#facc15" />
</svg>
<div class="tag-box" id="tagBox">
  <div class="tag-sub">{sublabel}</div>
  <div class="tag-lbl">{label}</div>
</div>
<script>
const FRAMES = {frames_json};
const lerp = (a, b, t) => a + (b - a) * t;
window.renderFrame = function(tSec, p) {{
  if (!FRAMES.length) return;
  const pos = Math.max(0, Math.min(1, p)) * (FRAMES.length - 1);
  const i0 = Math.floor(pos);
  const i1 = Math.min(FRAMES.length - 1, i0 + 1);
  const f = pos - i0;
  const a = FRAMES[i0], b = FRAMES[i1];
  const ba = a.bbox || [0.35,0.25,0.28,0.42], bb = b.bbox || ba;
  const bx = lerp(ba[0], bb[0], f) * 1920;
  const by = lerp(ba[1], bb[1], f) * 1080;
  const bw = Math.max(80, lerp(ba[2], bb[2], f) * 1920);
  const bh = Math.max(80, lerp(ba[3], bb[3], f) * 1080);
  const cx = lerp(a.cx || (ba[0]+ba[2]*0.5), b.cx || (bb[0]+bb[2]*0.5), f) * 1920;
  const cy = lerp(a.cy || (ba[1]+ba[3]*0.5), b.cy || (bb[1]+bb[3]*0.5), f) * 1080;
  const L = Math.max(20, Math.min(48, Math.min(bw, bh) * 0.25));
  const x2 = bx + bw, y2 = by + bh;
  document.getElementById('cTL').setAttribute('d', `M ${{bx}} ${{by+L}} L ${{bx}} ${{by}} L ${{bx+L}} ${{by}}`);
  document.getElementById('cTR').setAttribute('d', `M ${{x2-L}} ${{by}} L ${{x2}} ${{by}} L ${{x2}} ${{by+L}}`);
  document.getElementById('cBL').setAttribute('d', `M ${{bx}} ${{y2-L}} L ${{bx}} ${{y2}} L ${{bx+L}} ${{y2}}`);
  document.getElementById('cBR').setAttribute('d', `M ${{x2-L}} ${{y2}} L ${{x2}} ${{y2}} L ${{x2}} ${{y2-L}}`);
  document.getElementById('dot').setAttribute('cx', cx.toFixed(1));
  document.getElementById('dot').setAttribute('cy', cy.toFixed(1));

  const onLeft = x2 > 1440;
  const tx = onLeft ? Math.max(40, bx - 360) : Math.min(1440, x2 + 52);
  const ty = Math.max(48, Math.min(920, by));
  const anchorX = onLeft ? (tx + 280) : tx;
  const leader = document.getElementById('leader');
  leader.setAttribute('x1', cx.toFixed(1));
  leader.setAttribute('y1', cy.toFixed(1));
  leader.setAttribute('x2', anchorX.toFixed(1));
  leader.setAttribute('y2', (ty + 32).toFixed(1));

  const tb = document.getElementById('tagBox');
  tb.style.left = `${{tx.toFixed(1)}}px`;
  tb.style.top = `${{ty.toFixed(1)}}px`;
  tb.style.opacity = String(Math.min(1, p / 0.14));
}};
window.renderFrame(0, 0);
</script></body></html>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_route_normalizes_pixel_coords_and_stat_bar_supports_prefix_unit() {
        let map_data = serde_json::json!({
            "title": "Test Route",
            "stops": [
                { "label": "Stop A", "x": 420, "y": 280, "accent": "#38bdf8" },
                { "label": "Stop B", "x": 580, "y": 170, "accent": "#f59e0b" },
                { "label": "Stop C", "x": 150, "y": 465, "accent": "#ef4444" }
            ]
        });
        let html = render_template_html("map_route", &map_data, false).unwrap();
        assert!(html.contains("Stop A"));
        assert!(html.contains("#ef4444"));
        // Auto-normalized coordinates shouldn't all pile on top of 94% right edge
        assert!(!html.contains("left:94.00%;"));

        let stat_data = serde_json::json!({
            "title": "Footprint",
            "unit": "K",
            "bars": [
                { "label": "Area", "value": 120, "unit": "K km2", "accent": "#38bdf8" },
                { "label": "Cost", "value": 150, "prefix": "$", "unit": "M", "accent": "#ef4444" }
            ]
        });
        let shtml = render_template_html("stat_bar", &stat_data, false).unwrap();
        assert!(shtml.contains("120K km2"));
        assert!(shtml.contains("$150M"));
        assert!(shtml.contains("#ef4444"));
        assert!(shtml.contains("wordEvents"));

        let hl_html = render_template_html(
            "headline_card",
            &serde_json::json!({ "headline": "1997 release shattered records", "highlight": "1997" }),
            false,
        )
        .unwrap();
        assert!(hl_html.contains("data-hl=\"1997\""));
        assert!(hl_html.contains("wordEvents"));

        let km_html = render_template_html(
            "kinetic_metaphor",
            &serde_json::json!({ "lines": ["FIRST LINE", "SECOND LINE"] }),
            false,
        )
        .unwrap();
        assert!(km_html.contains("wordEvents"));
    }

    #[test]
    fn word_event_serde_roundtrip() {
        use crate::html_renderer::{HtmlRenderOptions, WordEvent};
        let opts = HtmlRenderOptions {
            word_events: vec![WordEvent { word: "1997".into(), start_ms: 1320, end_ms: 1650 }],
            ..Default::default()
        };
        let s = serde_json::to_string(&opts).unwrap();
        let back: HtmlRenderOptions = serde_json::from_str(&s).unwrap();
        assert_eq!(back.word_events.len(), 1);
        assert_eq!(back.word_events[0].start_ms, 1320);
    }

    #[test]
    fn test_v7_cinematic_templates_render_html() {
        let p25 = render_template_html(
            "parallax_25d",
            &serde_json::json!({
                "caption": "MH370 DEBRIS",
                "subcaption": "REUNION ISLAND 2015",
                "motion": "orbit"
            }),
            false,
        )
        .unwrap();
        assert!(p25.contains("window.renderFrame"));
        assert!(p25.contains("MH370 DEBRIS"));

        let crt = render_template_html(
            "archival_frame",
            &serde_json::json!({
                "style": "archival_crt",
                "title": "1997 BROADCAST",
                "source": "ARCHIVAL TAPE"
            }),
            false,
        )
        .unwrap();
        assert!(crt.contains("window.renderFrame"));
        assert!(crt.contains("frame-box crt"));
        assert!(crt.contains("crt-scan"));

        let glass = render_template_html(
            "archival_frame",
            &serde_json::json!({
                "style": "glass_pillarbox",
                "title": "VERTICAL CLIP",
                "source": "FIELD CAM"
            }),
            false,
        )
        .unwrap();
        assert!(glass.contains("window.renderFrame"));
        assert!(glass.contains("VERTICAL CLIP"));

        let diptych = render_template_html(
            "split_diptych",
            &serde_json::json!({
                "left_label": "OFFICIAL STATEMENT",
                "right_label": "RADAR LOG",
                "title": "TIMELINE DISCREPANCY"
            }),
            false,
        )
        .unwrap();
        assert!(diptych.contains("window.renderFrame"));
        assert!(diptych.contains("TIMELINE DISCREPANCY"));
    }

    #[test]
    fn test_tracked_callout_template_renders_valid_html() {
        let html = render_template_html(
            "tracked_callout",
            &serde_json::json!({
                "label": "RADAR ECHO",
                "sublabel": "SAM2 TRACK",
                "accent": "#38bdf8",
                "frames": [
                    { "t_s": 0.0, "bbox": [0.30, 0.25, 0.20, 0.35], "cx": 0.40, "cy": 0.42 },
                    { "t_s": 1.0, "bbox": [0.38, 0.27, 0.20, 0.35], "cx": 0.48, "cy": 0.44 }
                ]
            }),
            true,
        )
        .unwrap();
        assert!(html.contains("window.renderFrame"));
        assert!(html.contains("RADAR ECHO"));
        assert!(html.contains("background: transparent;"));
        assert!(html.contains("cTL"));
    }

    #[test]
    fn test_v9_pro_2d_overlays_themes_and_aspects() {
        for theme in ["editorial_dark", "paper_archive", "high_energy"] {
            for aspect in ["16:9", "9:16"] {
                let cap = render_template_html(
                    "kinetic_caption",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "style": "pop_highlight",
                        "text": "Tín hiệu radar biến mất trên Biển Đông"
                    }),
                    true,
                )
                .unwrap();
                assert!(cap.contains("window.renderFrame"));
                assert!(cap.contains("Biển Đông"));
                assert!(cap.contains("background: transparent;"));

                let l3 = render_template_html(
                    "lower_third_pro",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "badge": "CHƯƠNG 1",
                        "title": "ĐÊM ĐỊNH MỆNH",
                        "subtitle": "Kuala Lumpur • 00:41 AM"
                    }),
                    true,
                )
                .unwrap();
                assert!(l3.contains("ĐÊM ĐỊNH MỆNH"));

                let ann = render_template_html(
                    "svg_annotator",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "shapes": [{ "kind": "circle", "x": 0.4, "y": 0.4, "w": 0.2, "h": 0.2, "label": "VỊ TRÍ CUỐI" }]
                    }),
                    true,
                )
                .unwrap();
                assert!(ann.contains("VỊ TRÍ CUỐI"));
                assert!(ann.contains("stroke-dashoffset"));

                let doc = render_template_html(
                    "highlighter_doc",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "headline": "Báo cáo mật",
                        "excerpt": "Dữ liệu vệ tinh Inmarsat ghi nhận tín hiệu bắt tay cuối cùng.",
                        "highlight": "tín hiệu bắt tay cuối cùng",
                        "stamp": "VERIFIED"
                    }),
                    true,
                )
                .unwrap();
                assert!(doc.contains("hlMark"));
                assert!(doc.contains("VERIFIED"));

                let cnt = render_template_html(
                    "counter_ticker",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "label": "ĐỘ SÂU ĐÁY BIỂN",
                        "from": 0,
                        "to": 4500,
                        "suffix": "m",
                        "delta": "+4.5 KM"
                    }),
                    true,
                )
                .unwrap();
                assert!(cnt.contains("ĐỘ SÂU ĐÁY BIỂN"));
                assert!(cnt.contains("+4.5 KM"));

                let chat = render_template_html(
                    "chat_social_card",
                    &serde_json::json!({
                        "theme": theme,
                        "aspect": aspect,
                        "variant": "chat"
                    }),
                    true,
                )
                .unwrap();
                assert!(chat.contains("MH370 Cockpit"));
            }
        }
    }
}

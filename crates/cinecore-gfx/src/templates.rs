use anyhow::{bail, Result};
use serde_json::Value;

// Single-pass replacement prevents one caption from expanding another placeholder.
fn populate(html: &str, fields: &[(&str, String)]) -> String {
    let mut rest = html;
    let mut output = String::with_capacity(html.len());
    while let Some((before, tail)) = rest.split_once("[[") {
        let Some((name, next)) = tail.split_once("]]") else {
            break;
        };
        output.push_str(before);
        if let Some((_, value)) = fields.iter().find(|(k, _)| *k == name) {
            output.push_str(value);
        } else {
            output.push_str("[[");
            output.push_str(name);
            output.push_str("]]");
        }
        rest = next;
    }
    output.push_str(rest);
    output
}

macro_rules! asset {
    ($name:literal, $($field:expr),* $(,)?) => {{
        let dir=std::env::var_os("CINECORE_GFX_DIR").map(std::path::PathBuf::from)
            .unwrap_or_else(|| "assets/gfx_templates".into());
        let source=std::fs::read_to_string(dir.join(concat!($name,".html")));
        populate(source.as_deref().unwrap_or(include_str!(concat!("../../../assets/gfx_templates/",$name,".html"))), &[$($field),*])
    }}
}

fn js_data(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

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

/// Highlight the matched phrase while escaping each untrusted text fragment.
fn highlight_phrase_html(raw: &str, phrase: &str) -> (String, bool) {
    if let Some((s, e)) = find_case_insensitive_span(raw, phrase) {
        let out = asset!(
            "fragments/highlight",
            ("before", escape_html(&raw[..s])),
            ("phrase", escape_html(&raw[s..e])),
            ("after", escape_html(&raw[e..]))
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
        "titlecard_reveal" | "title_reveal" => Ok(asset!("titlecard_reveal",
            ("bg_css",bg_css.into()),("title",escape_html(data["title"].as_str().unwrap_or("CHAPTER ONE"))),
            ("kicker",escape_html(data["kicker"].as_str().unwrap_or("CINECORE / 01"))),
            ("subtitle",escape_html(data["subtitle"].as_str().unwrap_or(""))))),
        "2d_cutout_collage" | "cutout_collage" => {
            let photo = load_image_data_uri(data["cutout_path"].as_str());
            if !photo.starts_with("data:image/png;") {bail!("cutout_path must refer to a local PNG");}
            let cap_raw = data["caption"]
                .as_str()
                .or_else(|| data["badge"].as_str())
                .unwrap_or("01 / SUBJECT");
            Ok(asset!("cutout_collage",("photo",photo),("bg_css",bg_css.into()),
                ("title",escape_html(data["title"].as_str().unwrap_or("FIELD NOTES"))),
                ("caption",escape_html(cap_raw)),
                ("subtitle",escape_html(data["subtitle"].as_str().unwrap_or(""))),
                ("quote",escape_html(data["quote"].as_str().unwrap_or("")))))
        }
        "caption_skin" | "karaoke" => Ok(asset!("caption_skin",("data",js_data(data)),("bg_css",bg_css.into()))),
        "stat_bar" | "stats" | "chart" => Ok(build_stat_bar_html(data, bg_css)),
        "timeline" => Ok(build_timeline_html(data, bg_css)),
        "quote_card" | "quote" => Ok(build_quote_card_html(data, bg_css)),
        "comparison" | "vs" => Ok(build_comparison_html(data, bg_css)),
        "map_flight_route" | "map_route" | "map" | "route" => Ok(build_map_route_html(data, bg_css)),
        "evidence_highlight" | "headline_card" | "headline" | "news_card" | "evidence" => {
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
        "kinetic_caption" | "caption_pro" => {
            Ok(crate::pro_overlays::build_kinetic_caption_html(data, bg_css))
        }
        "lower_third_pro" | "lower_third" | "l3" => {
            Ok(crate::pro_overlays::build_lower_third_pro_html(data, bg_css))
        }
        "svg_annotator" | "annotator" | "circle_arrow" => {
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
    let subtitle = escape_html(
        data["subtitle"]
            .as_str()
            .unwrap_or("Verified Comparative Metric"),
    );
    let source = escape_html(data["source"].as_str().unwrap_or("CINECORE DATA DESK"));
    let unit = escape_html(data["unit"].as_str().unwrap_or(""));

    let default_bars = serde_json::json!([
        { "label": "2018 Baseline", "value": 34, "accent": false },
        { "label": "2022 Surge", "value": 68, "accent": false },
        { "label": "2026 Peak", "value": 94, "accent": true }
    ]);
    let bars = data["bars"]
        .as_array()
        .unwrap_or_else(|| default_bars.as_array().unwrap());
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
            Some(hex)
                if hex.len() == 7
                    && hex.starts_with('#')
                    && hex[1..].bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                let hex_clean = escape_html(hex);
                asset!("fragments/bar_fill", ("hex_clean", hex_clean.to_string()))
            }
            _ => String::new(),
        };
        let is_int = (val.fract()).abs() < 0.01;
        let val_fmt = if is_int {
            format!("{row_prefix}{}{row_unit}", val.round() as i64)
        } else {
            format!("{row_prefix}{val:.1}{row_unit}")
        };
        rows_html.push_str(&asset!(
            "fragments/bar_row",
            ("idx", idx.to_string()),
            ("pct", format!("{pct:.2}")),
            ("val", format!("{val:.4}")),
            ("is_int", is_int.to_string()),
            ("row_prefix", row_prefix.to_string()),
            ("row_unit", row_unit.to_string()),
            ("lbl", lbl.to_string()),
            (
                "cls",
                if is_acc {
                    "accent".into()
                } else {
                    String::new()
                }
            ),
            ("fill_style", fill_style.to_string()),
            ("val_fmt", val_fmt.to_string())
        ));
    }

    asset!(
        "stat_bar",
        ("bg_css", bg_css.to_string()),
        ("title", title.to_string()),
        ("subtitle", subtitle.to_string()),
        ("rows_html", rows_html.to_string()),
        ("source", source.to_string())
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
        nodes_html.push_str(&asset!(
            "fragments/timeline_node",
            ("i", i.to_string()),
            ("x_pct", format!("{x_pct:.2}")),
            ("yr", yr.to_string()),
            ("lb", lb.to_string())
        ));
    }
    asset!(
        "timeline",
        ("bg_css", bg_css.to_string()),
        ("title", title.to_string()),
        ("nodes_html", nodes_html.to_string())
    )
}

fn build_quote_card_html(data: &Value, bg_css: &str) -> String {
    let quote = escape_html(
        data["quote"]
            .as_str()
            .unwrap_or("Every number tells a human story."),
    );
    let author = escape_html(data["author"].as_str().unwrap_or("Documented Record"));
    let outlet = escape_html(data["outlet"].as_str().unwrap_or("ARCHIVE EVIDENCE"));
    asset!(
        "quote_card",
        ("bg_css", bg_css.to_string()),
        ("outlet", outlet.to_string()),
        ("quote", quote.to_string()),
        ("author", author.to_string())
    )
}

fn build_comparison_html(data: &Value, bg_css: &str) -> String {
    let title = escape_html(data["title"].as_str().unwrap_or("HEAD-TO-HEAD COMPARISON"));
    let left_label = escape_html(data["left_label"].as_str().unwrap_or("BEFORE"));
    let left_val = escape_html(data["left_value"].as_str().unwrap_or("12%"));
    let right_label = escape_html(data["right_label"].as_str().unwrap_or("AFTER"));
    let right_val = escape_html(data["right_value"].as_str().unwrap_or("91%"));
    asset!(
        "comparison",
        ("bg_css", bg_css.to_string()),
        ("title", title.to_string()),
        ("left_label", left_label.to_string()),
        ("left_val", left_val.to_string()),
        ("right_label", right_label.to_string()),
        ("right_val", right_val.to_string())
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
            Some(hex)
                if hex.len() == 7
                    && hex.starts_with('#')
                    && hex[1..].bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                escape_html(hex)
            }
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
        let cls = if *acc {
            "stop-card accent"
        } else {
            "stop-card"
        };
        let pos_cls = if place_above { "above" } else { "below" };
        let sub_html = if sub.is_empty() {
            String::new()
        } else {
            asset!("fragments/map_sub", ("sub", sub.to_string()))
        };

        markers_svg.push_str(&asset!(
            "fragments/map_pin",
            ("idx", idx.to_string()),
            ("px", format!("{px:.1}")),
            ("py", format!("{py:.1}")),
            ("color", color.to_string())
        ));

        cards_html.push_str(&asset!(
            "fragments/map_stop",
            ("cls", cls.to_string()),
            ("pos_cls", pos_cls.to_string()),
            ("idx", idx.to_string()),
            ("left_pct", format!("{left_pct:.2}")),
            ("top_pct", format!("{top_pct:.2}")),
            ("color", color.to_string()),
            ("number", (idx + 1).to_string()),
            ("lbl", lbl.to_string()),
            ("sub_html", sub_html.to_string())
        ));
    }

    let cx = pts.iter().map(|p| p.0).sum::<f64>() / (pts.len().max(1) as f64);
    let cy = pts.iter().map(|p| p.1).sum::<f64>() / (pts.len().max(1) as f64);

    asset!(
        "map_route",
        ("bg_css", bg_css.to_string()),
        ("eyebrow", eyebrow.to_string()),
        ("title", title.to_string()),
        ("subtitle", subtitle.to_string()),
        ("stop_count", stop_count.to_string()),
        ("cx", format!("{cx:.1}")),
        ("cy", format!("{cy:.1}")),
        ("svg_path", svg_path.to_string()),
        ("markers_svg", markers_svg.to_string()),
        ("cards_html", cards_html.to_string()),
        ("source", source.to_string())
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
        headline_html = asset!(
            "fragments/highlight",
            ("before", String::new()),
            ("phrase", escape_html(headline_raw)),
            ("after", String::new())
        );
    }
    let snippet_block = if snippet_raw.trim().is_empty() {
        String::new()
    } else {
        asset!(
            "fragments/evidence_snippet",
            ("snippet_html", snippet_html.to_string())
        )
    };

    let phrase_attr = escape_html(phrase);
    asset!(
        "headline_card",
        ("bg_css", bg_css.to_string()),
        ("phrase_attr", phrase_attr.to_string()),
        ("outlet", outlet.to_string()),
        ("date", date.to_string()),
        ("badge", badge.to_string()),
        ("headline_html", headline_html.to_string()),
        ("snippet_block", snippet_block.to_string())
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
        let cls = if i == emph_idx {
            "k-line emph"
        } else {
            "k-line"
        };
        lines_html.push_str(&asset!(
            "fragments/kinetic_line",
            ("cls", cls.to_string()),
            ("i", i.to_string()),
            ("line", escape_html(ln))
        ));
    }
    let sub_html = if subtext.is_empty() {
        String::new()
    } else {
        asset!("fragments/kinetic_sub", ("subtext", subtext.to_string()))
    };

    asset!(
        "kinetic_metaphor",
        ("bg_css", bg_css.to_string()),
        ("accent_hex", accent_hex.to_string()),
        ("font_px", font_px.to_string()),
        ("kicker", kicker.to_string()),
        ("lines_html", lines_html.to_string()),
        ("sub_html", sub_html.to_string())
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
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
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
    let mime = match p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    format!("data:{mime};base64,{}", encode_base64_bytes(&raw))
}

fn build_parallax_25d_html(data: &Value, bg_css: &str) -> String {
    let photo_uri = load_image_data_uri(
        data["photo_path"]
            .as_str()
            .or_else(|| data["image_path"].as_str()),
    );
    let depth_uri = load_image_data_uri(data["depth_path"].as_str());
    let caption = escape_html(
        data["caption"]
            .as_str()
            .or_else(|| data["title"].as_str())
            .unwrap_or(""),
    );
    let strength = data["strength"]
        .as_f64()
        .unwrap_or(0.028)
        .clamp(0.005, 0.08);
    let caption_block = if caption.is_empty() {
        String::new()
    } else {
        asset!(
            "fragments/parallax_caption",
            ("caption", caption.to_string())
        )
    };

    asset!(
        "parallax_25d",
        ("bg_css", bg_css.to_string()),
        ("caption_block", caption_block.to_string()),
        (
            "photo_json",
            serde_json::to_string(&photo_uri).unwrap_or_else(|_| "\"\"".into())
        ),
        (
            "depth_json",
            serde_json::to_string(&depth_uri).unwrap_or_else(|_| "\"\"".into())
        ),
        ("strength", format!("{strength:.4}"))
    )
}

fn build_archival_frame_html(data: &Value, bg_css: &str) -> String {
    let photo_uri = load_image_data_uri(
        data["photo_path"]
            .as_str()
            .or_else(|| data["image_path"].as_str()),
    );
    let title = escape_html(data["title"].as_str().unwrap_or("ARCHIVAL RECORD"));
    let date = escape_html(data["date"].as_str().unwrap_or("ARCHIVE"));
    let source = escape_html(data["source"].as_str().unwrap_or("CINECORE VAULT"));
    let style_mode = data["style"]
        .as_str()
        .unwrap_or("glass_pillarbox")
        .to_ascii_lowercase();
    let is_crt = style_mode.contains("crt");
    let crt_overlay = if is_crt {
        asset!("fragments/scan",)
    } else {
        String::new()
    };
    let bezel_cls = if is_crt {
        "frame-box crt"
    } else {
        "frame-box glass"
    };

    asset!(
        "archival_frame",
        ("bg_css", bg_css.to_string()),
        ("crt_overlay", crt_overlay.to_string()),
        ("stamp", escape_html(data["stamp"].as_str().unwrap_or(""))),
        ("bezel_cls", bezel_cls.to_string()),
        ("date", date.to_string()),
        ("title", title.to_string()),
        ("source", source.to_string()),
        (
            "uri_json",
            serde_json::to_string(&photo_uri).unwrap_or_else(|_| "\"\"".into())
        )
    )
}

fn build_split_diptych_html(data: &Value, bg_css: &str) -> String {
    let left_uri = load_image_data_uri(
        data["left_photo_path"]
            .as_str()
            .or_else(|| data["left_image"].as_str()),
    );
    let right_uri = load_image_data_uri(
        data["right_photo_path"]
            .as_str()
            .or_else(|| data["right_image"].as_str()),
    );
    let title = escape_html(data["title"].as_str().unwrap_or("VISUAL COMPARISON"));
    let left_lbl = escape_html(data["left_label"].as_str().unwrap_or("THEN"));
    let right_lbl = escape_html(data["right_label"].as_str().unwrap_or("NOW"));

    asset!(
        "split_diptych",
        ("bg_css", bg_css.to_string()),
        ("title", title.to_string()),
        (
            "year_start",
            data["year_start"].as_i64().unwrap_or(0).to_string()
        ),
        (
            "year_end",
            data["year_end"].as_i64().unwrap_or(0).to_string()
        ),
        ("left_lbl", left_lbl.to_string()),
        ("right_lbl", right_lbl.to_string()),
        (
            "l_json",
            serde_json::to_string(&left_uri).unwrap_or_else(|_| "\"\"".into())
        ),
        (
            "r_json",
            serde_json::to_string(&right_uri).unwrap_or_else(|_| "\"\"".into())
        )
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
            .unwrap_or_else(
                || serde_json::json!([{"idx":0,"bbox":[0.35,0.25,0.28,0.42],"cx":0.49,"cy":0.46}]),
            )
    } else {
        serde_json::json!([{"idx":0,"bbox":[0.35,0.25,0.28,0.42],"cx":0.49,"cy":0.46}])
    };
    let frames_json = serde_json::to_string(&frames_val).unwrap_or_else(|_| "[]".into());

    asset!(
        "tracked_callout",
        ("bg_css", bg_css.to_string()),
        ("accent", accent.to_string()),
        ("sublabel", sublabel.to_string()),
        ("label", label.to_string()),
        ("frames_json", frames_json.replace('<', "\\u003c"))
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
            word_events: vec![WordEvent {
                word: "1997".into(),
                start_ms: 1320,
                end_ms: 1650,
            }],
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

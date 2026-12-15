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

pub(crate) fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn is_vertical_aspect(data: &Value) -> bool {
    let a = data["aspect"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    a == "9:16" || a == "vertical" || a == "shorts" || a == "portrait"
}

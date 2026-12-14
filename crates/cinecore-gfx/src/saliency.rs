use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct FocalPoint {
    pub x: f32,
    pub y: f32,
    pub skin_confidence: f32,
}

impl Default for FocalPoint {
    fn default() -> Self {
        Self {
            x: 0.5,
            y: 0.5,
            skin_confidence: 0.0,
        }
    }
}

/// Pure-Rust subject/portrait focal point detector via FFmpeg raw RGB24 pipe.
/// Prioritizes upper-frame YCbCr skin-tone clusters (to keep faces/heads uncropped),
/// falling back to Sobel edge + luminance contrast saliency.
pub fn detect_image_focal_point(media_path: &Path) -> Result<FocalPoint> {
    if !media_path.is_file() {
        bail!("Media file missing for focal point detection: {}", media_path.display());
    }
    const W: usize = 160;
    const H: usize = 90;
    let out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
        ])
        .arg(media_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=160:90:flags=bilinear",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .context("Failed to execute ffmpeg for focal point analysis")?;

    if !out.status.success() || out.stdout.len() < W * H * 3 {
        return Ok(FocalPoint::default());
    }
    Ok(compute_focal_point_from_rgb(&out.stdout[..W * H * 3], W, H))
}

pub fn compute_focal_point_from_rgb(rgb: &[u8], w: usize, h: usize) -> FocalPoint {
    if w < 4 || h < 4 || rgb.len() < w * h * 3 {
        return FocalPoint::default();
    }

    let mut skin_w_sum = 0.0f64;
    let mut skin_x_sum = 0.0f64;
    let mut skin_y_sum = 0.0f64;
    let mut skin_pixels = 0usize;

    let mut luma = vec![0.0f32; w * h];

    for y in 0..h {
        let ny = (y as f64 + 0.5) / h as f64;
        for x in 0..w {
            let nx = (x as f64 + 0.5) / w as f64;
            let idx = (y * w + x) * 3;
            let r = rgb[idx] as f64;
            let g = rgb[idx + 1] as f64;
            let b = rgb[idx + 2] as f64;

            let y_val = 0.299 * r + 0.587 * g + 0.114 * b;
            luma[y * w + x] = y_val as f32;

            // Ignore extreme 4% outer border noise
            if !(0.04..=0.96).contains(&nx) || !(0.04..=0.92).contains(&ny) {
                continue;
            }

            let cb = 128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b;
            let cr = 128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b;

            let is_skin = y_val > 55.0
                && (77.0..=127.0).contains(&cb)
                && (133.0..=173.0).contains(&cr)
                && r > g
                && r > b
                && (r - g) >= 12.0;

            if is_skin {
                skin_pixels += 1;
                // Weight upper-middle portrait band (faces above hands/torsos)
                let portrait_bias = if ny <= 0.60 { 1.8 } else { 0.65 };
                skin_w_sum += portrait_bias;
                skin_x_sum += nx * portrait_bias;
                skin_y_sum += ny * portrait_bias;
            }
        }
    }

    let total_px = (w * h) as f64;
    let skin_ratio = skin_pixels as f64 / total_px;
    if skin_ratio >= 0.015 && skin_w_sum > 0.0 {
        let fx = (skin_x_sum / skin_w_sum).clamp(0.20, 0.80) as f32;
        let fy = (skin_y_sum / skin_w_sum).clamp(0.18, 0.72) as f32;
        return FocalPoint {
            x: fx,
            y: fy,
            skin_confidence: (skin_ratio * 8.0).clamp(0.55, 0.99) as f32,
        };
    }

    // Fallback: Sobel gradient + center prior saliency
    let mut sal_w_sum = 0.0f64;
    let mut sal_x_sum = 0.0f64;
    let mut sal_y_sum = 0.0f64;
    let at = |xx: usize, yy: usize| -> f64 { luma[yy * w + xx] as f64 };

    for y in 1..(h - 1) {
        let ny = (y as f64 + 0.5) / h as f64;
        for x in 1..(w - 1) {
            let nx = (x as f64 + 0.5) / w as f64;
            let gx = -at(x - 1, y - 1) - 2.0 * at(x - 1, y) - at(x - 1, y + 1)
                + at(x + 1, y - 1)
                + 2.0 * at(x + 1, y)
                + at(x + 1, y + 1);
            let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                + at(x - 1, y + 1)
                + 2.0 * at(x, y + 1)
                + at(x + 1, y + 1);
            let grad = (gx.abs() + gy.abs()) * 0.25;
            if grad < 14.0 {
                continue;
            }
            let dist_c = ((nx - 0.5).powi(2) + (ny - 0.5).powi(2)).sqrt();
            let center_prior = (1.15 - dist_c).clamp(0.35, 1.0);
            let w_px = grad * center_prior;
            sal_w_sum += w_px;
            sal_x_sum += nx * w_px;
            sal_y_sum += ny * w_px;
        }
    }

    if sal_w_sum > 10.0 {
        FocalPoint {
            x: (sal_x_sum / sal_w_sum).clamp(0.22, 0.78) as f32,
            y: (sal_y_sum / sal_w_sum).clamp(0.22, 0.78) as f32,
            skin_confidence: 0.0,
        }
    } else {
        FocalPoint::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn saliency_tracks_upper_left_portrait_circle() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let img = std::env::temp_dir().join(format!("cinecore_saliency_{uniq}.png"));
        let w = 320usize;
        let h = 180usize;
        let mut raw = vec![24u8; w * h * 3];
        // Draw warm skin-toned portrait disc centered around (90, 50) -> (0.28, 0.28)
        for y in 0..h {
            for x in 0..w {
                let dx = x as f64 - 90.0;
                let dy = y as f64 - 50.0;
                if dx * dx + dy * dy <= 28.0 * 28.0 {
                    let i = (y * w + x) * 3;
                    raw[i] = 228;
                    raw[i + 1] = 174;
                    raw[i + 2] = 142;
                }
            }
        }
        // Encode via ffmpeg pipe so we test full FFmpeg + Rust decode path
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgb24",
                "-video_size",
                "320x180",
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
            ])
            .arg(&img)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(&raw).unwrap();
        assert!(child.wait().unwrap().success());

        let fp = detect_image_focal_point(&img).unwrap();
        assert!(fp.x < 0.45, "Expected upper-left x < 0.45, got {}", fp.x);
        assert!(fp.y < 0.45, "Expected upper-left y < 0.45, got {}", fp.y);
        assert!(fp.skin_confidence > 0.5, "Expected skin detection confidence > 0.5, got {}", fp.skin_confidence);
        let _ = fs::remove_file(&img);
    }
}

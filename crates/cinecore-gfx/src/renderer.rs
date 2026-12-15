use crate::planner::{MotionGfxPlan, NewspaperCardCue, SplitScreenCue};
use anyhow::{bail, Context, Result};
use cinecore_hunter::run_command_with_timeout;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

fn escape_ffmpeg_filter_path(p: &Path) -> String {
    let fwd = p.to_string_lossy().replace('\\', "/");
    fwd.replace(':', r"\:").replace('\'', r"\'")
}

fn find_windows_font(prefer_serif: bool) -> PathBufWrapper {
    let candidates = if prefer_serif {
        [
            r"C:\Windows\Fonts\georgiab.ttf",
            r"C:\Windows\Fonts\timesbd.ttf",
            r"C:\Windows\Fonts\segoeuib.ttf",
        ]
    } else {
        [
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
        ]
    };
    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            return PathBufWrapper(p.to_path_buf());
        }
    }
    PathBufWrapper(Path::new(r"C:\Windows\Fonts\arial.ttf").to_path_buf())
}

struct PathBufWrapper(std::path::PathBuf);

fn is_image_path(p: &Path) -> bool {
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp")
}

fn wrap_lines(text: &str, max_chars: usize, max_lines: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if cur.is_empty() {
            cur.push_str(word);
        } else if cur.chars().count() + 1 + word.chars().count() <= max_chars {
            cur.push(' ');
            cur.push_str(word);
        } else {
            lines.push(cur);
            cur = word.to_string();
            if lines.len() >= max_lines {
                break;
            }
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    if lines.is_empty() {
        "VERIFIED EVIDENCE".to_string()
    } else {
        lines.join("\n")
    }
}

/// Render a 1920x1080 30fps H.264 THEN | NOW Split-Screen MP4 with center gold divider and badges.
pub fn render_then_now_split_screen(cue: &SplitScreenCue, out_mp4: &Path) -> Result<()> {
    let left_p = Path::new(&cue.then_uri);
    let right_p = Path::new(&cue.now_uri);
    if !left_p.is_file() {
        bail!("THEN media file missing: {}", cue.then_uri);
    }
    if !right_p.is_file() {
        bail!("NOW media file missing: {}", cue.now_uri);
    }
    if let Some(par) = out_mp4.parent() {
        fs::create_dir_all(par)?;
    }

    let dur_s = (cue.duration_ms.clamp(1800, 6000) as f64) / 1000.0;
    let dur_str = format!("{dur_s:.2}");
    let font_path = find_windows_font(false).0;
    let font_esc = escape_ffmpeg_filter_path(&font_path);

    let txt_dir = out_mp4.parent().unwrap_or(Path::new("."));
    let lbl_file = txt_dir.join(format!("split_{}_title.txt", cue.beat_id));
    let left_file = txt_dir.join(format!("split_{}_left.txt", cue.beat_id));
    let right_file = txt_dir.join(format!("split_{}_right.txt", cue.beat_id));

    fs::write(&lbl_file, cue.subject_label.trim())?;
    fs::write(&left_file, cue.left_badge.trim())?;
    fs::write(&right_file, cue.right_badge.trim())?;

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);

    if is_image_path(left_p) {
        cmd.args(["-loop", "1", "-t", &dur_str, "-i"]).arg(left_p);
    } else {
        cmd.args([
            "-ss",
            &format!("{:.2}", cue.then_start_ms as f64 / 1000.0),
            "-t",
            &dur_str,
            "-i",
        ])
        .arg(left_p);
    }

    if is_image_path(right_p) {
        cmd.args(["-loop", "1", "-t", &dur_str, "-i"]).arg(right_p);
    } else {
        cmd.args([
            "-ss",
            &format!("{:.2}", cue.now_start_ms as f64 / 1000.0),
            "-t",
            &dur_str,
            "-i",
        ])
        .arg(right_p);
    }

    let left_pad = if is_image_path(left_p) {
        ""
    } else {
        "tpad=stop_mode=clone:stop_duration=8,"
    };
    let right_pad = if is_image_path(right_p) {
        ""
    } else {
        "tpad=stop_mode=clone:stop_duration=8,"
    };

    let fg = format!(
        "[0:v]{left_pad}scale=960:1080:force_original_aspect_ratio=increase,crop=960:1080,setsar=1,fps=30,format=yuv420p[l];\
         [1:v]{right_pad}scale=960:1080:force_original_aspect_ratio=increase,crop=960:1080,setsar=1,fps=30,format=yuv420p[r];\
         [l][r]hstack=inputs=2,\
         drawbox=x=956:y=0:w=8:h=1080:color=0xF5C542:t=fill,\
         drawbox=x=36:y=956:w=180:h=68:color=0x0C0D12@0.82:t=fill,\
         drawbox=x=1704:y=956:w=180:h=68:color=0xF5C542@0.92:t=fill,\
         drawbox=x=560:y=34:w=800:h=62:color=0x0C0D12@0.78:t=fill,\
         drawtext=fontfile='{font_esc}':textfile='{}':fontcolor=0xFFFFFF:fontsize=34:x=76:y=972,\
         drawtext=fontfile='{font_esc}':textfile='{}':fontcolor=0x111111:fontsize=34:x=1746:y=972,\
         drawtext=fontfile='{font_esc}':textfile='{}':fontcolor=0xF5C542:fontsize=32:x=(w-text_w)/2:y=48[v]",
        escape_ffmpeg_filter_path(&left_file),
        escape_ffmpeg_filter_path(&right_file),
        escape_ffmpeg_filter_path(&lbl_file),
    );

    cmd.args([
        "-filter_complex",
        &fg,
        "-map",
        "[v]",
        "-t",
        &dur_str,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-pix_fmt",
        "yuv420p",
    ])
    .arg(out_mp4);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(30))
        .with_context(|| format!("ffmpeg split-screen render failed for beat {}", cue.beat_id))?;

    let _ = fs::remove_file(&lbl_file);
    let _ = fs::remove_file(&left_file);
    let _ = fs::remove_file(&right_file);

    if !out.status.success() || !out_mp4.is_file() {
        bail!(
            "ffmpeg split-screen error: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Render a 1920x1080 30fps animated Newspaper Evidence Highlight Card MP4.
pub fn render_newspaper_evidence_card(cue: &NewspaperCardCue, out_mp4: &Path) -> Result<()> {
    if let Some(par) = out_mp4.parent() {
        fs::create_dir_all(par)?;
    }
    let dur_s = (cue.duration_ms.clamp(2000, 5000) as f64) / 1000.0;
    let dur_str = format!("{dur_s:.2}");

    let serif_esc = escape_ffmpeg_filter_path(&find_windows_font(true).0);
    let sans_esc = escape_ffmpeg_filter_path(&find_windows_font(false).0);

    let txt_dir = out_mp4.parent().unwrap_or(Path::new("."));
    let domain_file = txt_dir.join(format!("news_{}_domain.txt", cue.beat_id));
    let head_file = txt_dir.join(format!("news_{}_head.txt", cue.beat_id));
    let snip_file = txt_dir.join(format!("news_{}_snip.txt", cue.beat_id));

    let domain_line = if cue.published_date.trim().is_empty() {
        cue.domain.to_ascii_uppercase()
    } else {
        format!(
            "{}  |  {}",
            cue.domain.to_ascii_uppercase(),
            cue.published_date.chars().take(16).collect::<String>()
        )
    };
    let head_wrapped = wrap_lines(&cue.headline, 44, 3);
    let snip_wrapped = wrap_lines(
        if cue.snippet.trim().is_empty() {
            "Verified public documentary evidence."
        } else {
            &cue.snippet
        },
        66,
        3,
    );

    fs::write(&domain_file, domain_line)?;
    fs::write(&head_file, head_wrapped)?;
    fs::write(&snip_file, snip_wrapped)?;

    let vf = format!(
        "format=yuv420p,\
         drawbox=x=210:y=190:w=1500:h=700:color=0x07080B@0.55:t=fill,\
         drawbox=x=190:y=170:w=1500:h=700:color=0xF5F1E6:t=fill,\
         drawbox=x=250:y=248:w=1380:h=4:color=0x1D1D1F:t=fill,\
         drawbox=x=250:y=350:w='min(1380,max(12,1380*(t/0.65)))':h=68:color=0xFFE042@0.62:t=fill,\
         drawtext=fontfile='{sans_esc}':textfile='{}':fontcolor=0x8B1E1E:fontsize=26:x=250:y=208,\
         drawtext=fontfile='{serif_esc}':textfile='{}':fontcolor=0x141416:fontsize=46:line_spacing=14:x=255:y=288,\
         drawtext=fontfile='{sans_esc}':textfile='{}':fontcolor=0x3D3D42:fontsize=28:line_spacing=10:x=255:y=560,\
         fade=t=in:st=0:d=0.22",
        escape_ffmpeg_filter_path(&domain_file),
        escape_ffmpeg_filter_path(&head_file),
        escape_ffmpeg_filter_path(&snip_file),
    );

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        &format!("color=c=0x101319:s=1920x1080:r=30:d={dur_str}"),
        "-vf",
        &vf,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-pix_fmt",
        "yuv420p",
    ])
    .arg(out_mp4);

    let out = run_command_with_timeout(&mut cmd, Duration::from_secs(25))
        .with_context(|| format!("ffmpeg newspaper card render failed for beat {}", cue.beat_id))?;

    let _ = fs::remove_file(&domain_file);
    let _ = fs::remove_file(&head_file);
    let _ = fs::remove_file(&snip_file);

    if !out.status.success() || !out_mp4.is_file() {
        bail!(
            "ffmpeg newspaper card error: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Render planned Split-Screen & Newspaper Evidence assets up to `max_render`, reusing cached MP4s.
pub fn render_gfx_plan_assets(
    plan: &mut MotionGfxPlan,
    out_dir: &Path,
    max_render: usize,
) -> Result<(usize, usize)> {
    fs::create_dir_all(out_dir)?;
    let mut rendered_total = 0usize;
    let mut splits_done = 0usize;
    let mut cards_done = 0usize;

    for cue in &mut plan.split_screens {
        if rendered_total >= max_render {
            break;
        }
        let dest = out_dir.join(format!("split_beat_{}.mp4", cue.beat_id));
        if crate::complete_video(&dest, cue.duration_ms.clamp(1800, 6000) as f64 / 1000., 24) {
            cue.rendered_path = dest.to_string_lossy().to_string();
            splits_done += 1;
            rendered_total += 1;
            continue;
        }
        if render_then_now_split_screen(cue, &dest).is_ok() {
            cue.rendered_path = dest.to_string_lossy().to_string();
            splits_done += 1;
            rendered_total += 1;
        }
    }

    for cue in &mut plan.newspaper_cards {
        if rendered_total >= max_render {
            break;
        }
        let dest = out_dir.join(format!("news_card_beat_{}.mp4", cue.beat_id));
        if crate::complete_video(&dest, cue.duration_ms.clamp(2000, 5000) as f64 / 1000., 24) {
            cue.rendered_path = dest.to_string_lossy().to_string();
            cards_done += 1;
            rendered_total += 1;
            continue;
        }
        if render_newspaper_evidence_card(cue, &dest).is_ok() {
            cue.rendered_path = dest.to_string_lossy().to_string();
            cards_done += 1;
            rendered_total += 1;
        }
    }

    Ok((splits_done, cards_done))
}

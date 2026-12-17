from __future__ import annotations

from pathlib import Path
from functools import lru_cache
import cv2
import numpy as np
import subprocess
import wave


def compute_visual_cinematography(
    frames_bgr: list[np.ndarray],
    is_photo: bool,
    motion: float,
    letterbox_ratio: float,
    has_corner_bug: bool,
    flat_ratio: float,
) -> dict:
    """Pure OpenCV cinematography analyzer: color mood, aesthetic sharpness, camera motion, focal balance."""
    if not frames_bgr:
        return {
            "color_mood": "vibrant_bright",
            "aesthetic_score": 5.5,
            "camera_movement": "still_photo" if is_photo else "static_locked",
            "focal_balance": "centered_subject",
        }
    mid = frames_bgr[len(frames_bgr) // 2]
    small = cv2.resize(mid, (160, 90), interpolation=cv2.INTER_AREA)
    hsv = cv2.cvtColor(small, cv2.COLOR_BGR2HSV).astype(np.float32)
    s_mean = float(hsv[:, :, 1].mean())
    v_mean = float(hsv[:, :, 2].mean())
    v_std = float(hsv[:, :, 2].std())

    b_mean = float(small[:, :, 0].mean())
    g_mean = float(small[:, :, 1].mean())
    r_mean = float(small[:, :, 2].mean())

    if s_mean < 22.0:
        color_mood = "archival_bw"
    elif v_mean < 82.0 and v_std >= 38.0:
        color_mood = "moody_dark"
    elif v_mean < 125.0 and s_mean >= 95.0 and (b_mean > r_mean + 8.0 or r_mean > g_mean + 15.0):
        color_mood = "neon_cyber"
    elif (r_mean - b_mean) >= 18.0 and v_mean >= 75.0:
        color_mood = "warm_cinematic"
    elif s_mean < 68.0 and (b_mean >= r_mean - 5.0):
        color_mood = "cold_desaturated"
    else:
        color_mood = "vibrant_bright"

    gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
    lap_var = float(cv2.Laplacian(gray, cv2.CV_64F).var())
    sharp_pts = min(3.2, (lap_var ** 0.35) * 0.42)
    contrast_pts = min(2.4, v_std / 24.0)
    score = 4.0 + sharp_pts + contrast_pts
    if has_corner_bug:
        score -= 1.2
    if letterbox_ratio > 0.08:
        score -= 0.8
    if flat_ratio > 0.65:
        score -= 1.8
    if v_mean < 22.0 or v_mean > 242.0:
        score -= 1.5
    aesthetic_score = round(float(max(1.0, min(10.0, score))), 2)

    if is_photo:
        camera_movement = "still_photo"
    elif motion < 0.02:
        camera_movement = "static_locked"
    elif motion < 0.075:
        camera_movement = "slow_cinematic"
    elif motion < 0.16:
        camera_movement = "handheld_dynamic"
    else:
        camera_movement = "fast_action"

    gx = cv2.Sobel(gray, cv2.CV_32F, 1, 0, ksize=3)
    gy = cv2.Sobel(gray, cv2.CV_32F, 0, 1, ksize=3)
    mag = np.sqrt(gx * gx + gy * gy)
    total_w = float(mag.sum()) + 1e-6
    ys, xs = np.mgrid[0:90, 0:160]
    fx = float((xs * mag).sum() / total_w) / 160.0
    fy = float((ys * mag).sum() / total_w) / 90.0

    if fx < 0.39:
        focal_balance = "rule_of_thirds_left"
    elif fx > 0.61:
        focal_balance = "rule_of_thirds_right"
    elif fy < 0.37:
        focal_balance = "top_framed"
    elif 0.42 <= fx <= 0.58 and 0.38 <= fy <= 0.62:
        focal_balance = "centered_subject"
    else:
        focal_balance = "wide_balanced"

    return {
        "color_mood": color_mood,
        "aesthetic_score": aesthetic_score,
        "camera_movement": camera_movement,
        "focal_balance": focal_balance,
    }


def sample_stream_window_in_ram(stream_url: str, start_ms: int, end_ms: int, num_frames: int = 3) -> list[np.ndarray]:
    """Decode sparse frames (3 or 5 @ ~1.0fps) from any remote stream directly into RAM via ffmpeg pipe:1."""
    start_s = max(0.0, float(start_ms) / 1000.0)
    span_s = max(1.0, float(end_ms - start_ms) / 1000.0)
    if num_frames >= 5:
        seek_s = start_s + 0.08 * span_s
        eff_span = max(0.8, 0.88 * span_s)
        fps_val = float(num_frames) / eff_span
        timeout_s = 20
    else:
        seek_s = start_s
        eff_span = span_s
        fps_val = max(0.1, float(num_frames) / span_s)
        timeout_s = 15
    cmd = [
        "ffmpeg", "-hide_banner", "-loglevel", "error",
        "-ss", f"{seek_s:.2f}", "-t", f"{eff_span:.2f}",
        "-i", stream_url,
        "-vf", f"fps={fps_val:.3f},scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2:black",
        "-frames:v", str(max(1, num_frames)),
        "-f", "rawvideo", "-pix_fmt", "bgr24", "pipe:1",
    ]
    try:
        proc = subprocess.run(cmd, capture_output=True, timeout=timeout_s)
    except Exception:
        return []
    frame_bytes = 320 * 180 * 3
    if proc.returncode != 0 or len(proc.stdout) < frame_bytes:
        return []
    n_frames = min(num_frames, len(proc.stdout) // frame_bytes)
    usable = proc.stdout[: n_frames * frame_bytes]
    arr = np.frombuffer(usable, dtype=np.uint8).reshape((n_frames, 180, 320, 3))
    return [arr[i].copy() for i in range(n_frames)]


def compute_flat_banner_ratio(img_bgr: np.ndarray) -> float:
    """Measure top-2 dominant coarse color-bucket share (catches TOI/Yahoo/blank banners)."""
    small = cv2.resize(img_bgr, (96, 54), interpolation=cv2.INTER_AREA)
    quant = (small // 24).astype(np.int32)
    codes = (quant[:, :, 0] * 144 + quant[:, :, 1] * 12 + quant[:, :, 2]).ravel()
    _, counts = np.unique(codes, return_counts=True)
    counts.sort()
    top2 = int(counts[-2:].sum()) if counts.size >= 2 else int(counts.sum())
    return float(top2) / float(max(1, codes.size))


def save_three_frame_strip(frames_bgr: list[np.ndarray], out_path: Path, peak_idx: int | None = None) -> str:
    """Render a crisp 480x90 Start|Peak|End 3-frame filmstrip so VLM sees motion progression."""
    if not frames_bgr:
        return ""
    mid_i = peak_idx if (peak_idx is not None and 0 <= peak_idx < len(frames_bgr)) else (len(frames_bgr) // 2)
    picks = [frames_bgr[0], frames_bgr[mid_i], frames_bgr[-1]]
    tiles = [cv2.resize(f, (160, 90), interpolation=cv2.INTER_AREA) for f in picks]
    div = np.zeros((90, 2, 3), dtype=np.uint8)
    div[:, :, :] = (28, 32, 42)
    strip = np.hstack([tiles[0], div, tiles[1], div, tiles[2]])
    cv2.imwrite(str(out_path), strip)
    return str(out_path)


def compute_phash(img_bgr: np.ndarray) -> str:
    gray = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2GRAY)
    small = cv2.resize(gray, (8, 8), interpolation=cv2.INTER_AREA)
    mean = float(small.mean())
    bits = 0
    for i, val in enumerate(small.flatten()):
        if val >= mean:
            bits |= (1 << i)
    return f"{bits:016x}"


def _load_face_cascade():
    cls = getattr(cv2, "CascadeClassifier", None)
    if cls is None and hasattr(cv2, "objdetect"):
        cls = getattr(cv2.objdetect, "CascadeClassifier", None)
    if cls is not None and hasattr(cv2, "data"):
        xml = Path(cv2.data.haarcascades) / "haarcascade_frontalface_default.xml"
        if xml.is_file():
            return cls(str(xml))
    return None


def _load_profile_and_hog():
    prof = None
    cls = getattr(cv2, "CascadeClassifier", None) or (
        getattr(cv2.objdetect, "CascadeClassifier", None) if hasattr(cv2, "objdetect") else None
    )
    if cls is not None and hasattr(cv2, "data"):
        pxml = Path(cv2.data.haarcascades) / "haarcascade_profileface.xml"
        if pxml.is_file():
            prof = cls(str(pxml))
    hog = None
    try:
        hog = cv2.HOGDescriptor()
        hog.setSVMDetector(cv2.HOGDescriptor_getDefaultPeopleDetector())
    except Exception:
        hog = None
    return prof, hog


def _detect_letterbox_and_corners(frames_bgr: list[np.ndarray]) -> tuple[float, float, float, list[tuple[float, float, float, float]], bool]:
    """Detect letterbox (top/bot frac), vertical pillarbox (left/right frac), and static corner bugs."""
    if not frames_bgr:
        return 0.0, 0.0, 0.0, [], False

    # 1. Letterbox detection: uniform dark matte strips at top & bottom separated by a horizontal step
    mid = frames_bgr[len(frames_bgr) // 2]
    gray_mid = cv2.cvtColor(mid, cv2.COLOR_BGR2GRAY)
    gh, gw = gray_mid.shape[:2]
    mid_band_mean = float(gray_mid[gh // 4 : (3 * gh) // 4, :].mean())
    bar_frac = 0.0
    if mid_band_mean > 28.0:
        row_means = gray_mid.mean(axis=1)
        row_stds = gray_mid.std(axis=1)
        max_check = int(gh * 0.18)
        top_dark = 0
        for r in range(max_check):
            if row_means[r] < 14.0 and row_stds[r] < 12.0:
                top_dark += 1
            else:
                break
        bot_dark = 0
        for r in range(gh - 1, gh - 1 - max_check, -1):
            if row_means[r] < 14.0 and row_stds[r] < 12.0:
                bot_dark += 1
            else:
                break
        if top_dark >= max(4, int(gh * 0.04)) and bot_dark >= max(4, int(gh * 0.04)):
            # Digital matte letterboxes are nearly noise-free flat strips (std < 6.0);
            # soft natural space fades around planets fail this flat-matte or step check.
            top_matte_std = float(gray_mid[:top_dark, :].std())
            bot_matte_std = float(gray_mid[gh - bot_dark:, :].std())
            top_jump = abs(float(row_means[min(gh - 1, top_dark + 5)]) - float(row_means[max(0, top_dark - 1)]))
            bot_jump = abs(float(row_means[max(0, gh - 1 - bot_dark - 5)]) - float(row_means[min(gh - 1, gh - bot_dark)]))
            if max(top_matte_std, bot_matte_std) < 7.5 and (top_jump >= 6.0 or bot_jump >= 6.0):
                bar_frac = min(top_dark, bot_dark) / float(max(1, gh))

    # 2. Vertical pillarbox detection (requires uniform sidebar + crisp vertical border edge >= 68% of rows)
    small_mid = cv2.resize(gray_mid, (320, 180), interpolation=cv2.INTER_AREA)
    col_means = small_mid.mean(axis=0)
    col_stds = small_mid.std(axis=0)
    center_std = float(small_mid[:, 80:240].std())
    center_mean = float(small_mid[:, 80:240].mean())
    col_step = np.abs(np.diff(small_mid[20:160, :].astype(np.float32), axis=1))
    strong_rows_frac = (col_step >= 7.0).mean(axis=0)
    p_left_px = 0
    p_right_px = 0
    if center_std > 12.0:
        max_side = int(320 * 0.20)
        for c in range(max_side):
            if col_stds[c] < 9.5 and (col_means[c] < 95.0 or abs(col_means[c] - center_mean) > 14.0):
                p_left_px += 1
            else:
                break
        for c in range(319, 319 - max_side, -1):
            if col_stds[c] < 9.5 and (col_means[c] < 95.0 or abs(col_means[c] - center_mean) > 14.0):
                p_right_px += 1
            else:
                break
        # Must terminate at an authentic vertical boundary step edge (prevents false crop on dark outer space)
        if p_left_px > 0:
            edge_l = float(strong_rows_frac[max(0, p_left_px - 2) : min(319, p_left_px + 3)].max(initial=0.0))
            if edge_l < 0.68 or p_left_px < int(320 * 0.045):
                p_left_px = 0
        if p_right_px > 0:
            edge_r_idx = 319 - p_right_px
            edge_r = float(strong_rows_frac[max(0, edge_r_idx - 2) : min(319, edge_r_idx + 3)].max(initial=0.0))
            if edge_r < 0.68 or p_right_px < int(320 * 0.045):
                p_right_px = 0
    pillar_l = p_left_px / 320.0
    pillar_r = p_right_px / 320.0

    # Corner TV/channel bug detection (4 corners 14% x 12% with high static Canny edge density)
    corner_boxes: list[tuple[float, float, float, float]] = []
    sample_f = frames_bgr[:3]
    small_grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (320, 180)) for f in sample_f]
    sh, sw = 180, 320
    cw, ch = int(sw * 0.14), int(sh * 0.12)
    corners = [
        (0, ch, 0, cw),
        (0, ch, sw - cw, sw),
        (sh - ch, sh, 0, cw),
        (sh - ch, sh, sw - cw, sw),
    ]
    edge_imgs = [cv2.Canny(g, 90, 200) for g in small_grays]
    for y0, y1, x0, x1 in corners:
        edge_densities = [float((e[y0:y1, x0:x1] > 0).mean()) for e in edge_imgs]
        mean_ed = float(np.mean(edge_densities))
        if mean_ed >= 0.06:
            is_static = True
            if len(small_grays) >= 2:
                rois = [g[y0:y1, x0:x1].astype(np.float32) for g in small_grays]
                temporal_diff = float(np.mean([np.abs(rois[k + 1] - rois[k]).mean() for k in range(len(rois) - 1)]))
                is_static = temporal_diff < 12.0
            if is_static:
                corner_boxes.append((x0 / sw, y0 / sh, x1 / sw, y1 / sh))

    letterbox_ratio = round(2.0 * bar_frac, 4)
    return letterbox_ratio, pillar_l, pillar_r, corner_boxes, bool(corner_boxes)


def detect_letterbox_and_corner_bug(frames_bgr: list[np.ndarray]) -> tuple[float, bool, float]:
    """Detect top/bottom letterbox black bars and static TV/channel corner watermarks."""
    lb_ratio, _, _, corner_boxes, has_bug = _detect_letterbox_and_corners(frames_bgr)
    crop_zoom = 1.0
    if lb_ratio > 0.06:
        crop_zoom = min(1.34, 1.0 / max(0.72, 1.0 - lb_ratio))
    if has_bug or corner_boxes:
        crop_zoom = max(crop_zoom, 1.12)
    return lb_ratio, has_bug, round(float(crop_zoom), 4)


def detect_edge_text_bands(frame: np.ndarray) -> dict:
    """Detect top, bottom, and center text lines with vertical isolation filtering to avoid texture false positives."""
    grey = cv2.resize(cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY), (640, 360), interpolation=cv2.INTER_AREA)
    kernel = cv2.getStructuringElement(cv2.MORPH_RECT, (13, 13))
    x0_roi, x1_roi = 32, 608
    roi_w = x1_roi - x0_roi

    top_lines: list[tuple[int, int, int]] = []
    bot_lines: list[tuple[int, int, int]] = []
    center_lines: list[tuple[int, int, int]] = []

    zones = (
        ("top", 0, 82),
        ("center", 96, 240),
        ("bot", 248, 358),
    )
    for zone_name, y0, y1 in zones:
        roi = grey[y0:y1, x0_roi:x1_roi]
        rh, rw = roi.shape[:2]
        for op in (cv2.MORPH_TOPHAT, cv2.MORPH_BLACKHAT):
            contrast = cv2.morphologyEx(roi, op, kernel)
            thresh = np.uint8(contrast > 96 if zone_name != "center" else contrast > 112)
            _, _, stats, _ = cv2.connectedComponentsWithStats(thresh, connectivity=8)
            glyphs = []
            for x, y, w, h, area in stats[1:]:
                if (
                    6 <= h <= 34
                    and 2 <= w <= 46
                    and w <= 2.5 * h
                    and 9 <= area
                    and (w <= 3 or 0.12 <= area / float(w * h) <= 0.88)
                ):
                    glyphs.append((int(x), int(y + h), int(w), int(h)))
            if len(glyphs) < 6:
                continue
            glyphs.sort()
            seen_bases: list[int] = []
            for base in sorted({g[1] for g in glyphs}):
                if any(abs(base - sb) <= 3 for sb in seen_bases):
                    continue
                line = [g for g in glyphs if abs(g[1] - base) <= 2]
                if len(line) < 6:
                    continue
                hs = [g[3] for g in line]
                h_med = float(np.median(hs))
                h_std = float(np.std(hs))
                if h_med <= 0.0 or (h_std / h_med) > 0.30:
                    continue
                run = []
                matched_run = None
                for g in line:
                    if not (0.62 * h_med <= g[3] <= 1.50 * h_med):
                        continue
                    if run and g[0] - run[-1][0] - run[-1][2] > 2.45 * h_med:
                        run = []
                    run.append(g)
                    span = g[0] + g[2] - run[0][0]
                    min_glyphs = 7 if zone_name == "center" else 6
                    if len(run) >= min_glyphs and span >= 46 and sum(v[2] for v in run) >= 0.36 * span:
                        matched_run = list(run)
                        break
                if not matched_run:
                    continue

                # Vertical isolation check: text sits on horizontal whitespace/strip gaps, unlike planet ridges/stars.
                rx_min = max(0, matched_run[0][0] - 2)
                rx_max = min(rw, matched_run[-1][0] + matched_run[-1][2] + 2)
                y_top_l = max(0, base - int(round(h_med)) - 1)
                y_bot_l = min(rh, base + 1)
                in_density = float(thresh[y_top_l:y_bot_l, rx_min:rx_max].mean()) if y_bot_l > y_top_l else 0.0
                above_d = float(thresh[max(0, y_top_l - 4):y_top_l, rx_min:rx_max].mean()) if y_top_l >= 2 else 0.0
                below_d = float(thresh[y_bot_l:min(rh, y_bot_l + 4), rx_min:rx_max].mean()) if y_bot_l + 2 <= rh else 0.0
                min_neighbor_d = min(above_d, below_d)
                if in_density <= 0.04 or min_neighbor_d > 0.60 * in_density:
                    continue

                seen_bases.append(base)
                abs_top = y0 + y_top_l
                abs_bot = y0 + y_bot_l
                abs_base = y0 + base
                if zone_name == "top":
                    top_lines.append((abs_top, abs_bot, abs_base))
                elif zone_name == "bot":
                    bot_lines.append((abs_top, abs_bot, abs_base))
                else:
                    # Only treat center band as uncroppable when spans central band significantly (not near border)
                    if abs_top >= 96 and abs_bot <= 245:
                        center_lines.append((abs_top, abs_bot, abs_base))

    # Pill-strip check requires character strokes inside the band so horizon/clouds never trigger false positives.
    for zone_name, y0, y1 in (("top", 4, 68), ("bot", 268, 354)):
        band = grey[y0:y1, 120:520]
        row_grad_x = np.abs(np.diff(band.astype(np.float32), axis=1)).mean(axis=1)
        row_max_diff = np.percentile(band, 95, axis=1) - np.percentile(band, 20, axis=1)
        peak_rows = np.where((row_grad_x >= 4.2) & (row_max_diff >= 60.0))[0]
        if peak_rows.size >= 8:
            r_min = int(y0 + peak_rows.min())
            r_max = int(y0 + peak_rows.max())
            span_h = r_max - r_min
            if 8 <= span_h <= 48:
                target = top_lines if zone_name == "top" else bot_lines
                if not any(abs(b - r_max) <= 6 for (_, _, b) in target):
                    strip = grey[max(0, r_min - 2):min(360, r_max + 2), 120:520]
                    c_th = cv2.morphologyEx(strip, cv2.MORPH_TOPHAT, kernel)
                    c_bh = cv2.morphologyEx(strip, cv2.MORPH_BLACKHAT, kernel)
                    stroke_cnt = 0
                    for cm in (c_th, c_bh):
                        _, _, st, _ = cv2.connectedComponentsWithStats(np.uint8(cm > 105), connectivity=8)
                        stroke_cnt = max(stroke_cnt, sum(1 for _, _, gw, gh, ga in st[1:] if 6 <= gh <= 30 and 2 <= gw <= 36 and ga >= 10))
                    if stroke_cnt >= 5:
                        if zone_name == "bot" and r_min >= 256:
                            outer_g = float(np.abs(np.diff(grey[max(230, r_min - 8):r_min - 1, 120:520].astype(np.float32), axis=1)).mean())
                            inner_g = float(row_grad_x[peak_rows].mean())
                            if inner_g >= outer_g * 1.45:
                                target.append((r_min, r_max, r_max))
                        elif zone_name == "top" and r_max <= 70:
                            outer_g = float(np.abs(np.diff(grey[r_max + 2:min(96, r_max + 10), 120:520].astype(np.float32), axis=1)).mean())
                            inner_g = float(row_grad_x[peak_rows].mean())
                            if inner_g >= outer_g * 1.45:
                                target.append((r_min, r_max, r_max))

    rows = {b for (_, _, b) in top_lines + bot_lines}
    top_margin = max([b / 360.0 for (_, b, _) in top_lines], default=0.0)
    bot_margin = max([(360.0 - t) / 360.0 for (t, _, _) in bot_lines], default=0.0)
    return {
        "rows": rows,
        "top_lines": top_lines,
        "bot_lines": bot_lines,
        "center_lines": center_lines,
        "top_margin": float(top_margin),
        "bot_margin": float(bot_margin),
        "has_center_text": len(center_lines) > 0,
    }


def caption_rows(frame: np.ndarray) -> set[int]:
    """Backwards-compatible wrapper returning detected edge text baseline rows."""
    return detect_edge_text_bands(frame)["rows"]


@lru_cache(maxsize=1)
def local_face_detector():
    """Optional second opinion using the detector weights bundled with facenet-pytorch.

    No identities or embeddings are collected. Never download weights.
    """
    try:
        from facenet_pytorch import MTCNN
        import torch
        return MTCNN(keep_all=True, min_face_size=23, device="cuda" if torch.cuda.is_available() else "cpu")
    except (ImportError, RuntimeError, OSError, AttributeError):
        return None


def visible_face(frames, detector):
    """Check for faces large enough for visible mouth motion, not speaker identity."""
    if detector is None:
        return False
    import torch
    batch = np.stack([cv2.cvtColor(cv2.resize(im, (512,288), interpolation=cv2.INTER_AREA),
                                   cv2.COLOR_BGR2RGB) for im in frames])
    with torch.inference_mode():
        boxes, probs = detector.detect(batch)
    return any(p is not None and p >= .92 and box[3]-box[1] >= 25
               for group, scores in zip(boxes, probs) if group is not None
               for box, p in zip(group, scores))


def speech_face_risk(frames, frontal, profile):
    """Conservative proxy for visible speech. No claim about actual lip movement."""
    if (frontal is None and profile is None) or len(frames) < 3:
        return True
    for frame in frames:
        g = cv2.resize(cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY), (448,252), interpolation=cv2.INTER_AREA)
        g = cv2.equalizeHist(g)
        for detector, view in ((frontal, g), (profile, g), (profile, cv2.flip(g, 1))):
            if detector is not None and len(detector.detectMultiScale(
                    view, scaleFactor=1.16, minNeighbors=3, minSize=(24,24))):
                return True
    return visible_face(frames, local_face_detector())


def _detect_pip_boxes(frames_bgr: list[np.ndarray], face_cascade) -> list[tuple[float, float, float, float]]:
    """Detect corner streamer PiP webcam bounding boxes in normalized [0..1] coords."""
    if not frames_bgr or face_cascade is None:
        return []
    sample_f = frames_bgr[:3]
    mid_bgr = sample_f[len(sample_f) // 2]
    sh, sw = 180, 320
    mid_g = cv2.resize(cv2.cvtColor(mid_bgr, cv2.COLOR_BGR2GRAY), (sw, sh))
    edges_mid = cv2.Canny(mid_g, 90, 190)
    bw, bh = int(sw * 0.30), int(sh * 0.30)
    corner_rois = [
        (0, bh, 0, bw),
        (0, bh, sw - bw, sw),
        (sh - bh, sh, 0, bw),
        (sh - bh, sh, sw - bw, sw),
    ]
    pip_boxes: list[tuple[float, float, float, float]] = []
    faces = face_cascade.detectMultiScale(mid_g, scaleFactor=1.12, minNeighbors=3, minSize=(18, 18))
    for fx, fy, fw, fh in faces:
        cx_f = fx + fw * 0.5
        cy_f = fy + fh * 0.5
        for y0, y1, x0, x1 in corner_rois:
            if x0 <= cx_f <= x1 and y0 <= cy_f <= y1:
                inner_x = x1 - 2 if x0 == 0 else x0 + 2
                inner_y = y1 - 2 if y0 == 0 else y0 + 2
                v_line = float((edges_mid[y0:y1, max(0, inner_x - 3) : min(sw, inner_x + 3)] > 0).mean())
                h_line = float((edges_mid[max(0, inner_y - 3) : min(sh, inner_y + 3), x0:x1] > 0).mean())
                if v_line >= 0.20 or h_line >= 0.20:
                    bx0 = 0.0 if x0 == 0 else min(float(x0) / sw, (float(fx) - 0.05 * sw) / sw)
                    bx1 = 1.0 if x1 == sw else max(float(x1) / sw, (float(fx + fw) + 0.05 * sw) / sw)
                    by0 = 0.0 if y0 == 0 else min(float(y0) / sh, (float(fy) - 0.05 * sh) / sh)
                    by1 = 1.0 if y1 == sh else max(float(y1) / sh, (float(fy + fh) + 0.05 * sh) / sh)
                    pip_boxes.append((max(0.0, bx0), max(0.0, by0), min(1.0, bx1), min(1.0, by1)))
                    break
    return pip_boxes


def detect_burned_subs_and_pip(frames_bgr: list[np.ndarray], face_cascade) -> tuple[bool, bool]:
    """Detect burned-in lower/upper subtitles and fixed corner streamer webcam PiP boxes."""
    if not frames_bgr:
        return False, False
    samples = np.linspace(0, len(frames_bgr) - 1, min(5, len(frames_bgr)), dtype=int)
    bands = [detect_edge_text_bands(frames_bgr[i]) for i in samples]
    row_sets = [b["rows"] for b in bands]
    required = max(1, (2 * len(row_sets) + 2) // 3)
    has_edge_subs = any(
        sum(any(abs(y - base) <= 4 for y in rows) for rows in row_sets) >= required
        for base in set().union(*row_sets)
    )
    center_cnt = sum(1 for b in bands if b["has_center_text"])
    has_center_subs = center_cnt >= required
    pip_boxes = _detect_pip_boxes(frames_bgr, face_cascade)
    return bool(has_edge_subs or has_center_subs), bool(pip_boxes)


def compute_safe_crop_transform(
    width: int,
    height: int,
    margins: tuple[float, float, float, float],
    corner_boxes: list[tuple[float, float, float, float]],
    has_center_text: bool = False,
    focal_xy: list[float] | tuple[float, float] | None = None,
) -> dict:
    """Compute aspect-ratio-preserving CapCut Smart Safe-Zoom + Directional Pan transform.

    margins = (left, right, top, bottom) in [0..1] to push completely off-canvas.
    CapCut / draft_layers.py NDC convention:
      crop_x = iw/2 - iw/(2*z) - ox * iw/(2*z)  => ox = z * (1 - 2*cx), +ox moves image RIGHT
      crop_y = ih/2 - ih/(2*z) + oy * ih/(2*z)  => oy = z * (2*cy - 1), +oy moves image UP, -oy moves DOWN
    """
    h_eff = int(height or 1080)
    if h_eff >= 2000:
        max_zoom = 1.85
    elif h_eff >= 1000:
        max_zoom = 1.65
    elif h_eff >= 700:
        max_zoom = 1.50
    else:
        max_zoom = 1.32

    l, r, t, b = [max(0.0, float(v)) for v in margins]
    # Add small edge cushion when a crop margin is active so border pixels stay hidden.
    pad = 0.015
    if l > 0.0:
        l += pad
    if r > 0.0:
        r += pad
    if t > 0.0:
        t += pad
    if b > 0.0:
        b += pad

    # For each corner box (logo bug or corner PiP), pick whichever edge direction requires minimum extra zoom.
    for x0, y0, x1, y1 in corner_boxes:
        horiz_l, horiz_r = l, r
        vert_t, vert_b = t, b
        if x0 < 0.45 and x1 < 0.48:
            horiz_l = max(l, x1 + pad)
        elif x1 > 0.55 and x0 > 0.52:
            horiz_r = max(r, (1.0 - x0) + pad)
        if y0 < 0.45 and y1 < 0.48:
            vert_t = max(t, y1 + pad)
        elif y1 > 0.55 and y0 > 0.52:
            vert_b = max(b, (1.0 - y0) + pad)

        z_h = max(1.0 / max(0.35, 1.0 - horiz_l - horiz_r), 1.0 / max(0.35, 1.0 - t - b))
        z_v = max(1.0 / max(0.35, 1.0 - l - r), 1.0 / max(0.35, 1.0 - vert_t - vert_b))
        can_h = (horiz_l != l or horiz_r != r) and (horiz_l + horiz_r <= 0.46)
        can_v = (vert_t != t or vert_b != b) and (vert_t + vert_b <= 0.46)
        if can_v and (not can_h or z_v <= z_h):
            t, b = vert_t, vert_b
        elif can_h:
            l, r = horiz_l, horiz_r
        else:
            # Box too large to exclude along a single axis safely
            t = max(t, vert_t)

    w_span = 1.0 - l - r
    h_span = 1.0 - t - b
    req_z = max(1.0, 1.0 / max(0.30, w_span), 1.0 / max(0.30, h_span))
    fits_budget = (not has_center_text) and (req_z <= max_zoom + 1e-4) and (w_span >= 0.50) and (h_span >= 0.50)

    if has_center_text:
        # Leave uncroppable center title cards unzoomed unless letterbox/pillarbox already needs trim.
        z = max(1.0, min(req_z, max_zoom)) if (l > 0.0 or r > 0.0) else 1.0
    else:
        z = max(1.0, min(req_z, max_zoom))

    fx = float(focal_xy[0]) if focal_xy and len(focal_xy) >= 2 else 0.5
    fy = float(focal_xy[1]) if focal_xy and len(focal_xy) >= 2 else 0.5
    if not np.isfinite(fx):
        fx = 0.5
    if not np.isfinite(fy):
        fy = 0.5

    half = 0.5 / z
    cx_lo = max(half, min(1.0 - half, l + half))
    cx_hi = min(1.0 - half, max(half, 1.0 - r - half))
    cy_lo = max(half, min(1.0 - half, t + half))
    cy_hi = min(1.0 - half, max(half, 1.0 - b - half))

    if cx_lo <= cx_hi:
        cx = float(np.clip(fx, cx_lo, cx_hi))
    else:
        cx = float(np.clip(0.5 * (l + 1.0 - r), half, 1.0 - half))
    if cy_lo <= cy_hi:
        cy = float(np.clip(fy, cy_lo, cy_hi))
    else:
        cy = float(np.clip(0.5 * (t + 1.0 - b), half, 1.0 - half))

    max_shift = max(0.0, z - 1.0)
    ox = float(np.clip(z * (1.0 - 2.0 * cx), -max_shift, max_shift))
    oy = float(np.clip(z * (2.0 * cy - 1.0), -max_shift, max_shift))
    if z <= 1.005:
        z, ox, oy = 1.0, 0.0, 0.0

    return {
        "crop_zoom": round(z, 4),
        "crop_offset_x": round(ox, 4),
        "crop_offset_y": round(oy, 4),
        "fits_budget": bool(fits_budget),
        "margins": (round(l, 4), round(r, 4), round(t, 4), round(b, 4)),
    }


def analyze_safe_crop(
    frames_bgr: list[np.ndarray],
    face_cascade,
    focal_xy: list[float] | tuple[float, float] | None = None,
) -> dict:
    """Unified edge-overlay detector + aspect-preserving Smart Safe-Zoom + Directional Pan solver."""
    if not frames_bgr:
        return {
            "letterbox_ratio": 0.0,
            "has_corner_bug": False,
            "has_burned_subs": False,
            "has_streamer_pip": False,
            "crop_zoom": 1.0,
            "crop_offset_x": 0.0,
            "crop_offset_y": 0.0,
            "overlay_cropped_out": False,
        }

    h, w = frames_bgr[0].shape[:2]
    lb_ratio, p_left, p_right, corner_boxes, has_bug = _detect_letterbox_and_corners(frames_bgr)
    lb_each = lb_ratio * 0.5

    samples = np.linspace(0, len(frames_bgr) - 1, min(5, len(frames_bgr)), dtype=int)
    bands = [detect_edge_text_bands(frames_bgr[i]) for i in samples]
    row_sets = [b["rows"] for b in bands]
    required = max(1, (2 * len(row_sets) + 2) // 3)

    all_bases = set().union(*row_sets) if row_sets else set()
    edge_required = min(required, 2) if len(row_sets) >= 2 else 1
    persistent_bases = {
        base
        for base in all_bases
        if sum(any(abs(y - base) <= 6 for y in rows) for rows in row_sets) >= edge_required
    }
    txt_top = 0.0
    txt_bot = 0.0
    for b in bands:
        for t_px, b_px, base_px in b["top_lines"]:
            if base_px in persistent_bases:
                txt_top = max(txt_top, b_px / 360.0)
        for t_px, b_px, base_px in b["bot_lines"]:
            if base_px in persistent_bases:
                txt_bot = max(txt_bot, (360.0 - t_px) / 360.0)

    has_edge_subs = bool(persistent_bases)
    has_center_text = sum(1 for b in bands if b["has_center_text"]) >= edge_required
    has_burned_subs = bool(has_edge_subs or has_center_text)

    pip_boxes = _detect_pip_boxes(frames_bgr, face_cascade)
    has_pip = bool(pip_boxes)

    # Combine all edge exclusions cleanly; corner bugs & PiP are passed as corner_boxes
    top_m = max(lb_each if lb_each > 0.03 else 0.0, txt_top)
    bot_m = max(lb_each if lb_each > 0.03 else 0.0, txt_bot)

    # Face safety guard: never slice through a main subject's head/face in frame
    if face_cascade is not None and top_m > 0.02:
        fg = cv2.resize(cv2.cvtColor(frames_bgr[len(frames_bgr) // 2], cv2.COLOR_BGR2GRAY), (320, 180))
        faces = face_cascade.detectMultiScale(fg, scaleFactor=1.15, minNeighbors=4, minSize=(20, 20))
        for _, fy, _, fh in faces:
            face_top_norm = max(0.0, (float(fy) - 0.15 * float(fh)) / 180.0)
            if top_m > face_top_norm and txt_top > 0.0:
                # Top crop would chop off a visible person's head; mark overlay uncroppable instead of beheading
                has_center_text = True
                top_m = lb_each if lb_each > 0.03 else 0.0
                break
    solve = compute_safe_crop_transform(
        width=w,
        height=h,
        margins=(p_left, p_right, top_m, bot_m),
        corner_boxes=corner_boxes + pip_boxes,
        has_center_text=has_center_text,
        focal_xy=focal_xy,
    )

    overlay_cropped_out = bool(
        (has_burned_subs or has_pip)
        and (not has_center_text)
        and solve["fits_budget"]
        and solve["crop_zoom"] > 1.01
    )

    return {
        "letterbox_ratio": lb_ratio,
        "has_corner_bug": has_bug,
        "has_burned_subs": has_burned_subs,
        "has_streamer_pip": has_pip,
        "crop_zoom": solve["crop_zoom"],
        "crop_offset_x": solve["crop_offset_x"],
        "crop_offset_y": solve["crop_offset_y"],
        "overlay_cropped_out": overlay_cropped_out,
    }


def _detect_subject_center_and_gaze(img_bgr: np.ndarray, face_cascade, profile_cascade=None, hog_person=None) -> tuple[list[float], float]:
    """Locate normalized visual salience center [x, y] and gaze direction (-1 left, 0 neutral, +1 right)."""
    h, w = img_bgr.shape[:2]
    if h == 0 or w == 0:
        return [0.5, 0.45], 0.0
    gray = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2GRAY)
    scale = 320.0 / max(w, h)
    if scale < 1.0:
        gray = cv2.resize(gray, (max(16, int(w * scale)), max(16, int(h * scale))))
    gh, gw = gray.shape[:2]

    if face_cascade is not None:
        faces = face_cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(18, 18))
        if len(faces) > 0:
            fx, fy, fw, fh = max(faces, key=lambda r: r[2] * r[3])
            return [round(float((fx + 0.5 * fw) / gw), 4), round(float((fy + 0.5 * fh) / gh), 4)], 0.0

    if profile_cascade is not None:
        p_left = profile_cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(18, 18))
        if len(p_left) > 0:
            fx, fy, fw, fh = max(p_left, key=lambda r: r[2] * r[3])
            return [round(float((fx + 0.5 * fw) / gw), 4), round(float((fy + 0.5 * fh) / gh), 4)], -1.0
        p_right = profile_cascade.detectMultiScale(cv2.flip(gray, 1), scaleFactor=1.15, minNeighbors=4, minSize=(18, 18))
        if len(p_right) > 0:
            fx, fy, fw, fh = max(p_right, key=lambda r: r[2] * r[3])
            cx_orig = gw - (fx + 0.5 * fw)
            return [round(float(cx_orig / gw), 4), round(float((fy + 0.5 * fh) / gh), 4)], 1.0

    if hog_person is not None and gw >= 64 and gh >= 128:
        try:
            rects, _ = hog_person.detectMultiScale(gray, winStride=(16, 16), padding=(8, 8), scale=1.08)
            if len(rects) > 0:
                px, py, pw, ph = max(rects, key=lambda r: r[2] * r[3])
                return [round(float((px + 0.5 * pw) / gw), 4), round(float((py + 0.35 * ph) / gh), 4)], 0.0
        except Exception:
            pass

    gx = cv2.Sobel(gray, cv2.CV_32F, 1, 0, ksize=3)
    gy = cv2.Sobel(gray, cv2.CV_32F, 0, 1, ksize=3)
    energy = np.hypot(gx, gy)
    tot = float(energy.sum())
    if tot <= 1e-4:
        return [0.5, 0.45], 0.0
    ys, xs = np.mgrid[0:gh, 0:gw]
    cx = float((energy * xs).sum() / tot) / float(gw)
    cy = float((energy * ys).sum() / tot) / float(gh)
    return [round(cx, 4), round(cy, 4)], 0.0


def analyze_micro_editing_signals(
    frames_bgr: list[np.ndarray],
    face_cascade,
    profile_cascade=None,
    hog_person=None,
) -> dict:
    """Compute eye_start, eye_end, gaze_dir, cam_vec [dx, dy, dz], and action_curve."""
    if not frames_bgr:
        return {
            "cam_vec": [0.0, 0.0, 0.0],
            "eye_start": [0.5, 0.45],
            "eye_end": [0.5, 0.45],
            "gaze_dir": 0.0,
            "action_curve": [],
        }

    eye_start, gaze_s = _detect_subject_center_and_gaze(frames_bgr[0], face_cascade, profile_cascade, hog_person)
    eye_end, gaze_e = _detect_subject_center_and_gaze(frames_bgr[-1], face_cascade, profile_cascade, hog_person)
    gaze_dir = gaze_e if abs(gaze_e) > 0.1 else gaze_s

    if len(frames_bgr) < 2:
        return {
            "cam_vec": [0.0, 0.0, 0.0],
            "eye_start": eye_start,
            "eye_end": eye_end,
            "gaze_dir": float(gaze_dir),
            "action_curve": [0.0],
        }

    grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90), interpolation=cv2.INTER_AREA) for f in frames_bgr]
    h, w = 90, 160
    ys, xs = np.mgrid[0:h, 0:w]
    rx = (xs - w * 0.5) / (w * 0.5)
    ry = (ys - h * 0.5) / (h * 0.5)
    dxs, dys, dzs, curve = [], [], [], []
    for k in range(len(grays) - 1):
        flow = cv2.calcOpticalFlowFarneback(grays[k], grays[k + 1], None, 0.5, 2, 13, 2, 5, 1.1, 0)
        fx, fy = flow[:, :, 0], flow[:, :, 1]
        mag = float(np.mean(np.sqrt(fx * fx + fy * fy)))
        curve.append(round(min(1.0, mag / 6.0), 4))
        dxs.append(float(-np.median(fx) / 4.0))
        dys.append(float(-np.median(fy) / 4.0))
        dzs.append(float(np.mean(fx * rx + fy * ry) / 4.0))

    cam_vec = [
        round(float(np.clip(np.mean(dxs), -1.0, 1.0)), 4),
        round(float(np.clip(np.mean(dys), -1.0, 1.0)), 4),
        round(float(np.clip(np.mean(dzs), -1.0, 1.0)), 4),
    ]
    return {
        "cam_vec": cam_vec,
        "eye_start": eye_start,
        "eye_end": eye_end,
        "gaze_dir": float(gaze_dir),
        "action_curve": curve,
    }


def estimate_shot_size(img_bgr: np.ndarray, face_cascade, profile_cascade=None, hog_person=None) -> str:
    h, w = img_bgr.shape[:2]
    if h == 0 or w == 0:
        return "UNKNOWN"
    gray = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2GRAY)
    scale = 480.0 / max(w, h)
    if scale < 1.0:
        gray = cv2.resize(gray, (int(w * scale), int(h * scale)))
    gh, gw = gray.shape[:2]

    max_face_ratio = 0.0
    if face_cascade is not None:
        faces = face_cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(20, 20))
        if len(faces) > 0:
            max_face_ratio = max((fw * fh) for (_, _, fw, fh) in faces) / float(max(1, gw * gh))
    if max_face_ratio == 0.0 and profile_cascade is not None:
        p1 = profile_cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(20, 20))
        p2 = profile_cascade.detectMultiScale(cv2.flip(gray, 1), scaleFactor=1.15, minNeighbors=4, minSize=(20, 20))
        all_p = list(p1) + list(p2)
        if all_p:
            max_face_ratio = max((fw * fh) for (_, _, fw, fh) in all_p) / float(max(1, gw * gh))

    if max_face_ratio >= 0.075:
        return "CU"
    if max_face_ratio >= 0.018:
        return "MS"
    if max_face_ratio > 0.0:
        return "WS"

    # Full-body / side / back figure detection via HOG person descriptor when face isn't visible
    if hog_person is not None and gw >= 64 and gh >= 128:
        try:
            rects, _ = hog_person.detectMultiScale(gray, winStride=(16, 16), padding=(8, 8), scale=1.08)
            if len(rects) > 0:
                max_h_ratio = max(ph for (_, _, _, ph) in rects) / float(max(1, gh))
                if max_h_ratio >= 0.72:
                    return "MS"
                return "WS"
        except Exception:
            pass

    # Fallback heuristic: center-vs-outer edge concentration (shallow DOF close-up vs busy wide shot)
    edges = cv2.Canny(gray, 80, 180)
    cy0, cy1 = gh // 4, (3 * gh) // 4
    cx0, cx1 = gw // 4, (3 * gw) // 4
    center_e = float(edges[cy0:cy1, cx0:cx1].mean())
    outer_e = float(edges.mean()) + 1e-5
    focus_ratio = center_e / outer_e
    if focus_ratio >= 1.45:
        return "CU"
    if focus_ratio >= 1.05:
        return "MS"
    return "WS"


def _read_wav_as_float32(wav_path: Path) -> np.ndarray:
    """Read 16kHz mono PCM16 WAV via Python wave module to avoid PyAV metadata_errors."""
    with wave.open(str(wav_path), "rb") as wf:
        raw = wf.readframes(wf.getnframes())
    pcm = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    return pcm


def compute_optical_flow_direction(frames_bgr: list[np.ndarray]) -> str:
    """Estimate dominant camera/motion direction across sampled frames using Farneback optical flow."""
    if len(frames_bgr) < 2:
        return "static_locked"
    grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90), interpolation=cv2.INTER_AREA) for f in frames_bgr]
    h, w = 90, 160
    ys, xs = np.mgrid[0:h, 0:w]
    rx = (xs - w * 0.5) / (w * 0.5)
    ry = (ys - h * 0.5) / (h * 0.5)

    dxs: list[float] = []
    dys: list[float] = []
    zooms: list[float] = []
    mags: list[float] = []
    for k in range(len(grays) - 1):
        flow = cv2.calcOpticalFlowFarneback(grays[k], grays[k + 1], None, 0.5, 2, 13, 2, 5, 1.1, 0)
        fx = flow[:, :, 0]
        fy = flow[:, :, 1]
        mag = np.sqrt(fx * fx + fy * fy)
        mags.append(float(np.mean(mag)))
        dxs.append(float(np.median(fx)))
        dys.append(float(np.median(fy)))
        zooms.append(float(np.mean(fx * rx + fy * ry)))

    mean_mag = float(np.mean(mags))
    if mean_mag < 0.25:
        return "static_locked"
    mean_dx = float(np.mean(dxs))
    mean_dy = float(np.mean(dys))
    mean_zoom = float(np.mean(zooms))

    if abs(mean_zoom) > 0.38 and abs(mean_zoom) > max(abs(mean_dx), abs(mean_dy)) * 0.75:
        return "zoom_in" if mean_zoom > 0 else "zoom_out"
    if abs(mean_dx) >= abs(mean_dy) and abs(mean_dx) >= 0.45:
        # Image shifts left -> camera pans right; image shifts right -> camera pans left
        return "pan_right" if mean_dx < 0 else "pan_left"
    if abs(mean_dy) >= 0.40:
        return "tilt_down" if mean_dy < 0 else "tilt_up"
    return "handheld_dynamic"


def _decode_audio_16k_in_ram(media_path: str) -> np.ndarray:
    """Decode 16kHz mono s16le PCM directly into RAM via FFmpeg pipe:1 (no temp files)."""
    cmd = [
        "ffmpeg", "-hide_banner", "-loglevel", "error",
        "-i", media_path,
        "-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1",
    ]
    try:
        proc = subprocess.run(cmd, capture_output=True, timeout=60)
    except Exception:
        return np.zeros(0, dtype=np.float32)
    if proc.returncode != 0 or len(proc.stdout) < 32:
        return np.zeros(0, dtype=np.float32)
    usable = len(proc.stdout) - (len(proc.stdout) % 2)
    return np.frombuffer(proc.stdout[:usable], dtype=np.int16).astype(np.float32) / 32768.0


def timed_audio_evidence(media_path, windows_ms, pcm_16k=None):
    """Decode once, align short acoustic measurements to each take. Empty means unknown."""
    audio = pcm_16k if pcm_16k is not None else _decode_audio_16k_in_ram(media_path)
    spans = [[] for _ in windows_ms]
    if not windows_ms or not audio.size:
        return [[] for _ in windows_ms], spans
    ranges, owners = [], []
    for idx, (start, end) in enumerate(windows_ms):
        stop = min(end, audio.size // 16)
        if not 0 <= start < stop:
            continue
        step = max(500, (stop - start + 119) // 120)
        for lo in range(start, stop, step):
            hi = min(lo + step, stop)
            if hi - lo >= 20:
                ranges.append((lo, hi))
                owners.append((idx, start))
    tags = extract_audio_tags_in_ram(media_path, windows_ms + ranges, pcm_16k=audio)
    for (idx, origin), (lo, hi), labels in zip(owners, ranges, tags[len(windows_ms):]):
        samples = audio[lo * 16:hi * 16]
        if not np.isfinite(samples).all():
            continue
        rms = float(np.sqrt(np.mean(samples ** 2)))
        spans[idx].append(dict(start_ms=lo-origin, end_ms=hi-origin, tags=labels,
                               rms_db=round(float(20*np.log10(max(rms, 1e-5))), 2),
                               clipped_fraction=round(float(np.mean(np.abs(samples) >= 0.999)), 5)))
    return tags[:len(windows_ms)], spans


def extract_audio_tags_in_ram(
    media_path: str,
    windows_ms: list[tuple[int, int]],
    pcm_16k: np.ndarray | None = None,
) -> list[list[str]]:
    """Classify acoustic events per shot window in RAM using pure NumPy/SciPy DSP (or CLAP if installed)."""
    if not windows_ms:
        return []
    audio = pcm_16k if (pcm_16k is not None and pcm_16k.size > 0) else _decode_audio_16k_in_ram(media_path)
    if audio.size == 0:
        return [[] for _ in windows_ms]

    sr = 16000
    global_rms = float(np.sqrt(np.mean(audio ** 2))) + 1e-6
    tags_per_window: list[list[str]] = []

    for s_ms, e_ms in windows_ms:
        i0 = max(0, min(audio.size - 1, int(s_ms * 16)))
        i1 = max(i0 + 1, min(audio.size, int(e_ms * 16)))
        seg = audio[i0:i1]
        if seg.size < 320:
            tags_per_window.append([])
            continue

        rms = float(np.sqrt(np.mean(seg ** 2)))
        rms_db = 20.0 * np.log10(max(rms, 1e-5))
        peak = float(np.max(np.abs(seg)))
        crest = peak / max(rms, 1e-5)

        # Spectral centroid + flatness on up to 2s slice
        chunk = seg[: min(seg.size, sr * 2)]
        win = np.hanning(chunk.size).astype(np.float32)
        spec = np.abs(np.fft.rfft(chunk * win)) + 1e-9
        freqs = np.fft.rfftfreq(chunk.size, d=1.0 / sr)
        centroid = float(np.sum(freqs * spec) / np.sum(spec))
        flatness = float(np.exp(np.mean(np.log(spec))) / np.mean(spec))

        tags: list[str] = []
        if rms_db < -42.0:
            tags.append("dramatic_silence")
        else:
            if crest >= 7.5 and rms > global_rms * 0.8:
                tags.append("impact_hit")
            if rms > global_rms * 1.35 and centroid < 2200.0 and flatness < 0.25:
                tags.append("music_swell")
            if centroid >= 2600.0 and flatness >= 0.22 and rms_db > -28.0:
                tags.append("high_energy_sfx")
            if flatness >= 0.30 and -38.0 <= rms_db <= -18.0 and crest < 6.5:
                tags.append("crowd_or_ambience")
            if 300.0 <= centroid <= 2400.0 and 3.2 <= crest <= 8.5 and rms_db > -34.0:
                tags.append("dialogue_active")
        tags_per_window.append(tags[:3])

    return tags_per_window

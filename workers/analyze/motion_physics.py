from __future__ import annotations

from pathlib import Path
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


def detect_letterbox_and_corner_bug(frames_bgr: list[np.ndarray]) -> tuple[float, bool, float]:
    """Detect top/bottom letterbox black bars and static TV/channel corner watermarks."""
    if not frames_bgr:
        return 0.0, False, 1.0

    # 1. Letterbox detection from middle frame luminance strips
    mid = frames_bgr[len(frames_bgr) // 2]
    gray_mid = cv2.cvtColor(mid, cv2.COLOR_BGR2GRAY)
    gh, gw = gray_mid.shape[:2]
    mid_band_mean = float(gray_mid[gh // 4 : (3 * gh) // 4, :].mean())
    bar_frac = 0.0
    if mid_band_mean > 28.0:
        row_means = gray_mid.mean(axis=1)
        max_check = int(gh * 0.18)
        top_dark = 0
        for r in range(max_check):
            if row_means[r] < 14.0:
                top_dark += 1
            else:
                break
        bot_dark = 0
        for r in range(gh - 1, gh - 1 - max_check, -1):
            if row_means[r] < 14.0:
                bot_dark += 1
            else:
                break
        if top_dark >= max(4, int(gh * 0.04)) and bot_dark >= max(4, int(gh * 0.04)):
            bar_frac = min(top_dark, bot_dark) / float(max(1, gh))

    letterbox_ratio = round(2.0 * bar_frac, 4)
    crop_zoom = 1.0
    if bar_frac > 0.03:
        crop_zoom = min(1.34, 1.0 / max(0.72, 1.0 - 2.0 * bar_frac))

    # 2. Corner TV/channel bug detection (4 corners 12% x 14% with high Canny edge density & low temporal variance)
    has_corner_bug = False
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
            if len(small_grays) >= 2:
                rois = [g[y0:y1, x0:x1].astype(np.float32) for g in small_grays]
                temporal_diff = float(np.mean([np.abs(rois[k + 1] - rois[k]).mean() for k in range(len(rois) - 1)]))
                if temporal_diff < 12.0:
                    has_corner_bug = True
                    break
            else:
                has_corner_bug = True
                break

    if has_corner_bug:
        crop_zoom = max(crop_zoom, 1.12)

    return letterbox_ratio, has_corner_bug, round(float(crop_zoom), 4)


def detect_burned_subs_and_pip(frames_bgr: list[np.ndarray], face_cascade) -> tuple[bool, bool]:
    """Detect burned-in lower/upper subtitles and fixed corner streamer webcam PiP boxes."""
    if not frames_bgr:
        return False, False

    sample_f = frames_bgr[:3]
    small_grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (320, 180)) for f in sample_f]
    sh, sw = 180, 320

    # 1. Burned-in subtitles / news tickers: horizontal glyph clusters across >= 2/3 sampled frames
    horiz_kernel = cv2.getStructuringElement(cv2.MORPH_RECT, (7, 2))
    sub_hits = 0
    for g in small_grays:
        edges = cv2.Canny(g, 110, 220)
        bands = [
            edges[int(sh * 0.76) : int(sh * 0.96), int(sw * 0.12) : int(sw * 0.88)],
            edges[int(sh * 0.02) : int(sh * 0.16), int(sw * 0.12) : int(sw * 0.88)],
        ]
        band_hit = False
        for band in bands:
            dil = cv2.dilate(band, horiz_kernel, iterations=1)
            cnts, _ = cv2.findContours(dil, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
            glyph_cnt = 0
            for c in cnts:
                _, _, cw_b, ch_b = cv2.boundingRect(c)
                if 6 <= cw_b <= 95 and 5 <= ch_b <= 26 and cw_b >= ch_b:
                    glyph_cnt += 1
            if glyph_cnt >= 3:
                band_hit = True
                break
        if band_hit:
            sub_hits += 1
    has_burned_subs = sub_hits >= max(1, (len(small_grays) * 2) // 3)

    # 2. Streamer PiP box: face inside a corner + sharp persistent vertical/horizontal box edge
    has_streamer_pip = False
    mid_g = small_grays[len(small_grays) // 2]
    edges_mid = cv2.Canny(mid_g, 90, 190)
    bw, bh = int(sw * 0.30), int(sh * 0.30)
    corner_rois = [
        (0, bh, 0, bw),
        (0, bh, sw - bw, sw),
        (sh - bh, sh, 0, bw),
        (sh - bh, sh, sw - bw, sw),
    ]
    if face_cascade is not None:
        faces = face_cascade.detectMultiScale(mid_g, scaleFactor=1.12, minNeighbors=3, minSize=(18, 18))
        for fx, fy, fw, fh in faces:
            cx_f = fx + fw * 0.5
            cy_f = fy + fh * 0.5
            for y0, y1, x0, x1 in corner_rois:
                if x0 <= cx_f <= x1 and y0 <= cy_f <= y1:
                    # Verify straight border along inner boundary of the corner quadrant
                    inner_x = x1 - 2 if x0 == 0 else x0 + 2
                    inner_y = y1 - 2 if y0 == 0 else y0 + 2
                    v_line = float((edges_mid[y0:y1, max(0, inner_x - 3) : min(sw, inner_x + 3)] > 0).mean())
                    h_line = float((edges_mid[max(0, inner_y - 3) : min(sh, inner_y + 3), x0:x1] > 0).mean())
                    if v_line >= 0.20 or h_line >= 0.20:
                        has_streamer_pip = True
                        break
            if has_streamer_pip:
                break

    return bool(has_burned_subs), bool(has_streamer_pip)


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

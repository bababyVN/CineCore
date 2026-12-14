"""Deep GPU analyzer for CineCore MediaAtoms:
- faster-whisper (speech transcript + lip-flap detection per shot)
- OpenCV multi-frame 15%/50%/85% physics (luma, motion_energy, Haar CU/MS/WS, pHash, 320x180 thumbs)
- SigLIP2-So400m-384 temporal mean-pooled visual embeddings & text query encoding
"""
from __future__ import annotations

import argparse
import base64
import gc
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import urllib.request
import wave
from collections import defaultdict
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn.functional as F
from PIL import Image
from transformers import AutoModel, AutoProcessor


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


_VIBE_PROBES = [
    ("tense_suspense", "a dark tense thriller scene filled with suspense, anxiety, fear, or danger"),
    ("sad_melancholic", "a sad emotional melancholic scene showing grief, loneliness, tears, or tragedy"),
    ("joyful_warm", "a warm joyful uplifting moment with smiles, friendship, celebration, or hope"),
    ("funny_absurd", "a funny humorous comedic situation with an amusing reaction or absurd contrast"),
    ("epic_dramatic", "an intense dramatic action scene with high stakes, confrontation, or massive scale"),
    ("calm_reflective", "a calm peaceful reflective scene with quiet nature, stillness, or contemplation"),
    ("shock_horror", "a shocking disturbing crime scene, arrest, chaos, or frightening investigation"),
    ("curious_mysterious", "an intriguing mysterious investigation uncovering hidden clues, shadows, or secrets"),
    ("informative_explainer", "factual documentary evidence, map, chart, campus, office, or real-world reportage"),
]

_COMP_PROBES = [
    ("aerial_drone", "an aerial drone bird-eye wide view from high above buildings, roads, or landscapes"),
    ("wide_establishing", "a wide establishing cinematic shot showing an entire room, street, building, or environment"),
    ("medium_shot", "a medium shot framing one or two people from the waist up interacting in a scene"),
    ("portrait_closeup", "a tight close-up portrait focused sharply on a person's face and facial expression"),
    ("crowd_scene", "a crowded scene with many people gathered together, detained, working, or protesting"),
    ("over_the_shoulder", "an over-the-shoulder perspective or point-of-view looking toward a person or computer screen"),
    ("screen_graphic", "a graphic chart, smartphone screen close-up, map diagram, or news headline overlay"),
    ("minimal_clean", "a clean minimalist frame with strong empty negative space around a clear subject"),
]

_FOOTAGE_PROBES = [
    ("cinematic_film", "a cinematic narrative movie film frame with theatrical lighting and color grading"),
    ("documentary_real", "authentic real-world documentary footage, investigative journalism, or street reality"),
    ("interview_talking", "a person sitting in an interview or speaking directly to a camera microphone"),
    ("news_broadcast", "a television news broadcast segment, studio anchor desk, press conference, or lower-third banner"),
    ("archival_photo", "a still photograph, historical archive photo, aerial photo, or editorial still image"),
    ("behind_the_scenes", "behind the scenes film crew holding cameras, boom mics, clapperboards, or studio lighting gear on set"),
    ("text_heavy_slide", "a text-heavy presentation slide, title card, warning screen, or graphic poster with big text"),
    ("gameplay_or_cgi", "a video game screenshot, 3D CGI animation, or synthetic virtual interface"),
]

_LIGHTING_PROBES = [
    ("dramatic_lowkey", "dramatic low-key lighting with deep shadows and moody chiaroscuro contrast"),
    ("natural_daylight", "natural outdoor daylight or bright even ambient light"),
    ("neon_night", "nighttime scene illuminated by neon signs, screens, or city lights"),
    ("golden_warm", "warm golden indoor tungsten or sunset light"),
    ("overcast_cold", "cold overcast blue-grey lighting or sterile fluorescent room light"),
    ("studio_flat", "bright even studio or newsroom lighting"),
]


def _encode_probe_bank(model, processor, device: str, probes: list[tuple[str, str]]) -> tuple[list[str], torch.Tensor]:
    labels = [p[0] for p in probes]
    prompts = [p[1].lower() for p in probes]
    inp = processor(
        text=prompts,
        padding="max_length",
        max_length=64,
        truncation=True,
        return_tensors="pt",
    ).to(device)
    with torch.no_grad():
        feats = model.get_text_features(**inp)
        if hasattr(feats, "pooler_output"):
            feats = feats.pooler_output
        feats = F.normalize(feats.float(), p=2, dim=-1).cpu()
    return labels, feats


def _infer_intents(vibes: list[str], footage_type: str, motion: float, is_photo: bool) -> list[str]:
    intents: list[str] = []
    top_v = vibes[0] if vibes else ""
    vset = set(vibes)
    if top_v in ("curious_mysterious", "shock_horror") or "curious_mysterious" in vset:
        intents.append("hook_curiosity")
    if top_v in ("epic_dramatic", "tense_suspense") or motion >= 0.08:
        intents.append("dramatic_action")
    if top_v in ("sad_melancholic", "calm_reflective") or (is_photo and top_v != "funny_absurd"):
        intents.append("emotional_breathe")
    if "funny_absurd" in vset:
        intents.append("comedy_punchline")
    if "joyful_warm" in vset:
        intents.append("upbeat_fun")
    if footage_type in ("news_broadcast", "documentary_real", "interview_talking", "archival_photo") or "informative_explainer" in vset:
        intents.append("explainer_story")
    if not intents or "standard_broll" not in intents:
        intents.append("standard_broll")
    return intents[:3]


_BTS_TITLE_HINTS = (
    "making film", "making of", "behind the scenes", "bts",
    "hậu trường", "花絮", "拍摄现场", "メイキング", "메이킹", "detrás de cámaras", "tournage",
)


def _calibrate_scores(mat: torch.Tensor) -> torch.Tensor:
    """Mean-centered Z-score calibration across batch so emotions/compositions don't collapse onto 1-2 dominant prompts."""
    if mat.ndim != 2 or mat.shape[0] < 6:
        return mat
    col_mean = mat.mean(dim=0, keepdim=True)
    col_std = mat.std(dim=0, keepdim=True).clamp(min=0.012)
    z = (mat - col_mean) / col_std
    return 0.70 * z + 0.30 * (mat * 12.0)


def apply_semantic_topic_gate(
    model,
    processor,
    device: str,
    emb_matrix: torch.Tensor,
    atoms: list[dict],
    target_indices: list[int],
    topic: str,
    threshold: float = 0.068,
) -> int:
    """Filter off-topic auto-hunted web photos immediately at ingest using GPU SigLIP2 topic alignment."""
    topic_clean = (topic or "").strip()
    if not topic_clean or not target_indices or emb_matrix.numel() == 0:
        return 0
    topic_words = {
        "".join(ch for ch in w.lower() if ch.isalnum())
        for w in topic_clean.split()
    }
    topic_words = {w for w in topic_words if len(w) >= 3}

    topic_low = topic_clean.lower()
    t_prompts = [
        topic_low,
        f"a photo of {topic_low}",
        f"real documentary or cinematic scene about {topic_low}",
    ]
    ti = processor(text=t_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
    with torch.no_grad():
        tf = model.get_text_features(**ti)
        if hasattr(tf, "pooler_output"):
            tf = tf.pooler_output
        tf = F.normalize(tf.float(), p=2, dim=-1).cpu()

    sims = (emb_matrix @ tf.T).max(dim=1).values
    blocked = 0
    web_tags = {"wikimedia", "openverse", "web", "news", "duckduckgo", "ddg", "cc", "wikipedia"}
    for row_i, atom_idx in enumerate(target_indices):
        a = atoms[atom_idx]
        if a.get("kind") != "photo":
            continue
        tags_low = {str(t).lower() for t in (a.get("tags") or [])}
        if not (tags_low & web_tags):
            continue
        title_words = {
            "".join(ch for ch in w.lower() if ch.isalnum())
            for w in str(a.get("source_title", "")).split()
        }
        has_title_overlap = bool(topic_words & title_words)
        tsim = float(sims[row_i].item())
        if tsim < threshold and not has_title_overlap:
            a["clean"] = False
            tags = list(a.get("tags") or [])
            if "off_topic_gate" not in tags:
                tags.append("off_topic_gate")
            a["tags"] = tags
            blocked += 1
    if blocked:
        print(f"SigLIP2 Topic Gate blocked {blocked} off-topic web photo(s) for topic='{topic_clean}'.", flush=True)
    return blocked


def run_5d_scene_card_probes(
    model,
    processor,
    device: str,
    emb_matrix: torch.Tensor,
    atoms: list[dict],
    target_indices: list[int],
    phys_by_idx: dict[int, dict],
) -> int:
    """Stamp zero-shot GPU 5D SceneCards (emotion, composition, footage_type, color/lighting, aesthetic) onto clean atoms."""
    if not target_indices or emb_matrix.numel() == 0:
        return 0

    v_lbl, v_mat = _encode_probe_bank(model, processor, device, _VIBE_PROBES)
    c_lbl, c_mat = _encode_probe_bank(model, processor, device, _COMP_PROBES)
    f_lbl, f_mat = _encode_probe_bank(model, processor, device, _FOOTAGE_PROBES)
    l_lbl, l_mat = _encode_probe_bank(model, processor, device, _LIGHTING_PROBES)

    v_scores = _calibrate_scores(emb_matrix @ v_mat.T)
    c_scores = _calibrate_scores(emb_matrix @ c_mat.T)
    f_scores = emb_matrix @ f_mat.T
    l_scores = emb_matrix @ l_mat.T

    updated = 0
    for row_i, atom_idx in enumerate(target_indices):
        a = atoms[atom_idx]
        if not a.get("clean", True):
            continue
        existing = a.get("scene_card")
        if isinstance(existing, dict) and existing.get("vlm_verified_clean") and not existing.get("auto_inferred", True):
            continue

        vs = v_scores[row_i]
        top2_v = torch.topk(vs, k=min(2, len(v_lbl))).indices.tolist()
        vibes = [v_lbl[k] for k in top2_v]

        comp = c_lbl[int(torch.argmax(c_scores[row_i]).item())]
        is_photo = a.get("kind") == "photo"

        f_row = f_scores[row_i].clone()
        if is_photo:
            arch_i = f_lbl.index("archival_photo")
            f_row[arch_i] += 0.015
        else:
            bts_i = f_lbl.index("behind_the_scenes")
            ttl_low = str(a.get("source_title", "")).lower()
            if any(h in ttl_low for h in _BTS_TITLE_HINTS):
                f_row[bts_i] += 0.08
        footage_type = f_lbl[int(torch.argmax(f_row).item())]
        lighting_mood = l_lbl[int(torch.argmax(l_scores[row_i]).item())]

        phys = phys_by_idx.get(atom_idx, {})
        color_mood = phys.get("color_mood", "vibrant_bright")
        aesthetic_score = float(phys.get("aesthetic_score", 6.0))
        motion = float(a.get("motion_energy", 0.0) or 0.0)
        camera_movement = phys.get("camera_movement", "still_photo" if is_photo else "slow_cinematic")
        focal_balance = phys.get("focal_balance", "centered_subject")

        intents = _infer_intents(vibes, footage_type, motion, is_photo)
        title_short = " ".join(str(a.get("source_title", "")).split())[:64]
        lit_act = f"[{footage_type} | {comp} | {color_mood} | {vibes[0]}] {title_short}".strip()

        a["scene_card"] = {
            "literal_action": lit_act,
            "vibes": vibes,
            "camera_movement": camera_movement,
            "color_mood": color_mood,
            "aesthetic_score": aesthetic_score,
            "vlm_verified_clean": False,
            "best_for_intents": intents,
            "composition": comp,
            "footage_type": footage_type,
            "lighting_mood": lighting_mood,
            "focal_balance": focal_balance,
            "auto_inferred": True,
        }
        updated += 1
    return updated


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


def analyze_atoms(atoms_path: Path, out_path: Path, thumbs_dir: Path, model_id: str, no_whisper: bool, topic: str = "") -> None:
    atoms: list[dict] = json.loads(atoms_path.read_text(encoding="utf-8"))
    if not atoms:
        out_path.write_text("[]", encoding="utf-8")
        return

    thumbs_dir.mkdir(parents=True, exist_ok=True)
    device = "cuda" if torch.cuda.is_available() else "cpu"

    # Stage 1: faster-whisper ONCE per unique local video WITHOUT sidecar .srt, then unload before SigLIP2
    source_segments: dict[str, list[tuple[int, int, str]]] = {}
    source_audio_rms: dict[str, np.ndarray] = {}
    has_sidecar_srt = {
        a["uri"]: bool(a.get("uri")) and Path(a["uri"]).with_suffix(".srt").is_file()
        for a in atoms
        if a.get("kind") == "video" and a.get("uri")
    }
    if not no_whisper:
        unique_videos = sorted(
            {
                a["uri"]
                for a in atoms
                if a.get("kind") == "video"
                and a.get("uri")
                and Path(a["uri"]).is_file()
                and not has_sidecar_srt.get(a["uri"], False)
            }
        )
        if unique_videos:
            from faster_whisper import WhisperModel
            compute_type = "float16" if device == "cuda" else "int8"
            w_model = WhisperModel("small", device=device, compute_type=compute_type)
            with tempfile.TemporaryDirectory(prefix="cc_whisper_") as tmpd:
                for vi, vpath in enumerate(unique_videos):
                    segs: list[tuple[int, int, str]] = []
                    try:
                        tmp_wav = Path(tmpd) / f"src_{vi:03d}.wav"
                        subprocess.run(
                            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", vpath, "-vn", "-ac", "1", "-ar", "16000", str(tmp_wav)],
                            check=True,
                        )
                        audio_np = _read_wav_as_float32(tmp_wav)
                        if audio_np.size > 0:
                            source_audio_rms[vpath] = audio_np
                            segments, _ = w_model.transcribe(audio_np, beam_size=1, vad_filter=True)
                            for seg in segments:
                                txt = (seg.text or "").strip()
                                if txt:
                                    segs.append((int(seg.start * 1000), int(seg.end * 1000), txt))
                    except Exception as exc:
                        print(f"whisper warn {Path(vpath).name}: {exc}", flush=True)
                    source_segments[vpath] = segs
            del w_model
            gc.collect()
            if device == "cuda":
                torch.cuda.empty_cache()

    # Map transcript & lip-flap onto each local video atom (skip virtual sprite atoms which carry transcript already)
    for a in atoms:
        if a.get("kind") != "video":
            a["has_lip_flap"] = False
            a["transcript"] = ""
            continue
        if not a.get("uri"):
            continue
        if has_sidecar_srt.get(a["uri"], False):
            continue
        segs = source_segments.get(a["uri"], [])
        s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
        dur = max(1, e_ms - s_ms)
        overlap_ms = 0
        texts: list[str] = []
        for ts, te, txt in segs:
            ov = min(e_ms, te) - max(s_ms, ts)
            if ov > 0:
                overlap_ms += ov
                texts.append(txt)
        a["transcript"] = " ".join(texts).strip()
        a["has_lip_flap"] = (overlap_ms / float(dur)) >= 0.35
        apcm = source_audio_rms.get(a["uri"])
        if apcm is not None and apcm.size > 0:
            i0 = max(0, min(apcm.size - 1, int(s_ms * 16)))
            i1 = max(i0 + 1, min(apcm.size, int(e_ms * 16)))
            rms = float(np.sqrt(np.mean(apcm[i0:i1] ** 2))) if i1 > i0 else 0.0
            a["audio_db"] = round(float(20.0 * np.log10(max(rms, 1e-4))), 2)

    # Stage 2: OpenCV multi-frame sampling (15%, 50%, 85%) for physics, CU/MS/WS, pHash & thumbs
    face_cascade = _load_face_cascade()
    profile_cascade, hog_person = _load_profile_and_hog()
    by_uri: dict[str, list[int]] = defaultdict(list)
    for idx, a in enumerate(atoms):
        by_uri[a["uri"]].append(idx)

    sampled_pil_groups: list[list[Image.Image]] = [[] for _ in range(len(atoms))]
    peak_frame_rel_idx: dict[int, int] = {}
    sprite_cache: dict[str, np.ndarray] = {}

    for uri, idxs in by_uri.items():
        # Virtual Internet branch (0 MB MP4: YouTube sprite sheets, in-memory RAM stream:, OR frame JPEGs)
        if not uri:
            for idx in idxs:
                a = atoms[idx]
                spec = str(a.get("thumb_path", ""))
                frames_bgr: list[np.ndarray] = []
                if spec.startswith("sprite:") and "|" in spec:
                    sheet_str, rects_str = spec[len("sprite:"):].split("|", 1)
                    if sheet_str not in sprite_cache:
                        sprite_cache[sheet_str] = cv2.imread(sheet_str)
                    sheet_img = sprite_cache.get(sheet_str)
                    if sheet_img is None:
                        a["clean"] = False
                        continue
                    sh, sw = sheet_img.shape[:2]
                    for part in rects_str.split(";"):
                        nums = [int(v) for v in part.split(",") if v.strip().isdigit()]
                        if len(nums) != 4:
                            continue
                        rx, ry, rw, rh = nums
                        if rx >= sw or ry >= sh or rw <= 0 or rh <= 0:
                            continue
                        crop = sheet_img[ry:min(sh, ry + rh), rx:min(sw, rx + rw)]
                        if crop.size > 0:
                            frames_bgr.append(crop)
                elif spec.startswith("stream5:"):
                    frames_bgr = sample_stream_window_in_ram(
                        spec[len("stream5:"):],
                        int(a.get("start_ms", 0)),
                        int(a.get("end_ms", 5000)),
                        5,
                    )
                elif spec.startswith("stream:"):
                    frames_bgr = sample_stream_window_in_ram(
                        spec[len("stream:"):],
                        int(a.get("start_ms", 0)),
                        int(a.get("end_ms", 5000)),
                        3,
                    )
                elif spec and Path(spec).is_file():
                    img = cv2.imread(spec)
                    if img is not None:
                        frames_bgr.append(img)
                if not frames_bgr:
                    a["clean"] = False
                    continue

                grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90)).astype(np.float32) / 255.0 for f in frames_bgr]
                luma = float(np.mean([g.mean() for g in grays]))
                if len(grays) >= 2:
                    diffs = [float(np.abs(grays[k + 1] - grays[k]).mean()) for k in range(len(grays) - 1)]
                    motion = float(np.mean(diffs))
                    peak_idx = min(len(frames_bgr) - 1, 1 + int(np.argmax(diffs)))
                else:
                    motion = 0.0
                    peak_idx = len(frames_bgr) // 2
                peak_frame_rel_idx[idx] = peak_idx
                mid_frm = frames_bgr[peak_idx]
                a["luma"] = round(luma, 4)
                a["motion_energy"] = round(motion, 4)
                a["motion_direction"] = compute_optical_flow_direction(frames_bgr)
                micro = analyze_micro_editing_signals(frames_bgr, face_cascade, profile_cascade, hog_person)
                a["cam_vec"] = micro["cam_vec"]
                a["eye_start"] = micro["eye_start"]
                a["eye_end"] = micro["eye_end"]
                a["gaze_dir"] = micro["gaze_dir"]
                a["action_curve"] = micro["action_curve"]
                a["shot_size"] = estimate_shot_size(mid_frm, face_cascade, profile_cascade, hog_person)
                a["phash"] = compute_phash(mid_frm)
                lb_ratio, has_bug, c_zoom = detect_letterbox_and_corner_bug(frames_bgr)
                has_subs, has_pip = detect_burned_subs_and_pip(frames_bgr, face_cascade)
                a["letterbox_ratio"] = lb_ratio
                a["has_corner_bug"] = has_bug
                a["has_burned_subs"] = has_subs
                a["has_streamer_pip"] = has_pip
                a["crop_zoom"] = c_zoom
                flat_ratio = compute_flat_banner_ratio(mid_frm)
                a["flat_banner_ratio"] = round(flat_ratio, 4)
                a["clean"] = bool(a.get("clean", True)) and (0.06 <= luma <= 0.94) and (flat_ratio < 0.86)
                a["has_lip_flap"] = (a["shot_size"] == "CU") and bool(str(a.get("transcript", "")).strip())
                thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
                cv2.imwrite(str(thumb_p), cv2.resize(mid_frm, (320, 180), interpolation=cv2.INTER_CUBIC))
                a["thumb_path"] = str(thumb_p)
                a["filmstrip_path"] = save_three_frame_strip(frames_bgr, thumbs_dir / f"{a['atom_id']}_strip.jpg", peak_idx)
                sampled_pil_groups[idx] = [Image.fromarray(cv2.cvtColor(f, cv2.COLOR_BGR2RGB)) for f in frames_bgr]
            continue

        p = Path(uri)
        if not p.is_file():
            continue
        is_photo = atoms[idxs[0]].get("kind") == "photo"
        if is_photo:
            img = cv2.imread(str(p))
            for idx in idxs:
                a = atoms[idx]
                if img is None:
                    a["clean"] = False
                    continue
                h, w = img.shape[:2]
                a["width"], a["height"] = w, h
                a["luma"] = round(float(cv2.cvtColor(img, cv2.COLOR_BGR2GRAY).mean() / 255.0), 4)
                a["motion_energy"] = 0.0
                a["shot_size"] = estimate_shot_size(img, face_cascade, profile_cascade, hog_person)
                eye_pt, gz = _detect_subject_center_and_gaze(img, face_cascade, profile_cascade, hog_person)
                a["cam_vec"] = [0.0, 0.0, 0.0]
                a["eye_start"] = eye_pt
                a["eye_end"] = eye_pt
                a["gaze_dir"] = float(gz)
                a["action_curve"] = []
                a["phash"] = compute_phash(img)
                a["letterbox_ratio"] = 0.0
                a["has_corner_bug"] = False
                a["crop_zoom"] = 1.0
                flat_ratio = compute_flat_banner_ratio(img)
                a["flat_banner_ratio"] = round(flat_ratio, 4)
                a["clean"] = (0.05 <= a["luma"] <= 0.96) and (flat_ratio < 0.86)
                thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
                thumb = cv2.resize(img, (320, 180))
                cv2.imwrite(str(thumb_p), thumb)
                a["thumb_path"] = str(thumb_p)
                rgb = cv2.cvtColor(img, cv2.COLOR_BGR2RGB)
                sampled_pil_groups[idx] = [Image.fromarray(rgb)]
            continue

        cap = cv2.VideoCapture(str(p))
        if not cap.isOpened():
            for idx in idxs:
                atoms[idx]["clean"] = False
            continue
        total_frames = cap.get(cv2.CAP_PROP_FRAME_COUNT)
        fps = cap.get(cv2.CAP_PROP_FPS) or 24.0
        total_dur_ms = (total_frames / fps) * 1000.0 if total_frames > 0 else 1e9

        for idx in idxs:
            a = atoms[idx]
            s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
            span = max(300, e_ms - s_ms)
            # 1.0 fps Tier-1 coverage on 5s atoms (5 frames: 10%, 30%, 50%, 70%, 90%)
            pts = [s_ms + int(span * f) for f in (0.10, 0.30, 0.50, 0.70, 0.90)]
            frames_bgr: list[np.ndarray] = []
            for t_ms in pts:
                cap.set(cv2.CAP_PROP_POS_MSEC, float(t_ms))
                ok, frm = cap.read()
                if ok and frm is not None:
                    frames_bgr.append(frm)
            if not frames_bgr:
                a["clean"] = False
                continue

            grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90)).astype(np.float32) / 255.0 for f in frames_bgr]
            luma = float(np.mean([g.mean() for g in grays]))
            if len(grays) >= 2:
                diffs = [float(np.abs(grays[k + 1] - grays[k]).mean()) for k in range(len(grays) - 1)]
                motion = float(np.mean(diffs))
                peak_idx = min(len(frames_bgr) - 1, 1 + int(np.argmax(diffs)))
            else:
                motion = 0.0
                peak_idx = len(frames_bgr) // 2
            peak_frame_rel_idx[idx] = peak_idx
            mid_frm = frames_bgr[peak_idx]
            h, w = mid_frm.shape[:2]
            a["width"], a["height"] = w, h

            a["luma"] = round(luma, 4)
            a["motion_energy"] = round(motion, 4)
            a["motion_direction"] = compute_optical_flow_direction(frames_bgr)
            micro = analyze_micro_editing_signals(frames_bgr, face_cascade, profile_cascade, hog_person)
            a["cam_vec"] = micro["cam_vec"]
            a["eye_start"] = micro["eye_start"]
            a["eye_end"] = micro["eye_end"]
            a["gaze_dir"] = micro["gaze_dir"]
            a["action_curve"] = micro["action_curve"]
            a["shot_size"] = estimate_shot_size(mid_frm, face_cascade, profile_cascade, hog_person)
            a["phash"] = compute_phash(mid_frm)
            lb_ratio, has_bug, c_zoom = detect_letterbox_and_corner_bug(frames_bgr)
            has_subs, has_pip = detect_burned_subs_and_pip(frames_bgr, face_cascade)
            a["letterbox_ratio"] = lb_ratio
            a["has_corner_bug"] = has_bug
            a["has_burned_subs"] = has_subs
            a["has_streamer_pip"] = has_pip
            a["crop_zoom"] = c_zoom
            in_tail_endscreen = (s_ms > total_dur_ms * 0.86)
            flat_ratio = compute_flat_banner_ratio(mid_frm)
            a["flat_banner_ratio"] = round(flat_ratio, 4)
            a["clean"] = (0.06 <= luma <= 0.94) and (not in_tail_endscreen) and (flat_ratio < 0.86)

            thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
            cv2.imwrite(str(thumb_p), cv2.resize(mid_frm, (320, 180)))
            a["thumb_path"] = str(thumb_p)
            a["filmstrip_path"] = save_three_frame_strip(frames_bgr, thumbs_dir / f"{a['atom_id']}_strip.jpg", peak_idx)

            sampled_pil_groups[idx] = [Image.fromarray(cv2.cvtColor(f, cv2.COLOR_BGR2RGB)) for f in frames_bgr]
        cap.release()

        # In-RAM acoustic event tagging per shot window
        windows_ms = [(int(atoms[idx].get("start_ms", 0)), int(atoms[idx].get("end_ms", 0))) for idx in idxs]
        pcm_cached = source_audio_rms.get(uri)
        a_tags_list = extract_audio_tags_in_ram(str(p), windows_ms, pcm_16k=pcm_cached)
        for idx, atags in zip(idxs, a_tags_list):
            if atoms[idx].get("has_lip_flap") and "dialogue_active" not in atags:
                atags = ["dialogue_active"] + atags
            atoms[idx]["audio_tags"] = atags[:4]

    # Stage 3: SigLIP2-So400m temporal mean-pooled embeddings across all 3 frames per shot
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    flat_imgs: list[Image.Image] = []
    group_slices: list[tuple[int, int, int]] = []
    for idx, grp in enumerate(sampled_pil_groups):
        if not grp or not atoms[idx].get("clean", True):
            continue
        start_i = len(flat_imgs)
        flat_imgs.extend(grp)
        group_slices.append((idx, start_i, len(flat_imgs)))

    all_feats: list[torch.Tensor] = []
    batch_sz = 24
    with torch.no_grad():
        for i in range(0, len(flat_imgs), batch_sz):
            batch = flat_imgs[i:i + batch_sz]
            inputs = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            feats = F.normalize(feats.float(), p=2, dim=-1).cpu()
            all_feats.append(feats)

    if all_feats:
        mat = torch.cat(all_feats, dim=0)
        # Stage 3.5: Zero-cost GPU SigLIP2 Logo / Gameplay / Text-Slide Visual Gate
        bad_prompts = [
            "a website logo banner, brand trademark screen, or red or purple news logo graphic like toi or yahoo",
            "a video game screenshot, 3d nintendo cartoon gameplay, or animated game ui",
            "a solid black empty screen or plain white graphic text card",
        ]
        good_prompts = [
            "a real photograph or documentary video frame captured in the real world",
            "a cinematic scene of animals, nature, helicopters, mountains, storms, airplanes, or space",
        ]
        bi = processor(text=bad_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        gi = processor(text=good_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        with torch.no_grad():
            bf = model.get_text_features(**bi)
            gf = model.get_text_features(**gi)
            if hasattr(bf, "pooler_output"):
                bf = bf.pooler_output
            if hasattr(gf, "pooler_output"):
                gf = gf.pooler_output
            bf = F.normalize(bf.float(), p=2, dim=-1).cpu()
            gf = F.normalize(gf.float(), p=2, dim=-1).cpu()

        gated_cnt = 0
        phys_by_idx: dict[int, dict] = {}
        card_indices: list[int] = []
        card_embs: list[torch.Tensor] = []

        for idx, s_i, e_i in group_slices:
            n_g = e_i - s_i
            if n_g >= 3:
                mean_v = mat[s_i:e_i].mean(dim=0)
                peak_rel = min(peak_frame_rel_idx.get(idx, n_g // 2), n_g - 1)
                peak_v = mat[s_i + peak_rel]
                pooled = F.normalize((0.75 * mean_v + 0.25 * peak_v).unsqueeze(0), p=2, dim=-1).squeeze(0)
            else:
                pooled = F.normalize(mat[s_i:e_i].mean(dim=0, keepdim=True), p=2, dim=-1).squeeze(0)
            atoms[idx]["embedding"] = [round(float(x), 6) for x in pooled.tolist()]
            bad_sim = float((pooled @ bf.T).max())
            good_sim = float((pooled @ gf.T).max())
            diff = bad_sim - good_sim
            flat_r = float(atoms[idx].get("flat_banner_ratio", 0.0))
            if diff > 0.022 or (diff > 0.005 and flat_r >= 0.62):
                atoms[idx]["clean"] = False
                tags = list(atoms[idx].get("tags") or [])
                if "siglip_trash_gate" not in tags:
                    tags.append("siglip_trash_gate")
                atoms[idx]["tags"] = tags
                gated_cnt += 1
                continue

            pil_mid = sampled_pil_groups[idx][len(sampled_pil_groups[idx]) // 2]
            mid_bgr = cv2.cvtColor(np.array(pil_mid), cv2.COLOR_RGB2BGR)
            phys_by_idx[idx] = compute_visual_cinematography(
                [mid_bgr],
                atoms[idx].get("kind") == "photo",
                float(atoms[idx].get("motion_energy", 0.0) or 0.0),
                float(atoms[idx].get("letterbox_ratio", 0.0) or 0.0),
                bool(atoms[idx].get("has_corner_bug", False)),
                flat_r,
            )
            mdir = str(atoms[idx].get("motion_direction", "") or "")
            if mdir and mdir != "static_locked" and atoms[idx].get("kind") != "photo":
                phys_by_idx[idx]["camera_movement"] = mdir
            card_indices.append(idx)
            card_embs.append(pooled)

        if gated_cnt:
            print(f"SigLIP2 Visual Trash Gate filtered {gated_cnt} banner/game/blank atom(s).", flush=True)

        if card_embs:
            emb_stack = torch.stack(card_embs, dim=0)
            apply_semantic_topic_gate(model, processor, device, emb_stack, atoms, card_indices, topic)
            stamped = run_5d_scene_card_probes(model, processor, device, emb_stack, atoms, card_indices, phys_by_idx)
            print(f"SigLIP2 5D Auto-SceneCard profiled {stamped} clean atom(s).", flush=True)

    out_path.write_text(json.dumps(atoms), encoding="utf-8")


def enrich_cards_mode(atoms_path: Path, out_path: Path, model_id: str, topic: str = "") -> None:
    """Fast GPU+OpenCV 5D SceneCard profiler for existing Vault atoms that already have embeddings."""
    atoms: list[dict] = json.loads(atoms_path.read_text(encoding="utf-8"))
    target_indices: list[int] = []
    phys_by_idx: dict[int, dict] = {}
    emb_list: list[list[float]] = []

    for idx, a in enumerate(atoms):
        if not a.get("clean", True):
            continue
        emb = a.get("embedding") or []
        if not emb:
            continue
        existing = a.get("scene_card")
        if isinstance(existing, dict) and existing.get("vlm_verified_clean") and not existing.get("auto_inferred", True):
            continue

        img = None
        for cand_p in (a.get("thumb_path", ""), a.get("uri", "")):
            if cand_p and not str(cand_p).startswith("sprite:") and Path(cand_p).is_file():
                img = cv2.imread(str(cand_p))
                if img is not None:
                    break
        frames = [img] if img is not None else []
        phys_by_idx[idx] = compute_visual_cinematography(
            frames,
            a.get("kind") == "photo",
            float(a.get("motion_energy", 0.0) or 0.0),
            float(a.get("letterbox_ratio", 0.0) or 0.0),
            bool(a.get("has_corner_bug", False)),
            float(a.get("flat_banner_ratio", 0.0) or 0.0),
        )
        target_indices.append(idx)
        emb_list.append(emb)

    if target_indices:
        device = "cuda" if torch.cuda.is_available() else "cpu"
        processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
        dtype = torch.float16 if device == "cuda" else torch.float32
        model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()
        emb_mat = F.normalize(torch.tensor(emb_list, dtype=torch.float32), p=2, dim=-1)
        apply_semantic_topic_gate(model, processor, device, emb_mat, atoms, target_indices, topic)
        stamped = run_5d_scene_card_probes(model, processor, device, emb_mat, atoms, target_indices, phys_by_idx)
        print(f"5D enrich-cards profiled {stamped}/{len(atoms)} atom(s) on {device}.", flush=True)
        del model
        gc.collect()
        if device == "cuda":
            torch.cuda.empty_cache()

    out_path.write_text(json.dumps(atoms), encoding="utf-8")


def encode_texts(texts_path: Path, out_path: Path, model_id: str) -> None:
    texts: list[str] = json.loads(texts_path.read_text(encoding="utf-8"))
    if not texts:
        out_path.write_text("[]", encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    out_vecs: list[list[float]] = []
    with torch.no_grad():
        for i in range(0, len(texts), 24):
            batch_clean = [" ".join(str(t).strip().split())[:240].lower() for t in texts[i:i + 24]]
            batch_tpl = [
                t if t.startswith("a photo of ") else f"a photo of {t}"
                for t in batch_clean
            ]
            inp1 = processor(text=batch_clean, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
            inp2 = processor(text=batch_tpl, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
            f1 = model.get_text_features(**inp1)
            f2 = model.get_text_features(**inp2)
            if hasattr(f1, "pooler_output"):
                f1 = f1.pooler_output
            if hasattr(f2, "pooler_output"):
                f2 = f2.pooler_output
            f1 = F.normalize(f1.float(), p=2, dim=-1)
            f2 = F.normalize(f2.float(), p=2, dim=-1)
            feats = F.normalize(0.5 * f1 + 0.5 * f2, p=2, dim=-1).cpu().tolist()
            out_vecs.extend([[round(float(x), 6) for x in v] for v in feats])

    out_path.write_text(json.dumps(out_vecs), encoding="utf-8")


def encode_images(paths_json: Path, out_path: Path, model_id: str) -> None:
    paths: list[str] = json.loads(paths_json.read_text(encoding="utf-8"))
    if not paths:
        out_path.write_text("[]", encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    pils = [Image.open(p).convert("RGB") for p in paths]
    out_vecs: list[list[float]] = []
    with torch.no_grad():
        for i in range(0, len(pils), 16):
            batch = pils[i:i + 16]
            inputs = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            feats = F.normalize(feats.float(), p=2, dim=-1).cpu().tolist()
            out_vecs.extend([[round(float(x), 6) for x in v] for v in feats])

    out_path.write_text(json.dumps(out_vecs), encoding="utf-8")


def _fmt_srt_time(sec: float) -> str:
    ms_total = max(0, int(round(sec * 1000.0)))
    h = ms_total // 3_600_000
    m = (ms_total % 3_600_000) // 60_000
    s = (ms_total % 60_000) // 1000
    ms = ms_total % 1000
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"


def transcribe_audio_to_srt(audio_path: Path, out_srt: Path, words_out: Path | None = None) -> None:
    if not audio_path.is_file():
        raise FileNotFoundError(f"Audio file not found: {audio_path}")
    from faster_whisper import WhisperModel

    device = "cuda" if torch.cuda.is_available() else "cpu"
    compute_type = "float16" if device == "cuda" else "int8"
    w_model = WhisperModel("small", device=device, compute_type=compute_type)
    word_events: list[dict] = []
    with tempfile.TemporaryDirectory(prefix="cc_srt_") as tmpd:
        tmp_wav = Path(tmpd) / "voice_16k.wav"
        subprocess.run(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(audio_path), "-vn", "-ac", "1", "-ar", "16000", str(tmp_wav)],
            check=True,
        )
        audio_np = _read_wav_as_float32(tmp_wav)
        use_words = words_out is not None
        segments, _ = (
            w_model.transcribe(audio_np, beam_size=2, vad_filter=True, word_timestamps=use_words)
            if audio_np.size > 0
            else ([], None)
        )
        lines: list[str] = []
        idx = 1
        for seg in segments:
            txt = (seg.text or "").strip()
            if not txt:
                continue
            lines.append(f"{idx}\n{_fmt_srt_time(seg.start)} --> {_fmt_srt_time(seg.end)}\n{txt}\n")
            idx += 1
            if use_words and getattr(seg, "words", None):
                for w in seg.words:
                    wt = (getattr(w, "word", "") or "").strip()
                    if not wt:
                        continue
                    word_events.append({
                        "word": wt,
                        "start_ms": max(0, int(round(float(w.start) * 1000.0))),
                        "end_ms": max(0, int(round(float(w.end) * 1000.0))),
                    })

    out_srt.parent.mkdir(parents=True, exist_ok=True)
    out_srt.write_text("\n".join(lines), encoding="utf-8")
    if words_out is not None:
        words_out.parent.mkdir(parents=True, exist_ok=True)
        words_out.write_text(json.dumps(word_events, ensure_ascii=False, indent=2), encoding="utf-8")
    del w_model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()


def probe_ram_mode(input_arg: str, output_arg: str, model_id: str, cli_topic: str = "", cli_cue: str = "") -> None:
    """Zero-SSD In-RAM probe & filter: decode base64 RGB384 frames from stdin, run OpenCV physics + SigLIP2 on GPU."""
    raw_in = sys.stdin.read() if input_arg == "-" else Path(input_arg).read_text(encoding="utf-8")
    payload = json.loads(raw_in) if raw_in.strip() else {}
    topic = (payload.get("topic") or cli_topic or "").strip()
    cue = (payload.get("cue") or cli_cue or "").strip()
    items = payload.get("items") or []

    if not items:
        out_json = "[]"
        if output_arg == "-":
            sys.stdout.write(out_json)
            sys.stdout.flush()
        else:
            Path(output_arg).write_text(out_json, encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    bad_prompts = [
        "a website logo banner, brand trademark screen, or red or purple news logo graphic",
        "a solid black empty screen, error screen, or plain white graphic text card",
    ]
    good_prompts = [
        "a real photograph, documentary footage, movie scene, or gameplay frame",
        "a clear cinematic scene with visible subjects, environment, or action",
    ]

    def _encode_txt(txts: list[str]) -> torch.Tensor:
        if not txts:
            return torch.zeros((0, 1152), dtype=torch.float32)
        inp = processor(text=[t.lower() for t in txts], padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        with torch.no_grad():
            feats = model.get_text_features(**inp)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            return F.normalize(feats.float(), p=2, dim=-1).cpu()

    bf = _encode_txt(bad_prompts)
    gf = _encode_txt(good_prompts)
    tf = _encode_txt([topic, f"a photo of {topic}"]) if topic else None
    cf = _encode_txt([cue, f"a photo of {cue}"]) if cue else None

    all_pil: list[Image.Image] = []
    item_slices: list[tuple[int, int, int, list[np.ndarray]]] = []
    for idx, it in enumerate(items):
        b64_list = it.get("frames_rgb384_b64") or []
        bgr_list: list[np.ndarray] = []
        s_i = len(all_pil)
        for b64 in b64_list:
            raw = base64.b64decode(b64)
            if len(raw) < 384 * 384 * 3:
                continue
            rgb = np.frombuffer(raw[: 384 * 384 * 3], dtype=np.uint8).reshape((384, 384, 3))
            all_pil.append(Image.fromarray(rgb))
            bgr_list.append(cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR))
        item_slices.append((idx, s_i, len(all_pil), bgr_list))

    img_feats_list: list[torch.Tensor] = []
    with torch.no_grad():
        for i in range(0, len(all_pil), 16):
            batch = all_pil[i : i + 16]
            inp = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inp)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            img_feats_list.append(F.normalize(feats.float(), p=2, dim=-1).cpu())
    img_mat = torch.cat(img_feats_list, dim=0) if img_feats_list else torch.zeros((0, 1152), dtype=torch.float32)

    verdicts: list[dict] = []
    for idx, s_i, e_i, bgr_list in item_slices:
        it = items[idx]
        url = str(it.get("url", ""))
        res_pen = float(it.get("resolution_penalty", 0.0) or 0.0)
        if e_i <= s_i or not bgr_list:
            verdicts.append({
                "url": url, "pass": False, "reject_reason": "no_decoded_frames",
                "topic_sim": 0.0, "cue_sim": 0.0, "trash_diff": 0.0,
                "luma": 0.0, "blur_var": 0.0, "has_corner_bug": False,
                "resolution_penalty": res_pen, "combined_score": -99.0, "embedding": [],
            })
            continue

        mid_bgr = bgr_list[len(bgr_list) // 2]
        gray = cv2.cvtColor(mid_bgr, cv2.COLOR_BGR2GRAY)
        luma = float(np.mean([cv2.cvtColor(f, cv2.COLOR_BGR2GRAY).mean() / 255.0 for f in bgr_list]))
        blur_var = float(cv2.Laplacian(gray, cv2.CV_64F).var())
        flat_r = compute_flat_banner_ratio(mid_bgr)
        _, has_bug, _ = detect_letterbox_and_corner_bug(bgr_list)

        pooled = F.normalize(img_mat[s_i:e_i].mean(dim=0, keepdim=True), p=2, dim=-1).squeeze(0)
        bad_sim = float((pooled @ bf.T).max())
        good_sim = float((pooled @ gf.T).max())
        trash_diff = bad_sim - good_sim
        topic_sim = float((pooled @ tf.T).max()) if tf is not None else 0.0
        cue_sim = float((pooled @ cf.T).max()) if cf is not None else topic_sim

        reject_reason = ""
        if luma < 0.05 or luma > 0.96:
            reject_reason = f"extreme_luma({luma:.2f})"
        elif flat_r >= 0.86:
            reject_reason = f"flat_banner({flat_r:.2f})"
        elif blur_var < 8.0:
            reject_reason = f"too_blurry({blur_var:.1f})"
        elif trash_diff > 0.025:
            reject_reason = f"trash_gate({trash_diff:.3f})"
        elif topic and topic_sim < 0.055 and cue_sim < 0.065:
            reject_reason = f"off_topic(topic={topic_sim:.3f},cue={cue_sim:.3f})"

        passed = (reject_reason == "")
        combined = (0.60 * cue_sim + 0.40 * topic_sim) * 30.0 - max(0.0, trash_diff) * 20.0 + res_pen
        verdicts.append({
            "url": url,
            "pass": passed,
            "reject_reason": reject_reason,
            "topic_sim": round(topic_sim, 4),
            "cue_sim": round(cue_sim, 4),
            "trash_diff": round(trash_diff, 4),
            "luma": round(luma, 4),
            "blur_var": round(blur_var, 2),
            "has_corner_bug": bool(has_bug),
            "resolution_penalty": round(res_pen, 3),
            "combined_score": round(combined, 3),
            "embedding": [round(float(x), 6) for x in pooled.tolist()],
        })

    del model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()

    out_json = json.dumps(verdicts)
    if output_arg == "-":
        sys.stdout.write(out_json)
        sys.stdout.flush()
    else:
        Path(output_arg).write_text(out_json, encoding="utf-8")


def _sample_6frame_strip_b64(uri: str, start_ms: int, end_ms: int) -> str | None:
    """Sample 6 evenly-spaced frames from a video atom into a compact in-RAM JPEG strip (no disk writes)."""
    p = Path(uri)
    if not p.is_file():
        return None
    cap = cv2.VideoCapture(str(p))
    if not cap.isOpened():
        return None
    span = max(300, end_ms - start_ms)
    tiles: list[np.ndarray] = []
    for f in (0.08, 0.24, 0.42, 0.58, 0.76, 0.92):
        cap.set(cv2.CAP_PROP_POS_MSEC, float(start_ms + int(span * f)))
        ok, frm = cap.read()
        if ok and frm is not None:
            tiles.append(cv2.resize(frm, (256, 144), interpolation=cv2.INTER_AREA))
    cap.release()
    if not tiles:
        return None
    strip = np.hstack(tiles)
    ok, buf = cv2.imencode(".jpg", strip, [int(cv2.IMWRITE_JPEG_QUALITY), 80])
    if not ok:
        return None
    return base64.b64encode(buf.tobytes()).decode("ascii")


def _call_vision_vlm_json(backend: str, vlm_model: str, img_b64: str) -> dict | None:
    prompt = (
        "Analyze this 6-frame chronological filmstrip from left to right. "
        "Return strict JSON only with keys: "
        '{"literal_action": "concise subject + directional action + setting", '
        '"emotion": "one emotion tag", "ocr_text": "exact visible on-screen text/HUD/titles or empty string"}.'
    )
    try:
        if backend == "gemini":
            key = os.environ.get("GEMINI_API_KEY", "").strip()
            if not key:
                return None
            mdl = vlm_model or "gemini-2.5-flash"
            url = f"https://generativelanguage.googleapis.com/v1beta/models/{mdl}:generateContent?key={key}"
            body = json.dumps({
                "contents": [{
                    "parts": [
                        {"text": prompt},
                        {"inline_data": {"mime_type": "image/jpeg", "data": img_b64}},
                    ]
                }],
                "generationConfig": {"response_mime_type": "application/json"},
            }).encode("utf-8")
            req = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json"})
            with urllib.request.urlopen(req, timeout=25) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            txt = data["candidates"][0]["content"]["parts"][0]["text"]
            return json.loads(txt)
        if backend == "openai":
            key = os.environ.get("OPENAI_API_KEY", "").strip()
            if not key:
                return None
            mdl = vlm_model or "gpt-4o-mini"
            body = json.dumps({
                "model": mdl,
                "response_format": {"type": "json_object"},
                "messages": [{
                    "role": "user",
                    "content": [
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{img_b64}"}},
                    ],
                }],
                "max_tokens": 220,
            }).encode("utf-8")
            req = urllib.request.Request(
                "https://api.openai.com/v1/chat/completions",
                data=body,
                headers={"Content-Type": "application/json", "Authorization": f"Bearer {key}"},
            )
            with urllib.request.urlopen(req, timeout=25) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            txt = data["choices"][0]["message"]["content"]
            return json.loads(txt)
    except Exception as exc:
        print(f"VLM enrich warning ({backend}): {exc}", file=sys.stderr, flush=True)
    return None


def enrich_deep_mode(
    in_path: Path,
    out_path: Path,
    vlm_backend: str = "auto",
    vlm_model: str = "",
    max_atoms: int = 0,
) -> None:
    """Enrich clean atoms with in-RAM acoustic tags, optical flow direction, and optional 6-frame VLM OCR/action."""
    raw_obj = json.loads(in_path.read_text(encoding="utf-8-sig"))
    is_vault_store = isinstance(raw_obj, dict) and "atoms" in raw_obj
    atoms: list[dict] = raw_obj["atoms"] if is_vault_store else raw_obj

    backend = (vlm_backend or "auto").strip().lower()
    if backend == "auto":
        if os.environ.get("GEMINI_API_KEY", "").strip():
            backend = "gemini"
        elif os.environ.get("OPENAI_API_KEY", "").strip():
            backend = "openai"
        else:
            backend = "none"

    # 1. Batch in-RAM acoustic tagging per unique video source
    by_uri: dict[str, list[int]] = defaultdict(list)
    for idx, a in enumerate(atoms):
        if a.get("clean", True) and a.get("kind") == "video" and a.get("uri") and Path(a["uri"]).is_file():
            if not a.get("audio_tags"):
                by_uri[a["uri"]].append(idx)

    audio_tagged = 0
    for uri, idxs in by_uri.items():
        windows = [(int(atoms[i].get("start_ms", 0)), int(atoms[i].get("end_ms", 0))) for i in idxs]
        tags_list = extract_audio_tags_in_ram(uri, windows)
        for i, atags in zip(idxs, tags_list):
            if atoms[i].get("has_lip_flap") and "dialogue_active" not in atags:
                atags = ["dialogue_active"] + atags
            atoms[i]["audio_tags"] = atags[:4]
            audio_tagged += 1

    # 2. Optical flow direction + optional VLM enrichment
    flow_tagged = 0
    vlm_enriched = 0
    vlm_budget = max_atoms if max_atoms > 0 else len(atoms)

    if backend == "local":
        gc.collect()
        if torch.cuda.is_available():
            torch.cuda.empty_cache()
        if importlib.util.find_spec("qwen_vl_utils") is None:
            print("VLM local requested but qwen_vl_utils/Qwen-VL not installed; continuing with flow + audio enrichment.", file=sys.stderr, flush=True)
            backend = "none"

    for a in atoms:
        if not a.get("clean", True):
            continue
        uri = str(a.get("uri", ""))
        if a.get("kind") == "video" and uri and Path(uri).is_file() and not a.get("motion_direction"):
            cap = cv2.VideoCapture(uri)
            if cap.isOpened():
                s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
                span = max(300, e_ms - s_ms)
                frms: list[np.ndarray] = []
                for f in (0.15, 0.50, 0.85):
                    cap.set(cv2.CAP_PROP_POS_MSEC, float(s_ms + int(span * f)))
                    ok, frm = cap.read()
                    if ok and frm is not None:
                        frms.append(frm)
                cap.release()
                if frms:
                    mdir = compute_optical_flow_direction(frms)
                    a["motion_direction"] = mdir
                    if isinstance(a.get("scene_card"), dict) and mdir != "static_locked":
                        a["scene_card"]["camera_movement"] = mdir
                    flow_tagged += 1

        if backend in ("gemini", "openai") and vlm_enriched < vlm_budget:
            if a.get("kind") == "video" and uri and Path(uri).is_file():
                b64 = _sample_6frame_strip_b64(uri, int(a.get("start_ms", 0)), int(a.get("end_ms", 0)))
            elif uri and Path(uri).is_file():
                img = cv2.imread(uri)
                if img is not None:
                    ok, buf = cv2.imencode(".jpg", cv2.resize(img, (512, 288)), [int(cv2.IMWRITE_JPEG_QUALITY), 82])
                    b64 = base64.b64encode(buf.tobytes()).decode("ascii") if ok else None
                else:
                    b64 = None
            else:
                b64 = None

            if b64:
                res = _call_vision_vlm_json(backend, vlm_model, b64)
                if isinstance(res, dict):
                    act = str(res.get("literal_action", "") or "").strip()
                    emo = str(res.get("emotion", "") or "").strip()
                    ocr = str(res.get("ocr_text", "") or "").strip()
                    if act:
                        a["action_caption"] = act
                    if ocr:
                        a["ocr_text"] = ocr
                    card = a.get("scene_card")
                    if not isinstance(card, dict):
                        card = {}
                    if act:
                        card["literal_action"] = act
                    if emo:
                        vibes = list(card.get("vibes") or [])
                        if emo not in vibes:
                            vibes.insert(0, emo)
                        card["vibes"] = vibes[:3]
                    card["vlm_verified_clean"] = True
                    card["auto_inferred"] = False
                    a["scene_card"] = card
                    vlm_enriched += 1

    if is_vault_store:
        raw_obj["atoms"] = atoms
        out_path.write_text(json.dumps(raw_obj, ensure_ascii=False, indent=2), encoding="utf-8")
    else:
        out_path.write_text(json.dumps(atoms, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"DeepEnrich ({backend}): audio_tagged={audio_tagged}, flow_tagged={flow_tagged}, vlm_enriched={vlm_enriched}", flush=True)


def separate_stem_mode(input_path: Path, out_wav: Path, start_ms: int = 0, duration_ms: int = 0) -> None:
    """Isolate clean spoken dialogue stem for Quote clips (Demucs if installed, else deterministic FFmpeg DSP)."""
    if not input_path.is_file():
        raise FileNotFoundError(f"Media file not found for stem separation: {input_path}")
    out_wav.parent.mkdir(parents=True, exist_ok=True)

    trim_args: list[str] = []
    if start_ms > 0:
        trim_args.extend(["-ss", f"{start_ms / 1000.0:.3f}"])
    if duration_ms > 0:
        trim_args.extend(["-t", f"{duration_ms / 1000.0:.3f}"])

    if importlib.util.find_spec("demucs") is not None:
        with tempfile.TemporaryDirectory(prefix="cc_demucs_") as tmpd:
            tmp_src = Path(tmpd) / "slice.wav"
            subprocess.run(
                ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *trim_args, "-i", str(input_path), "-vn", "-ac", "2", "-ar", "44100", str(tmp_src)],
                check=True,
            )
            use_cuda = False
            if torch.cuda.is_available():
                try:
                    free_b, _ = torch.cuda.mem_get_info()
                    use_cuda = free_b >= 3_000_000_000
                except Exception:
                    use_cuda = False
            d_dev = "cuda" if use_cuda else "cpu"
            demux_out = Path(tmpd) / "out"
            subprocess.run(
                [sys.executable, "-m", "demucs", "--two-stems=vocals", "-d", d_dev, "-o", str(demux_out), str(tmp_src)],
                check=True,
            )
            vocals_files = list(demux_out.rglob("vocals.wav"))
            if vocals_files:
                subprocess.run(
                    ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(vocals_files[0]), "-ac", "2", "-ar", "48000", str(out_wav)],
                    check=True,
                )
                return

    # Deterministic FFmpeg vocal-isolation DSP chain
    subprocess.run(
        [
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
            *trim_args,
            "-i", str(input_path),
            "-vn",
            "-af", "highpass=f=110,lowpass=f=6800,afftdn=nf=-25,acompressor=threshold=-20dB:ratio=3:attack=5:release=80,loudnorm=I=-16:TP=-1.5:LRA=11",
            "-ac", "2", "-ar", "48000",
            str(out_wav),
        ],
        check=True,
    )


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--mode",
        choices=["atoms", "texts", "images", "transcribe-srt", "enrich-cards", "probe-ram", "enrich-deep", "separate-stem"],
        required=True,
    )
    ap.add_argument("--input", required=True)
    ap.add_argument("--output", required=True)
    ap.add_argument("--thumbs-dir", default="")
    ap.add_argument("--model", default="google/siglip2-so400m-patch14-384")
    ap.add_argument("--no-whisper", action="store_true")
    ap.add_argument("--topic", default="")
    ap.add_argument("--cue", default="")
    ap.add_argument("--words-out", default="")
    ap.add_argument("--vlm-backend", default="auto")
    ap.add_argument("--vlm-model", default="")
    ap.add_argument("--max-atoms", type=int, default=0)
    ap.add_argument("--start-ms", type=int, default=0)
    ap.add_argument("--duration-ms", type=int, default=0)
    args = ap.parse_args()

    if args.mode == "atoms":
        analyze_atoms(Path(args.input), Path(args.output), Path(args.thumbs_dir), args.model, args.no_whisper, args.topic)
    elif args.mode == "enrich-cards":
        enrich_cards_mode(Path(args.input), Path(args.output), args.model, args.topic)
    elif args.mode == "transcribe-srt":
        w_out = Path(args.words_out) if args.words_out.strip() else None
        transcribe_audio_to_srt(Path(args.input), Path(args.output), w_out)
    elif args.mode == "images":
        encode_images(Path(args.input), Path(args.output), args.model)
    elif args.mode == "probe-ram":
        probe_ram_mode(args.input, args.output, args.model, args.topic, args.cue)
    elif args.mode == "enrich-deep":
        enrich_deep_mode(Path(args.input), Path(args.output), args.vlm_backend, args.vlm_model, args.max_atoms)
    elif args.mode == "separate-stem":
        separate_stem_mode(Path(args.input), Path(args.output), args.start_ms, args.duration_ms)
    else:
        encode_texts(Path(args.input), Path(args.output), args.model)


if __name__ == "__main__":
    main()

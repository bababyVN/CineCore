"""Deep GPU analyzer for CineCore MediaAtoms:
- faster-whisper (speech transcript + lip-flap detection per shot)
- OpenCV multi-frame 15%/50%/85% physics (luma, motion_energy, Haar CU/MS/WS, pHash, 320x180 thumbs)
- SigLIP2-So400m-384 temporal mean-pooled visual embeddings & text query encoding
"""
from __future__ import annotations

import argparse
import gc
import json
import subprocess
import tempfile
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


def estimate_shot_size(img_bgr: np.ndarray, face_cascade) -> str:
    h, w = img_bgr.shape[:2]
    if h == 0 or w == 0:
        return "UNKNOWN"
    gray = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2GRAY)
    scale = 480.0 / max(w, h)
    if scale < 1.0:
        gray = cv2.resize(gray, (int(w * scale), int(h * scale)))
    gh, gw = gray.shape[:2]

    if face_cascade is not None:
        faces = face_cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(20, 20))
        if len(faces) == 0:
            return "WS"
        max_area = max((fw * fh) for (_, _, fw, fh) in faces)
        ratio = max_area / float(max(1, gw * gh))
        if ratio >= 0.075:
            return "CU"
        if ratio >= 0.018:
            return "MS"
        return "WS"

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
                a["shot_size"] = estimate_shot_size(mid_frm, face_cascade)
                a["phash"] = compute_phash(mid_frm)
                lb_ratio, has_bug, c_zoom = detect_letterbox_and_corner_bug(frames_bgr)
                a["letterbox_ratio"] = lb_ratio
                a["has_corner_bug"] = has_bug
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
                a["shot_size"] = estimate_shot_size(img, face_cascade)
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
            a["shot_size"] = estimate_shot_size(mid_frm, face_cascade)
            a["phash"] = compute_phash(mid_frm)
            lb_ratio, has_bug, c_zoom = detect_letterbox_and_corner_bug(frames_bgr)
            a["letterbox_ratio"] = lb_ratio
            a["has_corner_bug"] = has_bug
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


def transcribe_audio_to_srt(audio_path: Path, out_srt: Path) -> None:
    if not audio_path.is_file():
        raise FileNotFoundError(f"Audio file not found: {audio_path}")
    from faster_whisper import WhisperModel

    device = "cuda" if torch.cuda.is_available() else "cpu"
    compute_type = "float16" if device == "cuda" else "int8"
    w_model = WhisperModel("small", device=device, compute_type=compute_type)
    with tempfile.TemporaryDirectory(prefix="cc_srt_") as tmpd:
        tmp_wav = Path(tmpd) / "voice_16k.wav"
        subprocess.run(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(audio_path), "-vn", "-ac", "1", "-ar", "16000", str(tmp_wav)],
            check=True,
        )
        audio_np = _read_wav_as_float32(tmp_wav)
        segments, _ = w_model.transcribe(audio_np, beam_size=2, vad_filter=True) if audio_np.size > 0 else ([], None)
        lines: list[str] = []
        idx = 1
        for seg in segments:
            txt = (seg.text or "").strip()
            if not txt:
                continue
            lines.append(f"{idx}\n{_fmt_srt_time(seg.start)} --> {_fmt_srt_time(seg.end)}\n{txt}\n")
            idx += 1

    out_srt.parent.mkdir(parents=True, exist_ok=True)
    out_srt.write_text("\n".join(lines), encoding="utf-8")
    del w_model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["atoms", "texts", "images", "transcribe-srt", "enrich-cards"], required=True)
    ap.add_argument("--input", required=True)
    ap.add_argument("--output", required=True)
    ap.add_argument("--thumbs-dir", default="")
    ap.add_argument("--model", default="google/siglip2-so400m-patch14-384")
    ap.add_argument("--no-whisper", action="store_true")
    ap.add_argument("--topic", default="")
    args = ap.parse_args()

    if args.mode == "atoms":
        analyze_atoms(Path(args.input), Path(args.output), Path(args.thumbs_dir), args.model, args.no_whisper, args.topic)
    elif args.mode == "enrich-cards":
        enrich_cards_mode(Path(args.input), Path(args.output), args.model, args.topic)
    elif args.mode == "transcribe-srt":
        transcribe_audio_to_srt(Path(args.input), Path(args.output))
    elif args.mode == "images":
        encode_images(Path(args.input), Path(args.output), args.model)
    else:
        encode_texts(Path(args.input), Path(args.output), args.model)


if __name__ == "__main__":
    main()

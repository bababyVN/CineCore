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


def compute_flat_banner_ratio(img_bgr: np.ndarray) -> float:
    """Measure top-2 dominant coarse color-bucket share (catches TOI/Yahoo/blank banners)."""
    small = cv2.resize(img_bgr, (96, 54), interpolation=cv2.INTER_AREA)
    quant = (small // 24).astype(np.int32)
    codes = (quant[:, :, 0] * 144 + quant[:, :, 1] * 12 + quant[:, :, 2]).ravel()
    _, counts = np.unique(codes, return_counts=True)
    counts.sort()
    top2 = int(counts[-2:].sum()) if counts.size >= 2 else int(counts.sum())
    return float(top2) / float(max(1, codes.size))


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


def analyze_atoms(atoms_path: Path, out_path: Path, thumbs_dir: Path, model_id: str, no_whisper: bool) -> None:
    atoms: list[dict] = json.loads(atoms_path.read_text(encoding="utf-8"))
    if not atoms:
        out_path.write_text("[]", encoding="utf-8")
        return

    thumbs_dir.mkdir(parents=True, exist_ok=True)
    device = "cuda" if torch.cuda.is_available() else "cpu"

    # Stage 1: faster-whisper ONCE per unique video WITHOUT sidecar .srt, then unload before SigLIP2
    source_segments: dict[str, list[tuple[int, int, str]]] = {}
    has_sidecar_srt = {
        a["uri"]: Path(a["uri"]).with_suffix(".srt").is_file()
        for a in atoms
        if a.get("kind") == "video"
    }
    if not no_whisper:
        unique_videos = sorted(
            {
                a["uri"]
                for a in atoms
                if a.get("kind") == "video"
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

    # Map transcript & lip-flap onto each video atom (preserve sidecar .srt mappings from Rust)
    for a in atoms:
        if a.get("kind") != "video":
            a["has_lip_flap"] = False
            a["transcript"] = ""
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

    # Stage 2: OpenCV multi-frame sampling (15%, 50%, 85%) for physics, CU/MS/WS, pHash & thumbs
    face_cascade = _load_face_cascade()
    by_uri: dict[str, list[int]] = defaultdict(list)
    for idx, a in enumerate(atoms):
        by_uri[a["uri"]].append(idx)

    sampled_pil_groups: list[list[Image.Image]] = [[] for _ in range(len(atoms))]

    for uri, idxs in by_uri.items():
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
            pts = [s_ms + int(span * f) for f in (0.15, 0.50, 0.85)]
            frames_bgr: list[np.ndarray] = []
            for t_ms in pts:
                cap.set(cv2.CAP_PROP_POS_MSEC, float(t_ms))
                ok, frm = cap.read()
                if ok and frm is not None:
                    frames_bgr.append(frm)
            if not frames_bgr:
                a["clean"] = False
                continue

            mid_frm = frames_bgr[len(frames_bgr) // 2]
            h, w = mid_frm.shape[:2]
            a["width"], a["height"] = w, h
            grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90)).astype(np.float32) / 255.0 for f in frames_bgr]
            luma = float(np.mean([g.mean() for g in grays]))
            if len(grays) >= 2:
                diffs = [float(np.abs(grays[k + 1] - grays[k]).mean()) for k in range(len(grays) - 1)]
                motion = float(np.mean(diffs))
            else:
                motion = 0.0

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
            "a website logo banner, brand trademark screen, or red or purple news logo graphic like TOI or Yahoo",
            "a video game screenshot, 3D Nintendo cartoon gameplay, or animated game UI",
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
        for idx, s_i, e_i in group_slices:
            pooled = mat[s_i:e_i].mean(dim=0, keepdim=True)
            pooled = F.normalize(pooled, p=2, dim=-1).squeeze(0)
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
        if gated_cnt:
            print(f"SigLIP2 Visual Trash Gate filtered {gated_cnt} banner/game/blank atom(s).", flush=True)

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
            batch = [t[:280] for t in texts[i:i + 24]]
            inputs = processor(text=batch, padding="max_length", truncation=True, return_tensors="pt").to(device)
            feats = model.get_text_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            feats = F.normalize(feats.float(), p=2, dim=-1).cpu().tolist()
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
    ap.add_argument("--mode", choices=["atoms", "texts", "images", "transcribe-srt"], required=True)
    ap.add_argument("--input", required=True)
    ap.add_argument("--output", required=True)
    ap.add_argument("--thumbs-dir", default="")
    ap.add_argument("--model", default="google/siglip2-so400m-patch14-384")
    ap.add_argument("--no-whisper", action="store_true")
    args = ap.parse_args()

    if args.mode == "atoms":
        analyze_atoms(Path(args.input), Path(args.output), Path(args.thumbs_dir), args.model, args.no_whisper)
    elif args.mode == "transcribe-srt":
        transcribe_audio_to_srt(Path(args.input), Path(args.output))
    elif args.mode == "images":
        encode_images(Path(args.input), Path(args.output), args.model)
    else:
        encode_texts(Path(args.input), Path(args.output), args.model)


if __name__ == "__main__":
    main()

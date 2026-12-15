"""CineCore 8.0 SAM2.1 Video Object Tracking + GroundingDINO Zero-Shot Detection Worker.

Uses native `transformers` (5.24+) `GroundingDino` + `Sam2VideoModel` (`facebook/sam2.1-hiera-tiny`)
on CUDA (~2-3 GB VRAM peak) with clean OpenCV/GrabCut fallback if offline.
"""

from __future__ import annotations

import argparse
import gc
import json
import math
import subprocess
import sys
from pathlib import Path

import cv2
import numpy as np
import torch
from PIL import Image, ImageDraw, ImageFont


DEFAULT_DET_PROMPT = (
    "person. face. airplane. ship. boat. car. truck. crowd. computer screen. "
    "radar. document. building. ocean. helicopter. microphone. map."
)


def _decode_clip_frames(video_path: Path, start_ms: int, duration_ms: int, fps: int, max_frames: int = 75) -> tuple[list[np.ndarray], float]:
    cap = cv2.VideoCapture(str(video_path))
    if not cap.isOpened():
        raise RuntimeError(f"Cannot open video: {video_path}")
    src_fps = cap.get(cv2.CAP_PROP_FPS) or 24.0
    total_frames = cap.get(cv2.CAP_PROP_FRAME_COUNT)
    total_ms = (total_frames / src_fps) * 1000.0 if total_frames > 0 else 1e9

    dur_ms = max(400, duration_ms)
    n_target = max(4, min(max_frames, int(round((dur_ms / 1000.0) * max(6, fps)))))
    step_ms = dur_ms / float(n_target)

    frames_bgr: list[np.ndarray] = []
    for k in range(n_target):
        t_ms = min(total_ms - 40.0, max(0.0, float(start_ms) + k * step_ms))
        cap.set(cv2.CAP_PROP_POS_MSEC, t_ms)
        ok, frm = cap.read()
        if not ok or frm is None:
            if frames_bgr:
                frames_bgr.append(frames_bgr[-1].copy())
            continue
        frames_bgr.append(frm)
    cap.release()
    if not frames_bgr:
        raise RuntimeError(f"Decoded 0 frames from {video_path}")
    eff_fps = len(frames_bgr) / max(0.25, dur_ms / 1000.0)
    return frames_bgr, eff_fps


def _detect_boxes_grounding_dino(
    pil_img: Image.Image,
    prompt: str,
    model,
    processor,
    device: str,
    threshold: float = 0.24,
) -> list[dict]:
    clean_prompt = prompt.strip().lower()
    if not clean_prompt.endswith("."):
        clean_prompt += "."
    inputs = processor(images=pil_img, text=clean_prompt, return_tensors="pt").to(device)
    with torch.no_grad():
        outputs = model(**inputs)
    w, h = pil_img.size
    res_list = processor.post_process_grounded_object_detection(
        outputs,
        inputs.input_ids,
        threshold=threshold,
        text_threshold=threshold,
        target_sizes=[(h, w)],
    )
    if not res_list:
        return []
    res = res_list[0]
    labels = res.get("text_labels") or res.get("labels") or []
    scores = res.get("scores", [])
    boxes = res.get("boxes", [])
    hits: list[dict] = []
    for lbl, sc, box in zip(labels, scores, boxes):
        x1, y1, x2, y2 = [float(v) for v in box.tolist()]
        hits.append(
            {
                "label": str(lbl).strip().strip("."),
                "score": round(float(sc.item() if hasattr(sc, "item") else sc), 4),
                "bbox": [
                    round(max(0.0, min(1.0, x1 / max(1, w))), 4),
                    round(max(0.0, min(1.0, y1 / max(1, h))), 4),
                    round(max(0.0, min(1.0, x2 / max(1, w))), 4),
                    round(max(0.0, min(1.0, y2 / max(1, h))), 4),
                ],
                "px_box": [x1, y1, x2, y2],
            }
        )
    hits.sort(key=lambda d: d["score"], reverse=True)
    return hits


def mode_detect_vault(vault_path: Path, labels_prompt: str, max_atoms: int) -> int:
    from transformers import AutoModelForZeroShotObjectDetection, AutoProcessor

    vault = json.loads(vault_path.read_text(encoding="utf-8-sig"))
    atoms = vault.get("atoms", [])
    prompt = (labels_prompt or DEFAULT_DET_PROMPT).strip()
    device = "cuda" if torch.cuda.is_available() else "cpu"
    model_id = "IDEA-Research/grounding-dino-tiny"

    processor = AutoProcessor.from_pretrained(model_id)
    model = AutoModelForZeroShotObjectDetection.from_pretrained(model_id).to(device).eval()

    updated = 0
    for a in atoms:
        if not a.get("clean", True):
            continue
        if max_atoms > 0 and updated >= max_atoms:
            break
        pil_img = None
        tp = a.get("thumb_path", "")
        if tp and Path(tp).is_file():
            pil_img = Image.open(tp).convert("RGB")
        else:
            uri = a.get("uri", "")
            if uri and Path(uri).is_file():
                if a.get("kind") == "photo":
                    pil_img = Image.open(uri).convert("RGB")
                else:
                    s_ms = int(a.get("start_ms", 0))
                    e_ms = int(a.get("end_ms", s_ms + 3000))
                    try:
                        frms, _ = _decode_clip_frames(Path(uri), (s_ms + e_ms) // 2, 400, 12, max_frames=2)
                        pil_img = Image.fromarray(cv2.cvtColor(frms[0], cv2.COLOR_BGR2RGB))
                    except Exception:
                        pil_img = None
        if pil_img is None:
            continue

        hits = _detect_boxes_grounding_dino(pil_img, prompt, model, processor, device, threshold=0.25)
        a["detected_objects"] = [
            {"label": h["label"], "score": h["score"], "bbox": h["bbox"]} for h in hits[:6]
        ]
        if hits:
            bx = hits[0]["bbox"]
            cx = round((bx[0] + bx[2]) * 0.5, 4)
            cy = round((bx[1] + bx[3]) * 0.5, 4)
            a["eye_start"] = [cx, cy]
            a["eye_end"] = [cx, cy]
        updated += 1

    vault_path.write_text(json.dumps(vault, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"DETECT_VAULT OK ({device}, {model_id}) -> updated={updated}/{len(atoms)} atoms in {vault_path}")
    return 0


def _track_with_sam2_or_fallback(
    frames_bgr: list[np.ndarray],
    target_prompt: str,
) -> tuple[list[np.ndarray], list[dict], str]:
    h0, w0 = frames_bgr[0].shape[:2]
    device = "cuda" if torch.cuda.is_available() else "cpu"

    # Resize tracking frames <= 768px wide to guarantee <= 3 GB VRAM on RTX 3070
    trk_scale = min(1.0, 768.0 / float(max(1, w0)))
    tw = max(64, int(round(w0 * trk_scale)) & ~1)
    th = max(64, int(round(h0 * trk_scale)) & ~1)
    trk_pils = [
        Image.fromarray(cv2.cvtColor(cv2.resize(f, (tw, th), interpolation=cv2.INTER_AREA), cv2.COLOR_BGR2RGB))
        for f in frames_bgr
    ]

    # Step 1: GroundingDINO locates target bbox on frame 0
    px_box = [tw * 0.28, th * 0.16, tw * 0.72, th * 0.86]
    dino_used = "fallback_center"
    try:
        from transformers import AutoModelForZeroShotObjectDetection, AutoProcessor

        d_proc = AutoProcessor.from_pretrained("IDEA-Research/grounding-dino-tiny")
        d_mod = AutoModelForZeroShotObjectDetection.from_pretrained("IDEA-Research/grounding-dino-tiny").to(device).eval()
        hits = _detect_boxes_grounding_dino(trk_pils[0], target_prompt, d_mod, d_proc, device, threshold=0.22)
        if not hits:
            hits = _detect_boxes_grounding_dino(trk_pils[0], target_prompt, d_mod, d_proc, device, threshold=0.14)
        if hits:
            px_box = hits[0]["px_box"]
            dino_used = f"grounding_dino:{hits[0]['label']}@{hits[0]['score']:.2f}"
        del d_mod, d_proc
        gc.collect()
        if device == "cuda":
            torch.cuda.empty_cache()
    except Exception as exc:
        print(f"SAM2 WARN: GroundingDINO init fallback ({exc})", file=sys.stderr)

    # Step 2: SAM2.1 Video Propagation (torchvision-free direct Sam2VideoInferenceSession)
    try:
        import torch.nn.functional as F
        from transformers import Sam2VideoModel
        from transformers.models.sam2_video.modeling_sam2_video import Sam2VideoInferenceSession

        dtype = (
            torch.bfloat16
            if (device == "cuda" and torch.cuda.is_bf16_supported())
            else (torch.float16 if device == "cuda" else torch.float32)
        )
        sam_id = "facebook/sam2.1-hiera-tiny"
        s_mod = Sam2VideoModel.from_pretrained(sam_id, torch_dtype=dtype).to(device).eval()

        mean = np.array([0.485, 0.456, 0.406], dtype=np.float32).reshape(1, 1, 3)
        std = np.array([0.229, 0.224, 0.225], dtype=np.float32).reshape(1, 1, 3)
        vid_list = []
        for f in frames_bgr:
            rgb_1024 = cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2RGB), (1024, 1024), interpolation=cv2.INTER_LINEAR)
            norm = (rgb_1024.astype(np.float32) / 255.0 - mean) / std
            vid_list.append(norm.transpose(2, 0, 1))
        pixel_values_video = torch.from_numpy(np.stack(vid_list, axis=0)).to(device=device, dtype=dtype)

        session = Sam2VideoInferenceSession(
            video=pixel_values_video,
            video_height=th,
            video_width=tw,
            inference_device=device,
            video_storage_device=device,
            inference_state_device=device,
            dtype=dtype,
            max_vision_features_cache_size=1,
        )
        box_coords = torch.tensor(
            [[[[px_box[0] * 1024.0 / tw, px_box[1] * 1024.0 / th], [px_box[2] * 1024.0 / tw, px_box[3] * 1024.0 / th]]]],
            dtype=torch.float32,
        )
        box_labels = torch.tensor([[[2, 3]]], dtype=torch.int32)
        obj_idx = session.obj_id_to_idx(1)
        session.add_point_inputs(obj_idx, 0, {"point_coords": box_coords, "point_labels": box_labels})
        session.remove_mask_inputs(obj_idx, 0)
        session.obj_with_new_inputs = [1]

        masks_full: list[np.ndarray] = [np.zeros((h0, w0), dtype=np.uint8) for _ in frames_bgr]
        with torch.no_grad():
            for out in s_mod.propagate_in_video_iterator(inference_session=session, start_frame_idx=0):
                fidx = int(out.frame_idx)
                pm = out.pred_masks.float()
                while pm.ndim < 4:
                    pm = pm.unsqueeze(0)
                up = F.interpolate(pm[:1, :1], size=(h0, w0), mode="bilinear", align_corners=False)
                m = (up[0, 0] > 0.0).detach().cpu().numpy().astype(np.uint8) * 255
                if 0 <= fidx < len(masks_full):
                    masks_full[fidx] = m

        del s_mod, session, pixel_values_video
        gc.collect()
        if device == "cuda":
            torch.cuda.empty_cache()
        model_tag = f"sam2.1-hiera-tiny+{dino_used}"
        return masks_full, _masks_to_boxes(masks_full, len(frames_bgr)), model_tag
    except Exception as exc:
        print(f"SAM2 WARN: Sam2VideoModel failed ({exc}), using OpenCV GrabCut fallback", file=sys.stderr)
        masks_full = []
        bx0 = [
            int(px_box[0] / trk_scale),
            int(px_box[1] / trk_scale),
            max(16, int((px_box[2] - px_box[0]) / trk_scale)),
            max(16, int((px_box[3] - px_box[1]) / trk_scale)),
        ]
        bgd = np.zeros((1, 65), np.float64)
        fgd = np.zeros((1, 65), np.float64)
        gmask = np.zeros((h0, w0), np.uint8)
        try:
            cv2.grabCut(frames_bgr[0], gmask, tuple(bx0), bgd, fgd, 2, cv2.GC_INIT_WITH_RECT)
            m0 = np.where((gmask == 2) | (gmask == 0), 0, 255).astype(np.uint8)
        except Exception:
            m0 = np.zeros((h0, w0), dtype=np.uint8)
            cv2.rectangle(m0, (bx0[0], bx0[1]), (bx0[0] + bx0[2], bx0[1] + bx0[3]), 255, -1)
        for _ in frames_bgr:
            masks_full.append(m0.copy())
        return masks_full, _masks_to_boxes(masks_full, len(frames_bgr)), f"grabcut+{dino_used}"


def _masks_to_boxes(masks: list[np.ndarray], total: int) -> list[dict]:
    records: list[dict] = []
    for idx in range(total):
        m = masks[idx]
        h, w = m.shape[:2]
        ys, xs = np.where(m > 127)
        if xs.size >= 16:
            x1, x2 = int(xs.min()), int(xs.max())
            y1, y2 = int(ys.min()), int(ys.max())
            bw = max(1, x2 - x1)
            bh = max(1, y2 - y1)
            cx = float(xs.mean()) / float(max(1, w))
            cy = float(ys.mean()) / float(max(1, h))
            area = float(xs.size) / float(max(1, w * h))
            records.append(
                {
                    "idx": idx,
                    "visible": True,
                    "bbox": [round(x1 / w, 4), round(y1 / h, 4), round(bw / w, 4), round(bh / h, 4)],
                    "cx": round(cx, 4),
                    "cy": round(cy, 4),
                    "area": round(area, 4),
                }
            )
        else:
            records.append({"idx": idx, "visible": False, "bbox": [0.35, 0.25, 0.30, 0.45], "cx": 0.5, "cy": 0.48, "area": 0.0})
    return records


def _load_font(size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for cand in [
        r"C:\Windows\Fonts\impact.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ]:
        if Path(cand).is_file():
            try:
                return ImageFont.truetype(cand, size)
            except Exception:
                pass
    return ImageFont.load_default()


def _render_fx_video(
    frames_bgr: list[np.ndarray],
    masks: list[np.ndarray],
    boxes: list[dict],
    mode_fx: str,
    label: str,
    text_behind: str,
    fps: float,
    out_video: Path,
) -> None:
    out_video.parent.mkdir(parents=True, exist_ok=True)
    h, w = frames_bgr[0].shape[:2]
    w = w & ~1
    h = h & ~1
    n_tot = max(1, len(frames_bgr) - 1)

    big_text = (text_behind or label or "SUBJECT").strip().upper()
    font_size = max(64, int(h * 0.24))
    font_big = _load_font(font_size)
    # Fit typography cleanly within 86% frame width so long words still span behind subject
    tmp_draw = ImageDraw.Draw(Image.new("RGBA", (w, h)))
    while font_size > 48:
        tb_tmp = tmp_draw.textbbox((0, 0), big_text, font=font_big)
        if (tb_tmp[2] - tb_tmp[0]) <= int(w * 0.86):
            break
        font_size = int(font_size * 0.86)
        font_big = _load_font(font_size)
    font_tag = _load_font(max(20, int(h * 0.032)))

    # Precompute 3-frame temporally smoothed soft masks to eliminate edge flicker
    raw_soft = [
        cv2.GaussianBlur((m[:h, :w] > 127).astype(np.float32), (7, 7), 0)
        for m in masks
    ]
    smooth_soft: list[np.ndarray] = []
    n_masks = len(raw_soft)
    for idx in range(n_masks):
        prev_m = raw_soft[max(0, idx - 1)]
        cur_m = raw_soft[idx]
        next_m = raw_soft[min(n_masks - 1, idx + 1)]
        blended = np.clip(0.2 * prev_m + 0.6 * cur_m + 0.2 * next_m, 0.0, 1.0)
        smooth_soft.append(blended[:, :, None])

    # Median visible bounding box for subject-aligned text_behind placement
    vis_boxes = [r["bbox"] for r in boxes if r.get("visible", False)]
    if vis_boxes:
        med_by = float(np.median([b[1] for b in vis_boxes]))
        med_bh = float(np.median([b[3] for b in vis_boxes]))
    else:
        med_by, med_bh = 0.35, 0.40
    subject_cy_ratio = max(0.16, min(0.76, med_by + med_bh * 0.36))

    cmd = [
        "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo", "-vcodec", "rawvideo",
        "-pix_fmt", "bgr24", "-s", f"{w}x{h}", "-r", f"{fps:.3f}",
        "-i", "pipe:0",
        "-c:v", "libx264", "-preset", "veryfast", "-crf", "18",
        "-pix_fmt", "yuv420p", str(out_video),
    ]
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE)
    assert proc.stdin is not None

    for idx, (frm, mask, m_soft, rec) in enumerate(zip(frames_bgr, masks, smooth_soft, boxes)):
        f = frm[:h, :w].copy()
        m = mask[:h, :w]
        p = idx / float(n_tot)

        if mode_fx == "spotlight":
            bg_dark = cv2.GaussianBlur((f.astype(np.float32) * 0.36), (15, 15), 0)
            comp = f.astype(np.float32) * m_soft + bg_dark * (1.0 - m_soft)
            # Subtle accent rim
            rim = cv2.dilate((m > 127).astype(np.uint8), np.ones((5, 5), np.uint8), iterations=1) - (m > 127).astype(np.uint8)
            comp[rim > 0] = comp[rim > 0] * 0.35 + np.array([248, 189, 56], dtype=np.float32) * 0.65  # #38bdf8 in BGR
            out_frm = np.clip(comp, 0, 255).astype(np.uint8)
        elif mode_fx == "text_behind":
            # Render bold typography aligned behind subject silhouette, then composite foreground on top
            bg_layer = (f.astype(np.float32) * 0.78).clip(0, 255).astype(np.uint8)
            pil_bg = Image.fromarray(cv2.cvtColor(bg_layer, cv2.COLOR_BGR2RGB)).convert("RGBA")
            txt_overlay = Image.new("RGBA", (w, h), (0, 0, 0, 0))
            draw = ImageDraw.Draw(txt_overlay)
            ease = 1.0 - pow(1.0 - min(1.0, p / 0.25), 3)
            alpha_t = int(245 * min(1.0, p / 0.15))
            bbox_t = draw.textbbox((0, 0), big_text, font=font_big)
            tw_px = bbox_t[2] - bbox_t[0]
            th_px = bbox_t[3] - bbox_t[1]
            tx = (w - tw_px) // 2
            base_ty = max(int(h * 0.10), min(int(h * 0.72), int(h * subject_cy_ratio - th_px * 0.45)))
            ty = int(base_ty + (1.0 - ease) * 32)
            draw.text((tx + 6, ty + 6), big_text, font=font_big, fill=(5, 10, 20, int(alpha_t * 0.7)))
            draw.text((tx, ty), big_text, font=font_big, fill=(248, 250, 252, alpha_t))
            pil_comp = Image.alpha_composite(pil_bg, txt_overlay).convert("RGB")
            bg_with_text = cv2.cvtColor(np.array(pil_comp), cv2.COLOR_RGB2BGR).astype(np.float32)
            comp = f.astype(np.float32) * m_soft + bg_with_text * (1.0 - m_soft)
            out_frm = np.clip(comp, 0, 255).astype(np.uint8)
        else:
            # callout mode: animated corner reticle + leader line + label pill
            out_frm = f
            bx, by, bw, bh = rec["bbox"]
            x1, y1 = int(bx * w), int(by * h)
            x2, y2 = int((bx + bw) * w), int((by + bh) * h)
            cx, cy = int(rec["cx"] * w), int(rec["cy"] * h)
            col = (248, 189, 56)  # BGR cyan #38bdf8
            L = max(12, min(28, int(min(bw * w, bh * h) * 0.22)))
            for (px, py, sx, sy) in [(x1, y1, 1, 1), (x2, y1, -1, 1), (x1, y2, 1, -1), (x2, y2, -1, -1)]:
                cv2.line(out_frm, (px, py), (px + sx * L, py), col, 3, cv2.LINE_AA)
                cv2.line(out_frm, (px, py), (px, py + sy * L), col, 3, cv2.LINE_AA)
            cv2.circle(out_frm, (cx, cy), 5, (21, 204, 250), -1, cv2.LINE_AA)
            if label:
                lx = min(w - 240, x2 + 28) if x2 + 260 < w else max(24, x1 - 240)
                ly = max(36, y1 + 12)
                cv2.line(out_frm, (cx, cy), (lx, ly + 18), (21, 204, 250), 2, cv2.LINE_AA)
                pil_c = Image.fromarray(cv2.cvtColor(out_frm, cv2.COLOR_BGR2RGB))
                dc = ImageDraw.Draw(pil_c)
                tb = dc.textbbox((0, 0), label, font=font_tag)
                pw = (tb[2] - tb[0]) + 24
                ph = (tb[3] - tb[1]) + 16
                dc.rounded_rectangle([lx, ly, lx + pw, ly + ph], radius=8, fill=(10, 16, 30), outline=(56, 189, 248), width=2)
                dc.text((lx + 12, ly + 6), label, font=font_tag, fill=(248, 250, 252))
                out_frm = cv2.cvtColor(np.array(pil_c), cv2.COLOR_RGB2BGR)

        if mode_fx == "spotlight" and label:
            pil_c = Image.fromarray(cv2.cvtColor(out_frm, cv2.COLOR_BGR2RGB))
            dc = ImageDraw.Draw(pil_c)
            tb = dc.textbbox((0, 0), label, font=font_tag)
            dc.rounded_rectangle([40, h - 76, 68 + (tb[2] - tb[0]), h - 32], radius=8, fill=(10, 16, 30), outline=(250, 204, 21), width=2)
            dc.text((54, h - 68), label, font=font_tag, fill=(248, 250, 252))
            out_frm = cv2.cvtColor(np.array(pil_c), cv2.COLOR_RGB2BGR)

        proc.stdin.write(out_frm.tobytes())

    proc.stdin.close()
    rc = proc.wait()
    if rc != 0:
        raise RuntimeError(f"ffmpeg failed encoding SAM2 output ({rc})")


def mode_track(
    video_path: Path,
    start_ms: int,
    duration_ms: int,
    target: str,
    mode_fx: str,
    label: str,
    text_behind: str,
    out_json: Path,
    out_video: Path | None,
    fps: int,
    cutout: Path | None = None,
    trim_cutout: bool = False,
) -> int:
    frames_bgr, eff_fps = _decode_clip_frames(video_path, start_ms, duration_ms, fps)
    masks, boxes, model_tag = _track_with_sam2_or_fallback(frames_bgr, target)
    for rec in boxes:
        rec["t_s"] = round(rec["idx"] / max(1.0, eff_fps), 4)

    h, w = frames_bgr[0].shape[:2]
    payload = {
        "width": w,
        "height": h,
        "fps": round(eff_fps, 3),
        "target": target,
        "label": label,
        "mode_fx": mode_fx,
        "model": model_tag,
        "frames": boxes,
    }
    if cutout:
        if cutout.suffix.lower() != ".png":
            raise ValueError("--cutout must name a PNG")
        valid = [(i, np.count_nonzero(mask)) for i, mask in enumerate(masks) if mask.any()]
        if not valid:
            raise ValueError("No foreground mask found")
        best = max(valid, key=lambda x: x[1])[0]
        rgba = cv2.cvtColor(frames_bgr[best], cv2.COLOR_BGR2BGRA)
        rgba[:, :, 3] = cv2.GaussianBlur(masks[best], (3, 3), 0)
        if trim_cutout:
            x,y,cw,ch=cv2.boundingRect(rgba[:,:,3])
            payload["cutout_bounds"] = [x,y,cw,ch]
            rgba=rgba[y:y+ch,x:x+cw]
        cutout.parent.mkdir(parents=True, exist_ok=True)
        cutout.write_bytes(cv2.imencode(".png", rgba)[1].tobytes())
        payload["cutout_path"] = str(cutout.resolve())
        payload["cutout_frame"] = int(best)
    out_json.parent.mkdir(parents=True, exist_ok=True)
    out_json.write_text(json.dumps(payload, indent=2), encoding="utf-8")

    if out_video is not None:
        _render_fx_video(frames_bgr, masks, boxes, mode_fx, label, text_behind, eff_fps, out_video)

    print(
        f"TRACK_OBJECT OK ({model_tag}, mode={mode_fx}, frames={len(boxes)}) -> {out_json}"
        + (f" | video={out_video}" if out_video else "")
    )
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore 8.0 SAM2.1 Video Tracking & GroundingDINO Worker")
    ap.add_argument("--mode", required=True, choices=["detect-vault", "track"])
    ap.add_argument("--vault")
    ap.add_argument("--labels", default="")
    ap.add_argument("--max-atoms", type=int, default=0)
    ap.add_argument("--video")
    ap.add_argument("--start-ms", type=int, default=0)
    ap.add_argument("--duration-ms", type=int, default=3500)
    ap.add_argument("--target", default="person")
    ap.add_argument("--mode-fx", default="callout", choices=["callout", "spotlight", "text_behind"])
    ap.add_argument("--label", default="")
    ap.add_argument("--text-behind", default="")
    ap.add_argument("--out-json")
    ap.add_argument("--out-video")
    ap.add_argument("--trim-cutout", action="store_true", help="Remove empty margins for cutout collages")
    ap.add_argument("--cutout", type=Path, help="Save best subject as an RGBA PNG")
    ap.add_argument("--fps", type=int, default=15)
    args = ap.parse_args()

    if args.mode == "detect-vault":
        if not args.vault:
            ap.error("--vault is required for --mode detect-vault")
        return mode_detect_vault(Path(args.vault), args.labels, args.max_atoms)

    if not args.video or not args.out_json:
        ap.error("--video and --out-json are required for --mode track")
    return mode_track(
        Path(args.video),
        args.start_ms,
        args.duration_ms,
        args.target,
        args.mode_fx,
        args.label,
        args.text_behind,
        Path(args.out_json),
        Path(args.out_video) if args.out_video else None,
        args.fps,
        args.cutout,
        args.trim_cutout,
    )


if __name__ == "__main__":
    raise SystemExit(main())

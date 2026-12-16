"""CineCore Auto-SAM2 Single-Image Subject Cutout -> Transparent RGBA PNG.

Uses GroundingDINO-tiny + SAM2.1-hiera-tiny on CUDA/CPU when cached/online,
falling back cleanly to OpenCV GrabCut if offline or no box matches.
"""
from __future__ import annotations

import argparse
import gc
import json
import re
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image


def _load_pretrained(loader, repo_id: str):
    try:
        return loader.from_pretrained(repo_id, local_files_only=True)
    except Exception:
        return loader.from_pretrained(repo_id)


def _normalize_dino_prompt(prompt: str) -> str:
    parts = [p.strip(" .") for p in re.split(r"[,;\n]+", prompt.strip().lower()) if p.strip(" .")]
    return (". ".join(parts) + ".") if parts else "subject. object."


def _resize_max_dim(img: np.ndarray, max_dim: int = 1280) -> np.ndarray:
    h, w = img.shape[:2]
    longest = max(h, w)
    if longest <= max_dim:
        return img
    scale = float(max_dim) / float(longest)
    nw = max(16, int(round(w * scale)))
    nh = max(16, int(round(h * scale)))
    return cv2.resize(img, (nw, nh), interpolation=cv2.INTER_AREA)


def _segment_sam2_or_grabcut(bgr: np.ndarray, prompt: str) -> tuple[np.ndarray, str]:
    h, w = bgr.shape[:2]
    rgb = cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB)
    pil_img = Image.fromarray(rgb)

    try:
        import torch
        from transformers import (
            AutoModelForZeroShotObjectDetection,
            AutoProcessor,
            Sam2Model,
            Sam2Processor,
        )

        device = "cuda" if torch.cuda.is_available() else "cpu"
        det_id = "IDEA-Research/grounding-dino-tiny"
        sam_id = "facebook/sam2.1-hiera-tiny"

        det_proc = _load_pretrained(AutoProcessor, det_id)
        det_mdl = _load_pretrained(AutoModelForZeroShotObjectDetection, det_id).to(device)
        det_mdl.eval()
        clean_p = _normalize_dino_prompt(prompt)
        inputs = det_proc(images=pil_img, text=clean_p, return_tensors="pt").to(device)
        with torch.no_grad():
            outputs = det_mdl(**inputs)
        res = det_proc.post_process_grounded_object_detection(
            outputs, inputs.input_ids, threshold=0.24, text_threshold=0.24, target_sizes=[(h, w)]
        )
        del det_mdl, det_proc, inputs, outputs
        gc.collect()
        if device == "cuda":
            torch.cuda.empty_cache()

        boxes = res[0].get("boxes", []) if res else []
        scores = res[0].get("scores", None) if res else None
        if len(boxes) > 0:
            if scores is not None and len(scores) == len(boxes):
                best_idx = int(torch.argmax(scores).item())
            else:
                best_idx = 0
            best_box = boxes[best_idx]
            x1, y1, x2, y2 = [float(v) for v in best_box.tolist()]
            sam_proc = _load_pretrained(Sam2Processor, sam_id)
            sam_mdl = _load_pretrained(Sam2Model, sam_id).to(device)
            sam_mdl.eval()
            s_in = sam_proc(images=pil_img, input_boxes=[[[x1, y1, x2, y2]]], return_tensors="pt").to(device)
            with torch.no_grad():
                s_out = sam_mdl(**s_in)
            iou_scores = getattr(s_out, "iou_scores", None)
            best_mask_idx = 0
            if iou_scores is not None and iou_scores.numel() > 0:
                best_mask_idx = int(torch.argmax(iou_scores.reshape(-1)).item())
            masks = sam_proc.post_process_masks(s_out.pred_masks.cpu(), s_in["original_sizes"])
            del sam_mdl, sam_proc, s_in, s_out
            gc.collect()
            if device == "cuda":
                torch.cuda.empty_cache()
            m0 = masks[0]
            while m0.ndim > 3:
                m0 = m0[0]
            idx = min(best_mask_idx, int(m0.shape[0]) - 1) if m0.ndim == 3 and m0.shape[0] > 0 else 0
            raw_mask = m0[idx] if m0.ndim == 3 else m0
            m_arr = (raw_mask.numpy() > 0.0).astype(np.uint8)
            if m_arr.shape != (h, w):
                m_arr = cv2.resize(m_arr, (w, h), interpolation=cv2.INTER_NEAREST)
            if int(m_arr.sum()) > 128:
                return (m_arr > 0).astype(np.uint8) * 255, f"sam2:{device}"
    except Exception as exc:
        print(f"[sam2_cutout] SAM2 fallback to GrabCut: {exc}", file=sys.stderr)

    # OpenCV GrabCut foreground fallback (0 external weight needed)
    mask = np.zeros((h, w), np.uint8)
    rect = (max(2, int(w * 0.08)), max(2, int(h * 0.06)), max(16, int(w * 0.84)), max(16, int(h * 0.88)))
    bgd, fgd = np.zeros((1, 65), np.float64), np.zeros((1, 65), np.float64)
    cv2.grabCut(bgr, mask, rect, bgd, fgd, 4, cv2.GC_INIT_WITH_RECT)
    fg = np.where((mask == 2) | (mask == 0), 0, 255).astype(np.uint8)
    if int((fg > 0).sum()) < (h * w) * 0.03:
        fg[:] = 255
    return fg, "grabcut_fallback"


def make_cutout_png(in_path: Path, out_png: Path, target: str, border_px: int = 6) -> dict:
    in_path = in_path.resolve(strict=True)
    raw = np.fromfile(str(in_path), dtype=np.uint8)
    img = cv2.imdecode(raw, cv2.IMREAD_UNCHANGED)
    if img is None:
        raise ValueError(f"Cannot decode image: {in_path}")
    if img.ndim == 2:
        img = cv2.cvtColor(img, cv2.COLOR_GRAY2BGR)
    img = _resize_max_dim(img, 1280)
    if img.shape[2] == 4 and int((img[:, :, 3] < 245).sum()) > 64:
        rgba = cv2.cvtColor(img, cv2.COLOR_BGRA2RGBA)
        alpha = rgba[:, :, 3]
        backend = "existing_alpha"
    else:
        bgr = img[:, :, :3]
        alpha, backend = _segment_sam2_or_grabcut(bgr, target)
        alpha = cv2.GaussianBlur(alpha, (3, 3), 0.8)
        rgb = cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB)
        rgba = np.dstack([rgb, alpha])

    if border_px > 0:
        k = border_px * 2 + 1
        dil = cv2.dilate(alpha, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (k, k)))
        outline = np.zeros_like(rgba)
        outline[:, :, :3] = 250
        outline[:, :, 3] = dil
        base = Image.fromarray(outline, "RGBA")
        fg = Image.fromarray(rgba, "RGBA")
        base.alpha_composite(fg)
        rgba = np.array(base)

    ys, xs = np.where(rgba[:, :, 3] > 20)
    if len(xs) > 0 and len(ys) > 0:
        pad = 10
        x0 = max(0, int(xs.min()) - pad)
        y0 = max(0, int(ys.min()) - pad)
        x1 = min(rgba.shape[1], int(xs.max()) + pad + 1)
        y1 = min(rgba.shape[0], int(ys.max()) + pad + 1)
        rgba = rgba[y0:y1, x0:x1]

    out_png.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(rgba, "RGBA").save(out_png)
    return {"out": str(out_png), "width": int(rgba.shape[1]), "height": int(rgba.shape[0]), "backend": backend}


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Auto-SAM2 Transparent Cutout PNG")
    ap.add_argument("--input", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--target", default="person. face. airplane. ship. car. building. object.")
    ap.add_argument("--border-px", type=int, default=6)
    args = ap.parse_args()
    res = make_cutout_png(args.input, args.out, args.target, max(0, args.border_px))
    print(json.dumps(res, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

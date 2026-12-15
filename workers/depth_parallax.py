"""
Local 2.5D depth map generator
Uses `depth-anything/Depth-Anything-V2-Small-hf` via transformers on GPU (respecting HF_HOME)
with deterministic OpenCV edge/saliency + vertical depth gradient fallback if offline.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import cv2
import numpy as np


def _fallback_depth_map(bgr: np.ndarray) -> np.ndarray:
    h, w = bgr.shape[:2]
    gray = cv2.cvtColor(bgr, cv2.COLOR_BGR2GRAY).astype(np.float32) / 255.0
    lap = np.abs(cv2.Laplacian(gray, cv2.CV_32F, ksize=3))
    lap_blur = cv2.GaussianBlur(lap, (0, 0), sigmaX=max(6.0, min(w, h) * 0.04))
    if lap_blur.max() > 1e-6:
        lap_blur /= float(lap_blur.max())
    yy = np.linspace(0.15, 0.92, h, dtype=np.float32)[:, None]
    grad = np.repeat(yy, w, axis=1)
    cx, cy = w * 0.5, h * 0.45
    yy_i, xx_i = np.mgrid[0:h, 0:w].astype(np.float32)
    radial = 1.0 - np.clip(
        np.sqrt(
            ((xx_i - cx) / max(1.0, w * 0.65)) ** 2
            + ((yy_i - cy) / max(1.0, h * 0.65)) ** 2
        ),
        0.0,
        1.0,
    )
    depth = np.clip(0.45 * grad + 0.30 * radial + 0.25 * lap_blur, 0.0, 1.0)
    depth = cv2.GaussianBlur(depth, (0, 0), sigmaX=max(4.0, min(w, h) * 0.015))
    return np.clip(depth * 255.0, 0, 255).astype(np.uint8)


def generate_depth_map(
    in_path: Path, out_path: Path, model_id: str, download: bool = False
) -> str:
    bgr = cv2.imread(str(in_path))
    if bgr is None:
        raise FileNotFoundError(f"Failed to read image: {in_path}")
    h, w = bgr.shape[:2]

    mode_used = "fallback_opencv"
    depth_u8 = None
    try:
        # Check the local cache before importing PyTorch for each still.
        if not download and not Path(model_id).is_dir():
            from huggingface_hub import try_to_load_from_cache

            if not isinstance(try_to_load_from_cache(model_id, "config.json"), str):
                raise FileNotFoundError("depth weights absent from local cache")
        from PIL import Image
        import torch
        from transformers import AutoImageProcessor, AutoModelForDepthEstimation

        device = "cuda" if torch.cuda.is_available() else "cpu"
        proc = AutoImageProcessor.from_pretrained(
            model_id, local_files_only=not download
        )
        model = (
            AutoModelForDepthEstimation.from_pretrained(
                model_id, local_files_only=not download
            )
            .to(device)
            .eval()
        )
        pil_img = Image.fromarray(cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB))
        inputs = proc(images=pil_img, return_tensors="pt").to(device)
        with torch.no_grad():
            outputs = model(**inputs)
            pred = outputs.predicted_depth
            pred = torch.nn.functional.interpolate(
                pred.unsqueeze(1), size=(h, w), mode="bicubic", align_corners=False
            ).squeeze()
            d = pred.float().cpu().numpy()
        d_min, d_max = float(d.min()), float(d.max())
        if d_max - d_min > 1e-6:
            norm = (d - d_min) / (d_max - d_min)
            depth_u8 = np.clip(norm * 255.0, 0, 255).astype(np.uint8)
            mode_used = f"depth_anything_v2:{device}"
    except Exception as exc:
        print(f"depth_parallax fallback ({exc})", flush=True)

    if depth_u8 is None:
        depth_u8 = _fallback_depth_map(bgr)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    if not cv2.imwrite(str(out_path), depth_u8):
        raise OSError(f"Cannot save depth map at {out_path}")
    return mode_used


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", required=True)
    ap.add_argument("--out-depth", required=True)
    ap.add_argument("--model", default="depth-anything/Depth-Anything-V2-Small-hf")
    ap.add_argument(
        "--download",
        action="store_true",
        help="Allow fetching the selected model from Hugging Face",
    )
    args = ap.parse_args()
    mode = generate_depth_map(
        Path(args.input), Path(args.out_depth), args.model, args.download
    )
    print(f"DEPTH OK ({mode}) -> {args.out_depth}")


if __name__ == "__main__":
    main()

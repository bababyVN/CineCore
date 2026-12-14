"""
CineCore 7.0 Worker: CIELAB Reinhard Color Normalization
Applies subtle Look Bible matching across heterogeneous Internet photos & videos
to eliminate visual patchwork without harming skin tones or intentionally dark scenes.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import cv2
import numpy as np

# Target CIELAB stats: (L_mean, L_std, a_mean, a_std, b_mean, b_std)
# Note: OpenCV LAB stores L in [0..255], a,b shifted around 128.
LOOK_BIBLES: dict[str, tuple[float, float, float, float, float, float]] = {
    "top15_docu": (118.0, 52.0, 129.0, 12.0, 132.0, 16.0),
    "phephim_recap": (112.0, 56.0, 130.0, 13.5, 131.0, 18.0),
    "investigative_news": (126.0, 48.0, 127.0, 10.0, 126.0, 14.0),
    "tstudio_tribute": (122.0, 50.0, 129.5, 11.5, 135.0, 18.5),
}


def compute_lab_gain_bias(img_bgr: np.ndarray, target: tuple[float, float, float, float, float, float], alpha: float) -> tuple[np.ndarray, np.ndarray]:
    lab = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2LAB).astype(np.float32)
    tL_m, tL_s, ta_m, ta_s, tb_m, tb_s = target
    tgt_m = np.array([tL_m, ta_m, tb_m], dtype=np.float32)
    tgt_s = np.array([tL_s, ta_s, tb_s], dtype=np.float32)

    src_m = lab.reshape(-1, 3).mean(axis=0)
    src_s = np.maximum(lab.reshape(-1, 3).std(axis=0), 4.0)
    scale = np.clip(tgt_s / src_s, 0.72, 1.38)
    blended_scale = (1.0 - alpha) * np.ones(3, dtype=np.float32) + alpha * scale
    blended_m = (1.0 - alpha) * src_m + alpha * tgt_m
    return blended_scale, (blended_m - blended_scale * src_m)


def apply_lab_transfer(img_bgr: np.ndarray, gain: np.ndarray, bias: np.ndarray) -> np.ndarray:
    lab = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2LAB).astype(np.float32)
    lab = np.clip(lab * gain + bias, 0.0, 255.0).astype(np.uint8)
    return cv2.cvtColor(lab, cv2.COLOR_LAB2BGR)


def color_match_media(in_path: Path, out_path: Path, look: str, alpha: float) -> None:
    target = LOOK_BIBLES.get(look, LOOK_BIBLES["top15_docu"])
    alpha = float(np.clip(alpha, 0.0, 0.85))
    ext = in_path.suffix.lower()
    out_path.parent.mkdir(parents=True, exist_ok=True)

    if ext in (".jpg", ".jpeg", ".png", ".webp", ".bmp"):
        img = cv2.imread(str(in_path))
        if img is None:
            raise FileNotFoundError(f"Cannot read image: {in_path}")
        gain, bias = compute_lab_gain_bias(img, target, alpha)
        matched = apply_lab_transfer(img, gain, bias)
        cv2.imwrite(str(out_path), matched)
        return

    cap = cv2.VideoCapture(str(in_path))
    if not cap.isOpened():
        raise FileNotFoundError(f"Cannot open video: {in_path}")
    fps = cap.get(cv2.CAP_PROP_FPS) or 24.0
    w = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH))
    h = int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
    total = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0)

    samples: list[np.ndarray] = []
    for frac in (0.15, 0.50, 0.85):
        if total > 0:
            cap.set(cv2.CAP_PROP_POS_FRAMES, int(total * frac))
        ok, frm = cap.read()
        if ok and frm is not None:
            samples.append(frm)
    if not samples:
        cap.release()
        raise RuntimeError(f"No readable frames in video: {in_path}")

    gains, biases = [], []
    for sf in samples:
        g, b = compute_lab_gain_bias(sf, target, alpha)
        gains.append(g)
        biases.append(b)
    mean_gain = np.mean(gains, axis=0)
    mean_bias = np.mean(biases, axis=0)

    cap.set(cv2.CAP_PROP_POS_FRAMES, 0)
    fourcc = cv2.VideoWriter_fourcc(*"mp4v")
    writer = cv2.VideoWriter(str(out_path), fourcc, fps, (w, h))
    while True:
        ok, frm = cap.read()
        if not ok or frm is None:
            break
        writer.write(apply_lab_transfer(frm, mean_gain, mean_bias))
    writer.release()
    cap.release()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", required=True)
    ap.add_argument("--output", required=True)
    ap.add_argument("--look", default="top15_docu")
    ap.add_argument("--alpha", type=float, default=0.38)
    args = ap.parse_args()
    color_match_media(Path(args.input), Path(args.output), args.look, args.alpha)
    print(f"COLOR_MATCH OK (look={args.look}, alpha={args.alpha}) -> {args.output}")


if __name__ == "__main__":
    main()

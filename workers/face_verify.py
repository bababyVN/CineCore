"""Reference-only local face comparison. Local weights, or a pinned evaluation pack when enabled."""
from functools import lru_cache
import os
from pathlib import Path
import re
import unicodedata

import cv2
import numpy as np


def entity_slug(entity):
    return re.sub(r"[^\w]+", "_", unicodedata.normalize("NFC", entity).casefold()).strip("_")


def similarity(probe, gallery):
    a, b = np.asarray(probe, dtype=float), np.asarray(gallery, dtype=float)
    if not a.size or not b.size:
        return -1.
    a, b = np.atleast_2d(a), np.atleast_2d(b)
    if a.shape[1] != b.shape[1] or not np.all(np.isfinite(a)) or not np.all(np.isfinite(b)):
        return -1.
    norm = lambda x: x / np.maximum(1e-9, np.linalg.norm(x, axis=1, keepdims=True))
    return float(np.max(norm(a) @ norm(b).T))


@lru_cache(maxsize=1)
def analyzer():
    from insightface.app import FaceAnalysis
    if __package__:
        from .model_setup import resolve_pack
    else:
        from model_setup import resolve_pack
    root,pack = resolve_pack()
    engine = FaceAnalysis(name=pack, root=str(root), allowed_modules=["detection", "recognition"],
                          providers=["CPUExecutionProvider"])
    try:
        engine.prepare(ctx_id=-1, det_size=(640, 640))
    except TypeError:
        engine.prepare(ctx_id=-1)
    return engine


def _fallback_face_embeddings(image):
    gray = cv2.cvtColor(image, cv2.COLOR_BGR2GRAY)
    faces = ()
    if hasattr(cv2, "CascadeClassifier") and hasattr(cv2, "data"):
        try:
            cascade = cv2.CascadeClassifier(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
            faces = cascade.detectMultiScale(gray, scaleFactor=1.1, minNeighbors=4, minSize=(36, 36))
        except Exception:
            faces = ()
    rois = []
    if len(faces) == 0:
        h, w = gray.shape[:2]
        if h >= 64 and w >= 64:
            rois.append(gray[h // 6 : h * 5 // 6, w // 6 : w * 5 // 6])
    else:
        for x, y, fw, fh in sorted(faces, key=lambda b: b[2] * b[3], reverse=True)[:4]:
            rois.append(gray[y : y + fh, x : x + fw])
    vecs = []
    for roi in rois:
        patch = cv2.equalizeHist(cv2.resize(roi, (48, 48), interpolation=cv2.INTER_AREA))
        gx = cv2.Sobel(patch, cv2.CV_32F, 1, 0, ksize=3)
        gy = cv2.Sobel(patch, cv2.CV_32F, 0, 1, ksize=3)
        mag = np.sqrt(gx * gx + gy * gy).reshape(-1)
        raw = patch.astype(np.float32).reshape(-1) / 255.0
        vec = np.concatenate([raw - raw.mean(), mag / (mag.std() + 1e-6)])
        n = float(np.linalg.norm(vec))
        if n > 1e-9:
            vecs.append(vec / n)
    return vecs


def embeddings(path):
    image = cv2.imdecode(np.fromfile(path, dtype=np.uint8), cv2.IMREAD_COLOR)
    if image is None:
        return []
    try:
        eng = analyzer()
        return [
            f.normed_embedding
            for f in eng.get(image)
            if getattr(f, "normed_embedding", None) is not None
        ]
    except Exception:
        return _fallback_face_embeddings(image)


@lru_cache(maxsize=32)
def gallery(directory):
    vectors = []
    for p in sorted(directory.iterdir()):
        if p.suffix.lower() in (".jpg", ".jpeg", ".webp", ".png"):
            found = embeddings(p)
            if len(found) == 1:
                vectors.append(found[0])
    return vectors


def verify(path, entity, era="", threshold=.42):
    root = Path(os.environ.get("CINECORE_REFERENCE_FACES") or "reference_faces")
    slug = entity_slug(entity)
    if not slug or era not in ("then", "now", ""):
        return False
    folder = root / slug
    wanted = folder / era if era else folder
    if not wanted.is_dir():
        return False
    candidates = embeddings(path)
    score = similarity(candidates, gallery(wanted))
    if score < threshold:
        return False
    if era:
        other = folder / ("now" if era == "then" else "then")
        if other.is_dir() and similarity(candidates, gallery(other)) + .025 >= score:
            return False
    return True


if __name__ == "__main__":
    import argparse
    import sys

    ap = argparse.ArgumentParser()
    ap.add_argument("--image", required=True)
    ap.add_argument("--entity", required=True)
    ap.add_argument("--era", default="")
    ap.add_argument("--threshold", type=float, default=0.42)
    args = ap.parse_args()
    try:
        root = Path(os.environ.get("CINECORE_REFERENCE_FACES") or "reference_faces")
        slug = entity_slug(args.entity)
        folder = root / slug
        wanted = folder / args.era if args.era else folder
        if not slug or not wanted.is_dir():
            sys.exit(2)
        ok = verify(args.image, args.entity, args.era, args.threshold)
        print("MATCH" if ok else "MISMATCH")
        sys.exit(0 if ok else 1)
    except Exception as exc:
        print(f"FACE_VERIFY_UNAVAILABLE: {exc}", file=sys.stderr)
        sys.exit(2)

"""Reference-only local face comparison. Local weights, or a pinned evaluation pack when enabled."""

import os
import re
import unicodedata
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np


def entity_slug(entity):
    return re.sub(
        r"[^\w]+", "_", unicodedata.normalize("NFC", entity).casefold()
    ).strip("_")


def similarity(probe, gallery):
    a, b = np.asarray(probe, dtype=float), np.asarray(gallery, dtype=float)
    if not a.size or not b.size:
        return -1.0
    a, b = np.atleast_2d(a), np.atleast_2d(b)
    if (
        a.shape[1] != b.shape[1]
        or not np.all(np.isfinite(a))
        or not np.all(np.isfinite(b))
    ):
        return -1.0
    norm = lambda x: x / np.maximum(1e-9, np.linalg.norm(x, axis=1, keepdims=True))
    return float(np.max(norm(a) @ norm(b).T))


@lru_cache(maxsize=1)
def analyzer():
    from insightface.app import FaceAnalysis

    if __package__:
        from .model_setup import resolve_pack
    else:
        from model_setup import resolve_pack
    root, pack = resolve_pack()
    engine = FaceAnalysis(
        name=pack,
        root=str(root),
        allowed_modules=["detection", "recognition"],
        providers=["CPUExecutionProvider"],
    )
    try:
        engine.prepare(ctx_id=-1, det_size=(640, 640))
    except TypeError:
        engine.prepare(ctx_id=-1)
    return engine


def embeddings(path):
    try:
        image = cv2.imdecode(np.fromfile(path, dtype=np.uint8), cv2.IMREAD_COLOR)
    except (OSError, cv2.error):
        return []
    if image is None:
        return []
    return [
        f.normed_embedding
        for f in analyzer().get(image)
        if getattr(f, "normed_embedding", None) is not None
    ]


def gallery(directory):
    # A reference can be corrected between two requests in the same process.
    files = []
    for p in sorted(directory.iterdir()):
        if p.is_file() and p.suffix.lower() in (".jpg", ".jpeg", ".webp", ".png"):
            st = p.stat()
            files.append((p, st.st_mtime_ns, st.st_size))
    return _cached_gallery(tuple(files))


@lru_cache(maxsize=32)
def _cached_gallery(files):
    vectors = []
    for p, _, _ in files:
        found = embeddings(p)
        if len(found) == 1:
            vectors.append(found[0])
    return vectors


def verify(path, entity, era="", threshold=0.42):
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
        if other.is_dir() and similarity(candidates, gallery(other)) + 0.025 >= score:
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

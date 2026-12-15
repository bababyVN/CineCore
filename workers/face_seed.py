"""Auto-Seed clean reference portraits into reference_faces/<entity_slug>/[<era>/].

Sources: Wikipedia PageImages REST API -> Wikimedia Commons -> optional TMDB_API_KEY.
Validates faces locally with OpenCV before saving so face_verify.py has clean anchors.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import unicodedata
import urllib.parse
import urllib.request
from pathlib import Path

import cv2
import numpy as np

UA = "CineCore-FaceSeed/9.5 (+https://github.com/bababyVN/CineCore)"


def entity_slug(entity: str) -> str:
    return re.sub(r"[^\w]+", "_", unicodedata.normalize("NFC", entity).casefold()).strip("_")


def _http_json(url: str, headers: dict[str, str] | None = None, timeout: int = 12) -> dict:
    hdrs = {"User-Agent": UA, "Accept": "application/json"}
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, headers=hdrs)
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8", errors="replace"))


def _download_bytes(url: str, timeout: int = 15) -> bytes | None:
    try:
        req = urllib.request.Request(url, headers={"User-Agent": UA})
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = resp.read(8 * 1024 * 1024)
            return data if len(data) >= 4096 else None
    except Exception:
        return None


def _has_clear_face(img_bytes: bytes) -> bool:
    arr = np.frombuffer(img_bytes, dtype=np.uint8)
    img = cv2.imdecode(arr, cv2.IMREAD_COLOR)
    if img is None:
        return False
    h, w = img.shape[:2]
    if min(h, w) < 160:
        return False
    if hasattr(cv2, "CascadeClassifier") and hasattr(cv2, "data"):
        try:
            gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
            cascade = cv2.CascadeClassifier(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
            faces = cascade.detectMultiScale(gray, scaleFactor=1.1, minNeighbors=4, minSize=(42, 42))
            return 1 <= len(faces) <= 2
        except Exception:
            pass
    return 0.55 <= (w / max(1, h)) <= 1.65


def _gather_portrait_urls(entity: str, era: str, limit: int) -> list[str]:
    urls: list[str] = []
    tmdb_key = os.environ.get("TMDB_API_KEY", "").strip()
    if tmdb_key:
        try:
            q = urllib.parse.quote(entity)
            res = _http_json(f"https://api.themoviedb.org/3/search/person?api_key={tmdb_key}&query={q}")
            for p in (res.get("results") or [])[:2]:
                pid = p.get("id")
                pp = p.get("profile_path")
                if pp:
                    urls.append(f"https://image.tmdb.org/t/p/w780{pp}")
                if pid:
                    imgs = _http_json(f"https://api.themoviedb.org/3/person/{pid}/images?api_key={tmdb_key}")
                    for prof in (imgs.get("profiles") or [])[:3]:
                        fp = prof.get("file_path")
                        if fp:
                            urls.append(f"https://image.tmdb.org/t/p/w780{fp}")
        except Exception:
            pass

    # Wikipedia PageImages (no key)
    try:
        q_slug = urllib.parse.quote(entity.strip().replace(" ", "_"))
        summ = _http_json(f"https://en.wikipedia.org/api/rest_v1/page/summary/{q_slug}")
        orig = (summ.get("originalimage") or {}).get("source")
        thumb = (summ.get("thumbnail") or {}).get("source")
        if orig:
            urls.append(orig)
        if thumb:
            urls.append(thumb)
    except Exception:
        pass

    # Wikimedia Commons image search (supports era hints like 1998 / young / portrait)
    try:
        era_hint = " young" if era == "then" else (" recent" if era == "now" else "")
        search_q = urllib.parse.quote(f"{entity}{era_hint} portrait")
        cm_url = (
            "https://commons.wikimedia.org/w/api.php?action=query&generator=search"
            f"&gsrnamespace=6&gsrsearch={search_q}&gsrlimit=6&prop=imageinfo&iiprop=url|mime&format=json"
        )
        cm = _http_json(cm_url)
        for page in (cm.get("query") or {}).get("pages", {}).values():
            for ii in page.get("imageinfo") or []:
                mime = ii.get("mime", "")
                if mime in ("image/jpeg", "image/png", "image/webp") and ii.get("url"):
                    urls.append(ii["url"])
    except Exception:
        pass

    dedup: list[str] = []
    for u in urls:
        if u and u not in dedup:
            dedup.append(u)
    return dedup[: max(limit * 3, 6)]


def seed_entity(entity: str, out_dir: Path, era: str = "", max_photos: int = 3) -> int:
    slug = entity_slug(entity)
    if not slug:
        return 0
    dest_dir = (out_dir / slug / era) if era in ("then", "now") else (out_dir / slug)
    dest_dir.mkdir(parents=True, exist_ok=True)
    existing = [p for p in dest_dir.iterdir() if p.suffix.lower() in (".jpg", ".jpeg", ".png", ".webp")]
    if len(existing) >= max_photos:
        return len(existing)

    saved = len(existing)
    for idx, url in enumerate(_gather_portrait_urls(entity, era, max_photos), 1):
        if saved >= max_photos:
            break
        raw = _download_bytes(url)
        if not raw or not _has_clear_face(raw):
            continue
        arr = np.frombuffer(raw, dtype=np.uint8)
        img = cv2.imdecode(arr, cv2.IMREAD_COLOR)
        if img is None:
            continue
        out_p = dest_dir / f"seed_{idx:02d}_{saved + 1:02d}.jpg"
        ok, enc = cv2.imencode(".jpg", img, [int(cv2.IMWRITE_JPEG_QUALITY), 92])
        if ok:
            out_p.write_bytes(enc.tobytes())
            saved += 1
    return saved


def _extract_entities_from_blueprint(bp: dict) -> list[tuple[str, str]]:
    found: list[tuple[str, str]] = []
    seen: set[tuple[str, str]] = set()
    for n in bp.get("nodes") or []:
        era = str(n.get("required_phase") or "")
        if era not in ("then", "now"):
            era = ""
        for sq in n.get("search_queries") or []:
            if isinstance(sq, dict) and sq.get("entity"):
                key = (str(sq["entity"]).strip(), str(sq.get("era") or era))
                if key[0] and key not in seen:
                    seen.add(key)
                    found.append(key)
        scope = str(n.get("required_scope") or "").strip()
        if scope and " " in scope and not scope.startswith("char_"):
            key = (scope, era)
            if key not in seen:
                seen.add(key)
                found.append(key)
    return found


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Auto-Reference Face Seeder")
    ap.add_argument("--entity", default="")
    ap.add_argument("--era", default="", choices=["", "then", "now"])
    ap.add_argument("--blueprint", type=Path)
    ap.add_argument("--out-dir", type=Path, default=Path(os.environ.get("CINECORE_REFERENCE_FACES") or "reference_faces"))
    ap.add_argument("--max-photos", type=int, default=3)
    args = ap.parse_args()

    total = 0
    targets: list[tuple[str, str]] = []
    if args.entity.strip():
        targets.append((args.entity.strip(), args.era))
    if args.blueprint and args.blueprint.is_file():
        bp = json.loads(args.blueprint.read_text(encoding="utf-8-sig"))
        targets.extend(_extract_entities_from_blueprint(bp))

    for ent, era in targets:
        n = seed_entity(ent, args.out_dir, era, args.max_photos)
        print(f"FACE_SEED {ent!r} (era={era or 'any'}) -> {n} photo(s)")
        total += n
    print(f"FACE_SEED DONE total={total} -> {args.out_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

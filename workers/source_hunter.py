"""Federated Multi-Tier Smart Source Hunter for CineCore v1.0:
- Legal/public/clean media discovery ONLY (never bypasses paywalls or removes stock watermarks).
- Channels: Local scan, Wikimedia Commons, English Wikipedia, Openverse, optional TMDB/Pexels/Pixabay,
  Internet Archive (video + CC0/PD audio BGM), yt-dlp slice-only (YouTube + Dailymotion fallback).
- GPU SigLIP2-So400m thumbnail pre-filter: scores candidate frames, then materializes a bounded comparison pool of HD clips.
- Closed-loop gap refill (`--mode hunt-gaps`) targeting weak beats (`SigLIP < threshold` or missing atoms).
"""
from __future__ import annotations

import argparse
import hashlib
import math
import sys
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path
if __package__:
    from .editorial_metadata import auto_search_needed, chosen_similarity, visual_request
else:
    from editorial_metadata import auto_search_needed, chosen_similarity, visual_request

if __package__:
    from .source_windows import clean_query, select_query, section, transcript_window, words
else:
    from source_windows import clean_query, select_query, section, transcript_window, words

import cv2
import numpy as np
from PIL import Image

GLOBAL_CACHE_DIR = Path(os.environ.get("CINECORE_CACHE_ROOT") or Path(__file__).resolve().parents[1] / "global_cache")

USER_AGENT = "CineCore/1.0 (documentary research engine)"
VIDEO_EXT = {".mp4", ".mkv", ".mov", ".webm", ".avi", ".m4v"}
IMAGE_EXT = {".jpg", ".jpeg", ".png", ".webp"}
_SPAM_TITLE_RE = re.compile(
    r"\b(reaction|podcast|livestream|stream vod|ai generated|ai cover|fan made|fanmade|gameplay|roblox|minecraft)\b|#shorts\b",
    re.IGNORECASE,
)
_SKIP_PHOTO_RE = re.compile(
    r"\b(grave|tomb|headstone|plaque|wax|statue|autograph|signature|mural|svg|logo|icon|flag|map_of|diagram)\b",
    re.IGNORECASE,
)
_WATERMARK_DOMAINS = (
    "gettyimages",
    "shutterstock",
    "alamy",
    "istockphoto",
    "dreamstime",
    "123rf",
    "depositphotos",
    "vecteezy",
    "megapixl",
)


def _load_dotenv_keys() -> None:
    env_file = Path(__file__).resolve().parents[1] / ".env"
    if not env_file.is_file():
        return
    for line in env_file.read_text(encoding="utf-8", errors="ignore").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        k = k.strip()
        v = v.strip().strip('"').strip("'")
        if k and k not in os.environ:
            os.environ[k] = v


def _safe_id(prefix: str, seed: str) -> str:
    h = hashlib.sha1(seed.encode("utf-8", errors="ignore")).hexdigest()[:10]
    slug = re.sub(r"[^a-z0-9]+", "_", prefix.lower()).strip("_")[:24] or "src"
    return f"{slug}_{h}"


def _is_watermarked_url(url: str) -> bool:
    low = (url or "").lower()
    return any(dom in low for dom in _WATERMARK_DOMAINS)


def _http_json(url: str, params: dict | None = None, headers: dict | None = None, timeout: float = 18.0) -> dict:
    if params:
        url = f"{url}?{urllib.parse.urlencode(params, doseq=True)}"
    hdrs = {"User-Agent": USER_AGENT}
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, headers=hdrs)
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8", errors="replace"))


def _download_file(url: str, dest: Path, timeout: float = 40.0) -> Path:
    if _is_watermarked_url(url):
        raise ValueError(f"Blocked watermarked domain URL: {url}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.with_name(dest.name + ".part")
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=timeout) as resp, part.open("wb") as fh:
        shutil.copyfileobj(resp, fh)
    part.replace(dest)
    return dest


def _compute_phash_file(path: Path) -> str | None:
    img = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    if img is None:
        return None
    small = cv2.resize(img, (8, 8), interpolation=cv2.INTER_AREA)
    mean = float(small.mean())
    bits = 0
    for i, v in enumerate(small.flatten()):
        if v >= mean:
            bits |= (1 << i)
    return f"{bits:016x}"


def _phash_hamming(a: str, b: str) -> int:
    try:
        return (int(a, 16) ^ int(b, 16)).bit_count()
    except Exception:
        return 64


# ------------------------------------------------------------------ Local Dir Scanner
def scan_local_dir(local_dir: Path) -> list[dict]:
    entries: list[dict] = []
    if not local_dir.is_dir():
        return entries
    for p in sorted(local_dir.rglob("*")):
        if not p.is_file():
            continue
        ext = p.suffix.lower()
        if ext not in VIDEO_EXT and ext not in IMAGE_EXT:
            continue
        low_full = str(p).lower()
        if any(k in low_full for k in ("now", "today", "recent", "2024", "2025", "2026", "portrait", "walk_of_fame")):
            phase = "now"
        elif any(k in low_full for k in ("interview", "talkshow", "featurette", "press")):
            phase = "interview"
        else:
            phase = "then"
        words = [w for w in re.split(r"[^a-z0-9]+", p.stem.lower()) if len(w) >= 3][:8]
        entries.append(
            {
                "id": _safe_id("local", str(p.resolve())),
                "title": p.stem.replace("_", " ").strip()[:80],
                "path": str(p.resolve()),
                "phase": phase,
                "tags": words,
            }
        )
    return entries


# ------------------------------------------------------------------ Photo Searchers (Legal & Watermark-Free)
def search_wikimedia_photos(query: str, limit: int = 6, min_side: int = 600) -> list[dict]:
    try:
        data = _http_json(
            "https://commons.wikimedia.org/w/api.php",
            {
                "action": "query",
                "format": "json",
                "generator": "search",
                "gsrnamespace": 6,
                "gsrsearch": f"{query} filetype:bitmap",
                "gsrlimit": 16,
                "prop": "imageinfo",
                "iiprop": "url|size|extmetadata|mime",
                "iiurlwidth": 1600,
            },
        )
    except Exception:
        return []
    pages = sorted((data.get("query") or {}).get("pages", {}).values(), key=lambda p: p.get("index", 0))
    out: list[dict] = []
    for page in pages:
        info = (page.get("imageinfo") or [{}])[0]
        if info.get("mime") not in ("image/jpeg", "image/png"):
            continue
        w, h = int(info.get("width") or 0), int(info.get("height") or 0)
        if min(w, h) < min_side:
            continue
        meta = info.get("extmetadata") or {}
        lic = (meta.get("LicenseShortName") or {}).get("value", "")
        if any(bad in lic.lower() for bad in ("non-commercial", "-nc", "-nd")):
            continue
        title = page.get("title", "").removeprefix("File:")
        if _SKIP_PHOTO_RE.search(title):
            continue
        hd_url = info.get("thumburl") if w > 1920 else info.get("url")
        if not hd_url or _is_watermarked_url(hd_url):
            continue
        thumb_url = info.get("thumburl") or hd_url
        out.append({"title": title, "thumb_url": thumb_url, "hd_url": hd_url, "source": "wikimedia"})
        if len(out) >= limit:
            break
    return out


def search_wikipedia_photos(query: str, limit: int = 5, min_side: int = 550) -> list[dict]:
    try:
        sdata = _http_json(
            "https://en.wikipedia.org/w/api.php",
            {"action": "query", "list": "search", "srsearch": query, "srlimit": 3, "format": "json"},
        )
        titles = [x["title"] for x in (sdata.get("query") or {}).get("search", []) if x.get("title")]
        if not titles:
            return []
        idata = _http_json(
            "https://en.wikipedia.org/w/api.php",
            {"action": "query", "titles": "|".join(titles[:2]), "prop": "images", "imlimit": 20, "format": "json"},
        )
        ftitles = []
        for pg in (idata.get("query") or {}).get("pages", {}).values():
            for im in pg.get("images") or []:
                t = im.get("title", "")
                if t.lower().endswith((".jpg", ".jpeg", ".png")) and not _SKIP_PHOTO_RE.search(t):
                    ftitles.append(t)
        if not ftitles:
            return []
        info_data = _http_json(
            "https://en.wikipedia.org/w/api.php",
            {
                "action": "query",
                "titles": "|".join(ftitles[:12]),
                "prop": "imageinfo",
                "iiprop": "url|size|mime",
                "iiurlwidth": 1600,
                "format": "json",
            },
        )
    except Exception:
        return []
    out: list[dict] = []
    for pg in (info_data.get("query") or {}).get("pages", {}).values():
        info = (pg.get("imageinfo") or [{}])[0]
        if info.get("mime") not in ("image/jpeg", "image/png"):
            continue
        w, h = int(info.get("width") or 0), int(info.get("height") or 0)
        if min(w, h) < min_side:
            continue
        hd_url = info.get("thumburl") if w > 1920 else info.get("url")
        if not hd_url or _is_watermarked_url(hd_url):
            continue
        out.append(
            {
                "title": pg.get("title", "").removeprefix("File:"),
                "thumb_url": info.get("thumburl") or hd_url,
                "hd_url": hd_url,
                "source": "wikipedia",
            }
        )
        if len(out) >= limit:
            break
    return out


def search_openverse_photos(query: str, limit: int = 5, min_side: int = 600) -> list[dict]:
    try:
        data = _http_json(
            "https://api.openverse.org/v1/images/",
            {"q": query, "page_size": 12, "license_type": "commercial,modification"},
        )
    except Exception:
        return []
    out: list[dict] = []
    for item in data.get("results") or []:
        url = item.get("url") or ""
        if not url or _is_watermarked_url(url):
            continue
        w, h = int(item.get("width") or 0), int(item.get("height") or 0)
        if w and h and min(w, h) < min_side:
            continue
        title = item.get("title") or query
        if _SKIP_PHOTO_RE.search(title):
            continue
        out.append(
            {
                "title": title[:80],
                "thumb_url": item.get("thumbnail") or url,
                "hd_url": url,
                "source": "openverse",
            }
        )
        if len(out) >= limit:
            break
    return out


def search_tmdb_images(query: str, limit: int = 6) -> list[dict]:
    key = os.environ.get("TMDB_API_KEY", "").strip()
    if not key:
        return []
    out: list[dict] = []
    try:
        mdata = _http_json(
            "https://api.themoviedb.org/3/search/multi",
            {"api_key": key, "query": query[:60], "include_adult": "false"},
        )
        for res in (mdata.get("results") or [])[:4]:
            mtype = res.get("media_type")
            mid = res.get("id")
            if mtype == "person" and res.get("profile_path"):
                p = res["profile_path"]
                out.append(
                    {
                        "title": res.get("name") or query,
                        "thumb_url": f"https://image.tmdb.org/t/p/w300{p}",
                        "hd_url": f"https://image.tmdb.org/t/p/original{p}",
                        "source": "tmdb_person",
                    }
                )
            elif mtype == "movie" and mid:
                imgs = _http_json(f"https://api.themoviedb.org/3/movie/{mid}/images", {"api_key": key})
                for b in (imgs.get("backdrops") or [])[:4]:
                    fp = b.get("file_path")
                    if fp:
                        out.append(
                            {
                                "title": res.get("title") or query,
                                "thumb_url": f"https://image.tmdb.org/t/p/w300{fp}",
                                "hd_url": f"https://image.tmdb.org/t/p/w1280{fp}",
                                "source": "tmdb_movie",
                            }
                        )
    except Exception:
        pass
    return out[:limit]


def search_pexels_photos(query: str, limit: int = 5) -> list[dict]:
    key = os.environ.get("PEXELS_API_KEY", "").strip()
    if not key:
        return []
    try:
        data = _http_json(
            "https://api.pexels.com/v1/search",
            {"query": query[:60], "per_page": limit},
            headers={"Authorization": key},
        )
    except Exception:
        return []
    out: list[dict] = []
    for p in data.get("photos") or []:
        src = p.get("src") or {}
        hd = src.get("large2x") or src.get("original") or src.get("large")
        th = src.get("medium") or hd
        if hd:
            out.append({"title": (p.get("alt") or query)[:80], "thumb_url": th, "hd_url": hd, "source": "pexels"})
    return out[:limit]


def search_tmdb_trailers(query: str, limit: int = 3) -> list[dict]:
    """Fetch official YouTube trailer/clip URLs for a movie from TMDB (zero reaction/spam)."""
    key = os.environ.get("TMDB_API_KEY", "").strip()
    if not key:
        return []
    out: list[dict] = []
    try:
        mdata = _http_json(
            "https://api.themoviedb.org/3/search/movie",
            {"api_key": key, "query": query[:60], "include_adult": "false"},
        )
        for mv in (mdata.get("results") or [])[:2]:
            mid = mv.get("id")
            mtitle = mv.get("title") or query
            if not mid:
                continue
            vdata = _http_json(f"https://api.themoviedb.org/3/movie/{mid}/videos", {"api_key": key})
            for vid in vdata.get("results") or []:
                if vid.get("site") == "YouTube" and vid.get("key") and vid.get("type") in ("Clip", "Trailer", "Featurette", "Teaser"):
                    out.append(
                        {
                            "title": f"{mtitle} - {vid.get('name', 'Official')}",
                            "url": f"https://www.youtube.com/watch?v={vid['key']}",
                            "source": "tmdb_trailer",
                            "direct_mp4": False,
                        }
                    )
    except Exception:
        pass
    return out[:limit]


def search_pexels_videos(query: str, limit: int = 3) -> list[dict]:
    """Fetch royalty-free HD stock video URLs from Pexels Video API (for metaphors/atmosphere)."""
    key = os.environ.get("PEXELS_API_KEY", "").strip()
    if not key:
        return []
    out: list[dict] = []
    try:
        data = _http_json(
            "https://api.pexels.com/videos/search",
            {"query": query[:60], "per_page": limit},
            headers={"Authorization": key},
        )
        for v in data.get("videos") or []:
            dur = float(v.get("duration") or 0)
            vfiles = sorted(
                [vf for vf in (v.get("video_files") or []) if vf.get("file_type") == "video/mp4" and int(vf.get("width") or 0) >= 720],
                key=lambda x: abs(int(x.get("width") or 1280) - 1280),
            )
            if vfiles:
                out.append(
                    {
                        "title": f"Pexels Stock: {query[:50]}",
                        "url": vfiles[0]["link"],
                        "duration": dur,
                        "source": "pexels_video",
                        "direct_mp4": True,
                    }
                )
    except Exception:
        pass
    return out[:limit]


def search_youtube_api(query: str, limit: int = 4) -> list[dict]:
    """Use official YouTube Data API v3 search instead of anonymous scraping when YOUTUBE_API_KEY is set."""
    key = os.environ.get("YOUTUBE_API_KEY", "").strip()
    if not key:
        return []
    out: list[dict] = []
    try:
        data = _http_json(
            "https://www.googleapis.com/youtube/v3/search",
            {
                "part": "snippet",
                "type": "video",
                "maxResults": limit,
                "q": query[:80],
                "videoEmbeddable": "true",
                "key": key,
            },
        )
        for item in data.get("items") or []:
            vid = (item.get("id") or {}).get("videoId")
            title = ((item.get("snippet") or {}).get("title")) or query
            if vid and not _SPAM_TITLE_RE.search(title):
                out.append(
                    {
                        "title": title[:80],
                        "url": f"https://www.youtube.com/watch?v={vid}",
                        "source": "youtube_api",
                        "direct_mp4": False,
                    }
                )
    except Exception:
        pass
    return out[:limit]


def gather_photo_candidates(query: str, limit: int = 12) -> list[dict]:
    cands: list[dict] = []
    article_index = os.environ.get("CINECORE_ARTICLE_INDEX")
    if article_index:
        entries = json.loads(Path(article_index).read_text(encoding="utf-8-sig")).get("images", [])
        tokens = set(words(query.casefold()))
        scores = [(len(tokens.intersection(words(c.get("context_text", "").casefold()))), c) for c in entries]
        cands.extend(c for score, c in sorted(scores, key=lambda item: -item[0]) if score)
    cands.extend(search_tmdb_images(query, limit=4))
    cands.extend(search_wikimedia_photos(query, limit=4))
    cands.extend(search_wikipedia_photos(query, limit=4))
    cands.extend(search_openverse_photos(query, limit=4))
    cands.extend(search_pexels_photos(query, limit=3))
    seen = set()
    unique: list[dict] = []
    for c in cands:
        u = c["hd_url"]
        if u not in seen and not _is_watermarked_url(u):
            seen.add(u)
            unique.append(c)
        if len(unique) >= limit:
            break
    return unique


# ------------------------------------------------------------------ SigLIP2 Pre-Filter on Small Thumbs
def quality_gate(path, cand, query=None):
    query = query or {}
    if _is_watermarked_url(cand.get("hd_url", "")):
        return False
    with Image.open(path) as im:
        w, h = im.size
        if min(w, h) < 720 or max(w, h) > 3*min(w, h) or w*h > 42_000_000:
            return False
        if query.get("kind") == "photo_article" or cand.get("source") == "article":
            if shutil.which("tesseract"):
                import pytesseract
                preview = im.copy()
                preview.thumbnail((1024, 1024))
                ocr = pytesseract.image_to_string(preview, timeout=5)[:1000]
                if re.search(r"getty\s*images|shutterstock|alamy|istockphoto", ocr, re.I):
                    return False
                cand["context_text"] = (cand.get("context_text", "")+" "+ocr).strip()
            elif os.environ.get("CINECORE_REQUIRE_OCR") == "1":
                return False
    entity = query.get("entity")
    if query.get("kind") == "photo_celeb" and entity:
        if __package__:
            from .face_verify import verify
        else:
            from face_verify import verify
        return verify(path, entity, query.get("era") or "")
    return True


class SigLIPPreFilter:
    def __init__(self, model_id: str = "google/siglip2-so400m-patch14-384") -> None:
        import torch
        from transformers import AutoModel, AutoProcessor
        self.device = "cuda" if torch.cuda.is_available() else "cpu"
        self.processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
        dtype = torch.float16 if self.device == "cuda" else torch.float32
        self.model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(self.device).eval()

    def rank_candidates(self, cue_text: str, candidates: list[dict], existing_phashes: list[str], top_k: int = 2, query: dict | None = None) -> list[tuple[float, dict, str]]:
        if not candidates or top_k <= 0:
            return []
        with tempfile.TemporaryDirectory(prefix="cc_prefilter_") as tmpd:
            tmp_path = Path(tmpd)
            valid: list[tuple[dict, Image.Image, str]] = []
            for i, cand in enumerate(candidates):
                tp = tmp_path / f"th_{i:02d}.jpg"
                try:
                    if _is_watermarked_url(cand.get("hd_url", "")):
                        continue
                    _download_file(cand["thumb_url"], tp, timeout=12.0)
                    ph = _compute_phash_file(tp)
                    if not ph:
                        continue
                    if any(_phash_hamming(ph, eph) <= 8 for eph in existing_phashes):
                        continue
                    with Image.open(tp) as im:
                        valid.append((cand, im.convert("RGB"), ph))
                except Exception:
                    continue

            if not valid:
                return []

            sims = self.score_pil_images(cue_text, [x[1] for x in valid])
            ranked = sorted(zip(sims, [x[0] for x in valid], [x[2] for x in valid]), key=lambda r: -r[0])
            chosen: list[tuple[float, dict, str]] = []
            for sc, cand, ph in ranked:
                if not math.isfinite(sc) or sc < .085:
                    continue
                if any(_phash_hamming(ph, cp) <= 8 for _, _, cp in chosen):
                    continue
                full = tmp_path / "candidate.img"
                try:
                    _download_file(cand["hd_url"], full, timeout=18)
                    if not quality_gate(full, cand, query):
                        continue
                    cand["_verified_bytes"] = full.read_bytes()
                except (OSError, RuntimeError, ValueError, ImportError) as exc:
                    print(f"Candidate not verified: {exc}", file=sys.stderr)
                    continue
                chosen.append((float(sc), cand, ph))
                existing_phashes.append(ph)
                if len(chosen) >= top_k:
                    break
            return chosen

    def score_pil_images(self, cue_text: str, images: list[Image.Image]) -> list[float]:
        if not images:
            return []
        import torch
        import torch.nn.functional as F
        with torch.no_grad():
            t_inp = self.processor(text=[cue_text[:280]], padding="max_length", truncation=True, return_tensors="pt").to(self.device)
            t_feat = self.model.get_text_features(**t_inp)
            if hasattr(t_feat, "pooler_output"):
                t_feat = t_feat.pooler_output
            t_feat = F.normalize(t_feat.float(), p=2, dim=-1)

            i_inp = self.processor(images=images, return_tensors="pt").to(self.device)
            i_feat = self.model.get_image_features(**i_inp)
            if hasattr(i_feat, "pooler_output"):
                i_feat = i_feat.pooler_output
            i_feat = F.normalize(i_feat.float(), p=2, dim=-1)

            sims = (i_feat @ t_feat.T).squeeze(-1).cpu().tolist()
            if isinstance(sims, float):
                return [float(sims)]
            return [float(x) for x in sims]


# ------------------------------------------------------------------ Global Shared Media Cache
class GlobalMediaCache:
    def __init__(self, cache_dir: Path = GLOBAL_CACHE_DIR) -> None:
        self.root = cache_dir
        self.clips_dir = cache_dir / "clips"
        self.index_path = cache_dir / "index.json"
        self.root.mkdir(parents=True, exist_ok=True)
        self.clips_dir.mkdir(parents=True, exist_ok=True)
        self._index = self._load()

    def _load(self) -> dict:
        if self.index_path.is_file():
            try:
                return json.loads(self.index_path.read_text(encoding="utf-8"))
            except Exception:
                pass
        return {}

    def _save(self) -> None:
        self.index_path.write_text(json.dumps(self._index, indent=2, ensure_ascii=False), encoding="utf-8")

    @staticmethod
    def key_for(url: str, slice_sec: int) -> str:
        return hashlib.sha1(f"{url}|{slice_sec}".encode("utf-8", errors="ignore")).hexdigest()

    def lookup(self, url: str, slice_sec: int) -> dict | None:
        rec = self._index.get(self.key_for(url, slice_sec))
        if rec and rec.get("path") and Path(rec["path"]).is_file() and Path(rec["path"]).stat().st_size > 80_000:
            return rec
        return None

    def put(self, url: str, slice_sec: int, cached_file: Path, meta: dict) -> None:
        self._index[self.key_for(url, slice_sec)] = {"path": str(cached_file.resolve()), **meta}
        self._save()


# ------------------------------------------------------------------ Archive.org & yt-dlp Video / BGM Hunters
def search_archive_org(query: str, mediatype: str = "movies", limit: int = 5) -> list[dict]:
    try:
        q_str = f"({query}) AND mediatype:{mediatype}"
        data = _http_json(
            "https://archive.org/advancedsearch.php",
            {
                "q": q_str,
                "fl[]": ["identifier", "title", "downloads", "licenseurl"],
                "sort[]": "downloads desc",
                "rows": limit * 2,
                "output": "json",
            },
            timeout=15.0,
        )
    except Exception:
        return []
    docs = (data.get("response") or {}).get("docs") or []
    out: list[dict] = []
    for d in docs:
        ident = d.get("identifier")
        if not ident:
            continue
        title = str(d.get("title") or ident)
        try:
            meta = _http_json(f"https://archive.org/metadata/{ident}/files", timeout=12.0)
            files = meta.get("result") or []
        except Exception:
            continue
        target_exts = (".mp4", ".ogv", ".webm") if mediatype == "movies" else (".mp3", ".ogg", ".wav")
        picked = None
        for f in files:
            nm = str(f.get("name") or "")
            sz = int(f.get("size") or 0)
            if nm.lower().endswith(target_exts) and 200_000 < sz < 1_500_000_000:
                picked = nm
                break
        if picked:
            out.append(
                {
                    "id": _safe_id("ia", ident),
                    "title": title[:80],
                    "url": f"https://archive.org/download/{ident}/{urllib.parse.quote(picked)}",
                    "ext": Path(picked).suffix.lower() or (".mp4" if mediatype == "movies" else ".mp3"),
                }
            )
        if len(out) >= limit:
            break
    return out


def inspect_stream_and_clip_best(
    stream_url: str, duration_s: float, cue_text: str,
    prefilter: SigLIPPreFilter | None, dest_mp4: Path, slice_sec: int = 12,
    min_siglip: float = 0.085, window=None, *, transcript_only=False,
    min_short_side: int = 540,
) -> dict | None:
    """Use indexed media ranges for caption hits, with a bounded, no-model option.

    No score means unverified. The strict transcript-only path cannot fall back to a
    whole-file transfer or a generic introductory clip.
    """
    if transcript_only and (not window or not 10 <= slice_sec <= 15):
        return None
    if window and duration_s > 30:
        if __package__:
            from .media_range import fetch_window
        else:
            from media_range import fetch_window
        low, high = window[:2]
        if prefilter is None:
            low, length = section(duration_s, (low+high)/2, slice_sec, window)
            high = low + length
        try:
            with tempfile.TemporaryDirectory(prefix="cinecore-clip-") as tmp:
                path = Path(tmp) / "window.mp4"
                info = fetch_window(stream_url, low, high, path)
                clipped = _clip_selected_window(str(path), duration_s, cue_text, prefilter, dest_mp4,
                                                slice_sec, min_siglip, window,
                                                base_s=info["base_s"], min_short_side=min_short_side)
                if clipped:
                    return {**clipped, **info, "visual_verified": clipped["sampled_frames"]>0}
                return None
        except (ValueError, OSError, subprocess.SubprocessError):
            if transcript_only:
                return None
    if transcript_only:
        return None
    return _clip_selected_window(stream_url, duration_s, cue_text, prefilter, dest_mp4,
                                 slice_sec, min_siglip, window, min_short_side=min_short_side)


def _clip_selected_window(
    stream_url: str,
    duration_s: float,
    cue_text: str,
    prefilter: SigLIPPreFilter | None,
    dest_mp4: Path,
    slice_sec: int = 12,
    min_siglip: float = 0.085,
    window=None,
    *, base_s=None, min_short_side: int = 540,
) -> dict | None:
    """Seek inside a subtitle-selected window or sample the full time range sparsely.
    Samples up to 8 lightweight JPEG keyframes in RAM via ffmpeg pipe, scores with SigLIP2,
    and requests a bounded slice (`slice_sec`) around the highest-scoring moment.
    """
    best_ts = 0.0
    best_siglip = 0.0
    sampled_frames = 0

    def source_args(t):
        if base_s is not None:
            # DASH fragments carry the original timestamps. Decode starting from the
            # first selected keyframe and trim only its local presentation offset.
            return ["-protocol_whitelist", "file,pipe", "-i", stream_url,
                    "-ss", f"{max(0.0, t-base_s):.6f}"]
        return ["-user_agent", USER_AGENT, "-rw_timeout", "8000000",
                "-ss", f"{t:.3f}", "-i", stream_url]

    if duration_s > 0 and prefilter is not None and cue_text.strip():
        n_pts = min(8, max(4, int(duration_s // 15)))
        lo, hi = window[:2] if window else (duration_s*.08, duration_s*.88)
        hi = max(lo, hi-.1)
        timestamps = [lo + (hi - lo) * (i / max(1, n_pts - 1)) for i in range(n_pts)]
        imgs: list[Image.Image] = []
        valid_ts: list[float] = []

        for t_s in timestamps:
            cmd = [
                "ffmpeg", "-hide_banner", "-loglevel", "error",
                *source_args(t_s),
                "-frames:v", "1", "-vf", "scale=384:-1",
                "-f", "image2pipe", "-vcodec", "mjpeg", "pipe:1",
            ]
            try:
                res = subprocess.run(cmd, capture_output=True, timeout=9)
                if res.returncode == 0 and len(res.stdout) > 512:
                    im = Image.open(io.BytesIO(res.stdout)).convert("RGB")
                    imgs.append(im)
                    valid_ts.append(t_s)
            except Exception:
                continue

        sampled_frames = len(imgs)
        if imgs:
            scores = prefilter.score_pil_images(cue_text, imgs)
            best_idx = max(range(len(scores)), key=lambda idx: scores[idx])
            best_ts = float(valid_ts[best_idx])
            best_siglip = float(scores[best_idx])
            if not math.isfinite(best_siglip) or best_siglip < min_siglip:
                return None

    if min_siglip >= 0 and not sampled_frames:
        return None
    if not sampled_frames:
        best_ts = (window[0]+window[1])/2 if window else min(duration_s*.1,12.)
    clip_start, clip_dur = section(duration_s, best_ts, slice_sec, window)
    if clip_dur <= 0:
        return None

    dest_mp4.parent.mkdir(parents=True, exist_ok=True)
    part = dest_mp4.with_suffix(".tmp.mp4")
    cmd_cut = [
        "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
        *source_args(clip_start), "-t", f"{clip_dur:.3f}",
        "-c:v", "libx264", "-preset", "veryfast", "-crf", "22",
        "-c:a", "aac", "-movflags", "+faststart",
        str(part),
    ]
    try:
        res = subprocess.run(cmd_cut, timeout=60, capture_output=True)
        if res.returncode == 0 and part.is_file() and part.stat().st_size > 4096:
            raw = subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries",
                                           "stream=width,height,duration","-of","json",str(part)],timeout=10)
            video = json.loads(raw)["streams"][0]
            actual = float(video["duration"])
            width = int(video.get("width") or 0)
            height = int(video.get("height") or 0)
            if min_short_side > 0 and min(width, height) < min_short_side:
                raise ValueError(f"source resolution below {min_short_side}px short side")
            if not math.isfinite(actual) or abs(actual - clip_dur) > 0.15:
                raise ValueError("Incomplete section")
            part.replace(dest_mp4)
            return {
                "sampled_frames": sampled_frames,
                "window": window,
                "best_ts": round(best_ts, 2),
                "best_siglip": round(best_siglip, 4),
                "clip_start": round(clip_start, 2),
                "clip_dur": round(clip_dur, 2),
                "actual_s": round(actual, 4),
                "resolution": [width, height],
                "cache_hit": False,
            }
    except Exception:
        pass
    part.unlink(missing_ok=True)
    return None


def _probe_remote_duration_s(stream_url: str) -> float:
    try:
        out = subprocess.check_output(
            ["ffprobe", "-v", "error", "-user_agent", USER_AGENT, "-rw_timeout", "8000000", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1", stream_url],
            text=True,
            timeout=10,
        ).strip()
        return float(out)
    except Exception:
        return 0.0


def _resolve_ytdlp_stream(
    url: str,
    cookies_file: Path | None = None,
    cookies_browser: str | None = None,
    cue_text: str = "",
) -> tuple[str | None, float, str, tuple | None]:
    import yt_dlp

    opts: dict = {
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "socket_timeout": 10,
        "retries": 1,
        # Prefer clean HD streams. The clip gate below rejects genuinely small
        # sources instead of silently upscaling them into a professional cut.
        "format": "best[height<=1080][width>=960][ext=mp4]/bestvideo[height<=1080][width>=960][vcodec^=avc1][ext=mp4]/bestvideo[height<=1080][width>=960][ext=mp4]/best/bestvideo",
    }
    if cookies_browser and cookies_browser.lower() in ("chrome", "edge", "firefox"):
        opts["cookiesfrombrowser"] = (cookies_browser.lower(),)
    elif cookies_file and cookies_file.is_file() and "youtube.com" in url:
        opts["cookiefile"] = str(cookies_file)

    try:
        with yt_dlp.YoutubeDL(opts) as ydl:
            meta = ydl.extract_info(url, download=False)
        if not meta:
            return None, 0.0, "", None
        duration = float(meta.get("duration") or 0)
        window = transcript_window(meta, cue_text, duration)
        return meta.get("url"), duration, str(meta.get("title") or ""), window
    except Exception:
        return None, 0.0, "", None


def _snipe_url_to_dest(
    url: str,
    title: str,
    cue_text: str,
    dest_mp4: Path,
    prefilter: SigLIPPreFilter | None,
    cache: GlobalMediaCache,
    slice_sec: int = 12,
    cookies_file: Path | None = None,
    cookies_browser: str | None = None,
    direct_mp4: bool = False,
    min_siglip: float = 0.085,
    transcript_only: bool = False,
) -> tuple[Path, dict] | None:
    cache_key = json.dumps([url, cue_text.strip().casefold(), min_siglip, 540, "transcript-v2", transcript_only])
    hit = cache.lookup(cache_key, slice_sec)
    if hit:
        resolution = hit.get("resolution") or []
        if len(resolution) < 2 or min(int(resolution[0]), int(resolution[1])) < 540:
            hit = None
    if hit:
        dest_mp4.parent.mkdir(parents=True, exist_ok=True)
        if Path(hit["path"]).resolve() != dest_mp4.resolve():
            shutil.copy2(hit["path"], dest_mp4)
        return dest_mp4, {**hit, "cache_hit": True}

    window = None
    if direct_mp4:
        stream_url = url
        dur_s = _probe_remote_duration_s(url)
    else:
        stream_url, dur_s, y_title, window = _resolve_ytdlp_stream(url, cookies_file=cookies_file, cookies_browser=cookies_browser, cue_text=cue_text)
        if y_title and not title:
            title = y_title

    if not stream_url:
        return None

    fid = _safe_id("cache", f"{cache_key}_{slice_sec}")
    cached_mp4 = cache.clips_dir / f"{fid}.mp4"
    telem = inspect_stream_and_clip_best(
        stream_url=stream_url,
        duration_s=dur_s,
        cue_text=cue_text,
        prefilter=prefilter,
        dest_mp4=cached_mp4,
        slice_sec=slice_sec,
        min_siglip=min_siglip, window=window, transcript_only=transcript_only, min_short_side=540,
    )
    if not telem:
        return None

    telem["title"] = title[:80]
    cache.put(cache_key, slice_sec, cached_mp4, telem)
    dest_mp4.parent.mkdir(parents=True, exist_ok=True)
    if cached_mp4.resolve() != dest_mp4.resolve():
        shutil.copy2(cached_mp4, dest_mp4)
    return dest_mp4, telem


def hunt_ytdlp_clip(
    query: str,
    dest_dir: Path,
    cookies_file: Path | None = None,
    used_urls: set[str] | None = None,
    cue_text: str = "",
    prefilter: SigLIPPreFilter | None = None,
    cookies_browser: str | None = None,
    slice_sec: int = 14,
    max_clips: int = 1,
) -> list[dict]:
    """Federated SOTA Video Hunter:
    1. Discovery via TMDB Trailers -> YouTube Data API v3 -> yt-dlp search -> Pexels Video -> Archive.org
    2. Zero-Download Stream Inspection in RAM + Precision 14s Clipping + Global Shared Cache.
    """
    import yt_dlp

    used_urls = used_urls if used_urls is not None else set()
    dest_dir.mkdir(parents=True, exist_ok=True)
    cache = GlobalMediaCache()
    browser = cookies_browser or os.environ.get("CINECORE_COOKIES_BROWSER", "").strip() or None

    candidates: list[dict] = []
    # Keep a real comparison pool.  The old implementation searched broadly
    # but returned after the first successful download, which made a query
    # with twelve candidates produce one usable source.
    candidates.extend(search_tmdb_trailers(query, limit=max(2, max_clips)))
    candidates.extend(search_youtube_api(query, limit=max(4, max_clips)))

    # yt-dlp keyword fallback search (removed unsupported dmsearch3:)
    ydl_opts: dict = {
        "quiet": True,
        "no_warnings": True,
        "extract_flat": True,
        "skip_download": True,
        "ignoreerrors": True,
        "socket_timeout": 10,
        "retries": 1,
    }
    if browser and browser.lower() in ("chrome", "edge", "firefox"):
        ydl_opts["cookiesfrombrowser"] = (browser.lower(),)
    elif cookies_file and cookies_file.is_file():
        ydl_opts["cookiefile"] = str(cookies_file)
    try:
        with yt_dlp.YoutubeDL(ydl_opts) as ydl:
            info = ydl.extract_info(f"ytsearch{max(5, max_clips)}:{query}", download=False)
        for ent in (info or {}).get("entries") or []:
            if not ent:
                continue
            url = ent.get("webpage_url") or ent.get("url")
            if url and not str(url).startswith("http") and ent.get("id"):
                url = f"https://www.youtube.com/watch?v={ent['id']}"
            title = str(ent.get("title") or "")
            dur = float(ent.get("duration") or 0)
            if url and not _SPAM_TITLE_RE.search(title) and not (dur and (dur < 10 or dur > 14400)):
                candidates.append({"title": title, "url": url, "duration": dur, "source": "yt_search", "direct_mp4": False})
    except Exception:
        pass

    candidates.extend(search_pexels_videos(query, limit=max(3, max_clips // 2)))
    for ia in search_archive_org(query, mediatype="movies", limit=max(3, max_clips // 2)):
        candidates.append({"title": ia["title"], "url": ia["url"], "source": "archive_org", "direct_mp4": True})

    effective_cue = cue_text or query
    found: list[dict] = []
    seen_urls: set[str] = set(used_urls)
    candidate_pool_size = len({c.get("url") for c in candidates if c.get("url")})
    for c in candidates:
        url = c["url"]
        if not url or url in seen_urls or _SPAM_TITLE_RE.search(c.get("title", "")):
            continue
        seen_urls.add(url)
        fid = _safe_id("vid", url + "|" + effective_cue)
        mp4 = dest_dir / f"{fid}.mp4"
        sniped = _snipe_url_to_dest(
            url=url,
            title=c.get("title", query),
            cue_text=effective_cue,
            dest_mp4=mp4,
            prefilter=prefilter,
            cache=cache,
            slice_sec=slice_sec,
            cookies_file=cookies_file,
            cookies_browser=browser,
            direct_mp4=bool(c.get("direct_mp4", False)),
            min_siglip=0.085,
        )
        if sniped:
            _, telem = sniped
            telem = {**telem, "candidate_pool_size": candidate_pool_size}
            used_urls.add(url)
            video_tags = words(f"{query} {c.get('title','')}".casefold())[:8]
            found.append({
                "id": fid,
                "title": (telem.get("title") or c.get("title") or query)[:80],
                "path": str(mp4.resolve()),
                "phase": "then",
                "tags": video_tags,
                "stream_telemetry": telem,
            })
            if len(found) >= max(1, max_clips):
                break
    return found


# ------------------------------------------------------------------ Query Builder & Modes
def _build_clean_query(topic: str, cue: str, narration: str, is_photo: bool,
                       search_queries=(), era="", entity="") -> str:
    return clean_query(topic, cue, narration, is_photo, search_queries, era, entity)


def _load_manifest(path: Path, topic: str) -> dict:
    if path.is_file():
        return json.loads(path.read_text(encoding="utf-8-sig"))
    return {"topic": topic, "sources": []}


def _save_manifest(path: Path, mf: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(mf, indent=2), encoding="utf-8")


def mode_hunt_gaps(
    solved_path: Path,
    manifest_path: Path,
    media_dir: Path,
    siglip_threshold: float,
    max_beats: int,
    cookies_file: Path | None,
    no_video: bool,
    cookies_browser: str | None = None,
) -> dict:
    solved = json.loads(solved_path.read_text(encoding="utf-8-sig"))
    mf = _load_manifest(manifest_path, solved.get("project_name", "CineCore"))
    topic = mf.get("topic", solved.get("video_title", "film documentary"))

    existing_paths = {str(Path(s["path"]).resolve()) for s in mf.get("sources", []) if Path(s["path"]).exists()}
    existing_ids = {s["id"] for s in mf.get("sources", [])}
    existing_phashes: list[str] = []
    for s in mf.get("sources", []):
        p = Path(s["path"])
        if p.suffix.lower() in IMAGE_EXT and p.is_file():
            ph = _compute_phash_file(p)
            if ph:
                existing_phashes.append(ph)

    weak_nodes: list[tuple[float, dict]] = []
    for sn in solved.get("nodes", []):
        if auto_search_needed(sn, siglip_threshold):
            score = chosen_similarity(sn)
            weak_nodes.append((-1.0 if score is None else score, sn["node"]))

    weak_nodes.sort(key=lambda x: x[0])
    weak_nodes = weak_nodes[:max_beats]
    if not weak_nodes:
        return {"weak_found": 0, "added_sources": [], "message": "All beats already exceed threshold."}

    prefilter = SigLIPPreFilter()
    photos_dir = media_dir / "photos"
    videos_dir = media_dir / "videos"
    used_yt_urls: set[str] = set()
    added: list[dict] = []

    for _, node in weak_nodes:
        cue = visual_request(node)
        is_photo = node.get("media_mode") == "photo"
        era = node.get("required_phase") or ""
        queries = node.get("search_queries", [])
        q = _build_clean_query(topic, cue, node.get("narration", ""), False, queries, era)

        # Video-first gap refill. A still is attempted only after the moving-source
        # hunt returned no usable clip for this beat.
        clips = []
        if not no_video and not is_photo:
            clips = hunt_ytdlp_clip(
                q,
                videos_dir,
                cookies_file=cookies_file,
                used_urls=used_yt_urls,
                cue_text=q,
                prefilter=prefilter,
                cookies_browser=cookies_browser,
                max_clips=6,
            )
            for cl in clips:
                telem = cl.pop("stream_telemetry", {})
                if cl["id"] not in existing_ids and cl["path"] not in existing_paths:
                    if node.get("required_scope") and node["required_scope"] not in cl["tags"]:
                        cl["tags"].insert(0, node["required_scope"])
                    if node.get("required_phase"):
                        cl["phase"] = node["required_phase"]
                    mf["sources"].append(cl)
                    existing_paths.add(cl["path"])
                    existing_ids.add(cl["id"])
                    added.append({"node_id": node["id"], "channel": "stream_sniper", "telemetry": telem, **cl})


        # Never fill an action/film requirement or a successful video search with a still.
        if (clips or node.get("media_mode") in ("film", "interview")
                or node.get("tier") == "quote" or (node.get("direction") or {}).get("sync")):
            continue
        fallback_reason = "explicit_photo_beat" if is_photo else ("video_disabled" if no_video else "video_hunt_empty")
        photo_query = select_query(queries, True, era)
        photo_q = _build_clean_query(topic, cue, node.get("narration", ""), True, queries, era)
        raw_cands = gather_photo_candidates(photo_q, limit=10)
        picks = prefilter.rank_candidates(photo_q, raw_cands, existing_phashes, top_k=1, query=photo_query)
        for sc, cand, _ in picks:
            ext = ".png" if cand["hd_url"].lower().endswith(".png") else ".jpg"
            sid = _safe_id("hunt_ph", cand["hd_url"])
            if sid in existing_ids:
                continue
            dest = (photos_dir / f"{sid}{ext}").resolve()
            try:
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(cand.pop("_verified_bytes"))
                if str(dest) in existing_paths:
                    continue
                tags = [w for w in words(photo_q.casefold())][:8]
                tags.append("photo_fallback" if not is_photo else "photo_requested")
                if node.get("required_scope") and node["required_scope"] not in tags:
                    tags.insert(0, node["required_scope"])
                entry = {
                    "id": sid,
                    "title": cand["title"][:80],
                    "context_text": cand.get("context_text", ""),
                    "source_url": cand["hd_url"],
                    "page_url": cand.get("page_url", ""),
                    "path": str(dest),
                    "phase": era or photo_query.get("era") or ("now" if is_photo else "then"),
                    "tags": tags,
                }
                mf["sources"].append(entry)
                existing_paths.add(str(dest))
                existing_ids.add(sid)
                added.append({"node_id": node["id"], "channel": cand["source"], "pre_siglip": round(sc, 3), "fallback_reason": fallback_reason, **entry})
            except Exception:
                continue
    _save_manifest(manifest_path, mf)
    return {"weak_found": len(weak_nodes), "added_sources": added}


def mode_hunt_topic(
    topic: str,
    manifest_path: Path,
    media_dir: Path,
    local_dir: Path | None,
    photos_limit: int,
    videos_limit: int,
    cookies_file: Path | None,
    no_video: bool,
    cookies_browser: str | None = None,
) -> dict:
    mf = _load_manifest(manifest_path, topic)
    existing_paths = {str(Path(s["path"]).resolve()) for s in mf.get("sources", []) if Path(s["path"]).exists()}
    existing_ids = {s["id"] for s in mf.get("sources", [])}
    added: list[dict] = []

    if local_dir:
        for ent in scan_local_dir(local_dir):
            if ent["path"] not in existing_paths and ent["id"] not in existing_ids:
                mf["sources"].append(ent)
                existing_paths.add(ent["path"])
                existing_ids.add(ent["id"])
                added.append({"channel": "local", **ent})

    prefilter = SigLIPPreFilter() if (photos_limit > 0 or (not no_video and videos_limit > 0)) else None

    video_count = 0
    if not no_video and videos_limit > 0:
        used = {entry.get("source_url", "") for entry in mf["sources"]}
        angles = ("", "archival footage", "on location", "newsreel", "documentary footage",
                  "interview", "behind the scenes", "original footage")
        for q_suffix in angles[:videos_limit]:
            remaining = max(1, videos_limit - video_count)
            clips = hunt_ytdlp_clip(
                f"{topic} {q_suffix}".strip(),
                media_dir / "videos",
                cookies_file=cookies_file,
                used_urls=used,
                cue_text=topic,
                prefilter=prefilter,
                cookies_browser=cookies_browser,
                max_clips=remaining,
            )
            for cl in clips:
                if video_count >= videos_limit:
                    break
                telem = cl.pop("stream_telemetry", {})
                if cl["id"] not in existing_ids and cl["path"] not in existing_paths:
                    video_count += 1
                    mf["sources"].append(cl)
                    existing_paths.add(cl["path"])
                    existing_ids.add(cl["id"])
                    added.append({"channel": "stream_sniper", "telemetry": telem, **cl})
            if video_count >= videos_limit:
                break

    has_video = any(Path(entry["path"]).suffix.lower() in VIDEO_EXT and Path(entry["path"]).is_file()
                    for entry in mf["sources"])
    if photos_limit > 0 and prefilter is not None and (no_video or videos_limit == 0 or not (video_count or has_video)):
        cands = gather_photo_candidates(topic, limit=photos_limit * 2)
        picks = prefilter.rank_candidates(topic, cands, [], top_k=photos_limit)
        for sc, cand, _ in picks:
            sid = _safe_id("hunt_ph", cand["hd_url"])
            if sid in existing_ids:
                continue
            ext = ".png" if cand["hd_url"].lower().endswith(".png") else ".jpg"
            dest = (media_dir / "photos" / f"{sid}{ext}").resolve()
            try:
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(cand.pop("_verified_bytes"))
                entry = {
                    "id": sid,
                    "title": cand["title"][:80],
                    "context_text": cand.get("context_text", ""),
                    "source_url": cand["hd_url"],
                    "page_url": cand.get("page_url", ""),
                    "path": str(dest),
                    "phase": "now",
                    "tags": words(topic.casefold())[:8] + ["photo_fallback"],
                }
                mf["sources"].append(entry)
                existing_paths.add(str(dest))
                existing_ids.add(sid)
                added.append({"channel": cand["source"], "pre_siglip": round(sc, 3), **entry})
            except Exception:
                continue

    _save_manifest(manifest_path, mf)
    return {"added_sources": added}


def mode_ingest_urls(
    urls_raw: str,
    cue_text: str,
    scope: str,
    phase: str,
    manifest_path: Path,
    media_dir: Path,
    slice_sec: int,
    cookies_file: Path | None,
    cookies_browser: str | None,
    transcript_only: bool = False,
) -> dict:
    """Paste-Any-URLs SOTA Sniper: supports direct MP4/image URLs + 1000+ yt-dlp public sites.
    Inspects streams in RAM, clips ONLY the best-matching `slice_sec` window, caches globally,
    and appends clean SourceEntry records to `manifest_path`.
    """
    urls = [u.strip() for u in re.split(r"[\s,;]+", urls_raw or "") if u.strip().startswith("http")]
    if not urls:
        return {"added_sources": [], "error": "No valid http(s) URLs supplied."}

    mf = _load_manifest(manifest_path, cue_text or "CineCore Custom URLs")
    existing_paths = {str(Path(s["path"]).resolve()) for s in mf.get("sources", []) if Path(s["path"]).exists()}
    existing_ids = {s["id"] for s in mf.get("sources", [])}
    cache = GlobalMediaCache()
    if transcript_only and (not cue_text.strip() or not 10 <= slice_sec <= 15):
        raise ValueError("--transcript-only needs a cue and a 10–15 second slice")
    prefilter = SigLIPPreFilter() if cue_text.strip() and not transcript_only else None
    browser = cookies_browser or os.environ.get("CINECORE_COOKIES_BROWSER", "").strip() or None

    base_tags = []
    if scope.strip():
        base_tags.append(scope.strip())
    if phase.strip():
        base_tags.append(phase.strip())
    for w in words(cue_text.casefold()):
        if w not in base_tags:
            base_tags.append(w)

    added: list[dict] = []
    for url in urls:
        clean_path = url.split("?", 1)[0].lower()
        is_image = clean_path.endswith((".jpg", ".jpeg", ".png", ".webp"))
        if is_image and transcript_only:
            continue
        if is_image:
            sid = _safe_id("url_ph", url)
            if sid in existing_ids:
                continue
            ext = Path(clean_path).suffix or ".jpg"
            dest = (media_dir / "photos" / f"{sid}{ext}").resolve()
            try:
                _download_file(url, dest)
                entry = {
                    "id": sid,
                    "title": (cue_text or Path(clean_path).stem)[:80],
                    "path": str(dest),
                    "phase": phase or "now",
                    "tags": base_tags[:8],
                }
                mf["sources"].append(entry)
                existing_ids.add(sid)
                existing_paths.add(str(dest))
                added.append({"channel": "direct_image", **entry})
            except Exception:
                continue
            continue

        is_direct_vid = clean_path.endswith((".mp4", ".mov", ".webm", ".mkv", ".m3u8"))
        fid = _safe_id("url_vid", f"{url}_{slice_sec}_{cue_text}")
        mp4 = (media_dir / "videos" / f"{fid}.mp4").resolve()
        sniped = _snipe_url_to_dest(
            url=url,
            title=cue_text[:80] or fid,
            cue_text=cue_text,
            dest_mp4=mp4,
            prefilter=prefilter,
            cache=cache,
            slice_sec=slice_sec,
            cookies_file=cookies_file,
            cookies_browser=browser,
            direct_mp4=is_direct_vid,
            min_siglip=-1.0 if prefilter is None else 0.085,
            transcript_only=transcript_only,
        )
        if sniped:
            out_p, telem = sniped
            if fid not in existing_ids and str(out_p) not in existing_paths:
                entry = {
                    "id": fid,
                    "title": (telem.get("title") or cue_text or fid)[:80],
                    "path": str(out_p),
                    "phase": phase or "now",
                    "tags": base_tags[:8],
                }
                mf["sources"].append(entry)
                existing_ids.add(fid)
                existing_paths.add(str(out_p))
                added.append({"channel": "url_stream_sniper", "telemetry": telem, **entry})

    _save_manifest(manifest_path, mf)
    return {"urls_requested": len(urls), "added_sources": added}


def mode_hunt_bgm(mood: str, out_dir: Path, index_path=None, climax_ms=None) -> dict:
    if __package__:
        from .music_index import select
    else:
        from music_index import select
    index_path = index_path or os.environ.get("CINECORE_MUSIC_INDEX") or "music_vault/music_vault.json"
    result = {"mood": mood, "tracks": select(index_path, mood, climax_ms)}
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "selection.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    return result


def main() -> None:
    _load_dotenv_keys()
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["hunt-gaps", "hunt-topic", "hunt-bgm", "ingest-urls"], required=True)
    ap.add_argument("--solved", default="")
    ap.add_argument("--manifest", default="")
    ap.add_argument("--media-dir", default="hunted_media")
    ap.add_argument("--local-dir", default="")
    ap.add_argument("--topic", default="")
    ap.add_argument("--mood", default="nostalgic")
    ap.add_argument("--out-dir", default="bgm_vault")
    ap.add_argument("--siglip-threshold", type=float, default=0.085)
    ap.add_argument("--max-beats", type=int, default=6)
    # Keep stills a fallback. A source hunt that silently returns mostly
    # photos is harder for an agent to diagnose than an explicit gap.
    ap.add_argument("--photos", type=int, default=1)
    ap.add_argument("--videos", type=int, default=8)
    ap.add_argument("--urls", default="")
    ap.add_argument("--cue", default="")
    ap.add_argument("--scope", default="")
    ap.add_argument("--phase", default="now")
    ap.add_argument("--transcript-only",action="store_true")
    ap.add_argument("--slice-sec", type=int, default=12)
    ap.add_argument("--cookies", default="")
    ap.add_argument("--cookies-from-browser", default="")
    ap.add_argument("--no-video", action="store_true")
    ap.add_argument("--music-index", type=Path)
    ap.add_argument("--climax-ms", type=int)
    args = ap.parse_args()

    cookie_path = args.cookies or os.environ.get("CINECORE_YTDLP_COOKIES")
    cookies_p = Path(cookie_path) if cookie_path else None
    browser = args.cookies_from_browser.strip() or os.environ.get("CINECORE_COOKIES_BROWSER") or None

    if args.mode == "hunt-gaps":
        res = mode_hunt_gaps(
            Path(args.solved),
            Path(args.manifest),
            Path(args.media_dir),
            args.siglip_threshold,
            args.max_beats,
            cookies_p,
            args.no_video,
            cookies_browser=browser,
        )
    elif args.mode == "hunt-topic":
        res = mode_hunt_topic(
            args.topic,
            Path(args.manifest),
            Path(args.media_dir),
            Path(args.local_dir) if args.local_dir else None,
            args.photos,
            args.videos,
            cookies_p,
            args.no_video,
            cookies_browser=browser,
        )
    elif args.mode == "ingest-urls":
        res = mode_ingest_urls(
            args.urls,
            args.cue,
            args.scope,
            args.phase,
            Path(args.manifest),
            Path(args.media_dir),
            args.slice_sec,
            cookies_p,
            browser,
            transcript_only=args.transcript_only,
        )
        if args.transcript_only and not res.get("added_sources"):
            raise SystemExit("No new matching indexed section. Check the cue, source and existing manifest.")
    else:
        res = mode_hunt_bgm(args.mood, Path(args.out_dir), args.music_index, args.climax_ms)

    print(json.dumps(res, ensure_ascii=False))


if __name__ == "__main__":
    main()

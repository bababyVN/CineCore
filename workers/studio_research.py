"""CineCore source discovery. Metadata only. No media download, LLM, credentials or automatic approval."""

from __future__ import annotations

import argparse
import math
import hashlib
import html
import http.client
import json
import re
import sqlite3
import subprocess
import sys
import time
import unicodedata
from collections import Counter, defaultdict, deque
from contextlib import closing, nullcontext
import os
import tempfile
from pathlib import Path
from urllib.parse import parse_qsl, quote, urlencode, urlsplit, urlunsplit

KINDS = ("video", "article", "music", "sfx", "graphic", "photo")
PROVIDERS = {
    "video": ("commons", "archive", "nasa", "youtube"),
    "photo": ("commons", "openverse"),
    "graphic": ("commons", "openverse"),
    "article": ("wikipedia", "crossref", "europepmc"),
    "music": ("openverse", "archive", "commons"),
    "sfx": ("openverse", "commons", "archive"),
}
STOP = frozenset(
    [
        "a",
        "an",
        "and",
        "the",
        "from",
        "by",
        "in",
        "of",
        "to",
        "is",
        "as",
        "at",
        "on",
        "for",
        "with",
        "được",
        "và",
        "tại",
        "từ",
        "có",
        "đó",
        "của",
        "là",
        "đã",
        "những",
        "này",
        "các",
        "video",
        "footage",
        "archive",
        "clip",
        "film",
        "field",
        "recording",
        "instrumental",
    ]
)
SCHEMA = """
CREATE TABLE IF NOT EXISTS assets (
    id INTEGER PRIMARY KEY, kind TEXT NOT NULL, url TEXT NOT NULL, payload TEXT NOT NULL,
    UNIQUE(kind,url)
);
CREATE VIRTUAL TABLE IF NOT EXISTS lookup USING fts5(
    title, body, tags, tokenize='unicode61 remove_diacritics 2'
);
"""
APP_ID = 0x43494E45
CHECKPOINT_ID = 0x43435742
MAX_BYTES = 4_000_000
REQUESTS_PER_MINUTE = 24


def clean(value, limit=2000):
    if isinstance(value, list):
        value = " ".join(map(str, value))
    value = html.unescape(re.sub(r"<[^>]*>", " ", str(value or "")))
    return " ".join(value.split())[:limit]


def tokens(text):
    normalized = unicodedata.normalize("NFKC", text).casefold()
    return list(
        dict.fromkeys(w for w in re.findall(r"[^\W_]+", normalized) if w not in STOP)
    )


def public_url(url):
    """A discovery link is for review only. Never issue a request to a returned link."""
    part = urlsplit(str(url or "").strip())
    if (
        part.scheme not in {"http", "https"}
        or not part.hostname
        or "." not in part.hostname
        or part.username is not None
        or part.password is not None
        or "\\" in part.netloc
        or any(c.isspace() or ord(c) < 32 for c in part.netloc)
    ):
        raise ValueError("Non-public or malformed source URL")
    if part.hostname.removeprefix("www.") in ("youtube.com", "m.youtube.com", "youtu.be", "youtube-nocookie.com"):
        path = part.path.strip("/").split("/")
        video = (path[0] if part.hostname.endswith("youtu.be") else
                 path[1] if len(path) > 1 and path[0] in ("shorts", "live", "embed") else
                 dict(parse_qsl(part.query)).get("v", ""))
        if re.fullmatch(r"[\w-]{11}", video, re.ASCII):
            return "https://www.youtube.com/watch?v=" + video
    params = [
        (k, v)
        for k, v in parse_qsl(part.query, keep_blank_values=True)
        if not k.lower().startswith(("utm_", "x-amz-"))
        and k.lower()
        not in {
            "fbclid",
            "gclid",
            "access_token",
            "key",
            "token",
            "signature",
            "api_key",
        }
    ]
    return urlunsplit(
        (
            part.scheme,
            part.netloc.lower(),
            part.path.rstrip("/") or "/",
            urlencode(sorted(params)),
            "",
        )
    )


def normalize(item, provider):
    if not isinstance(item, dict) or item.get("kind") not in KINDS:
        raise ValueError("Expected kind video, photo, graphic, article, music or sfx")
    url = public_url(item.get("url"))
    title = clean(item.get("title"), 360)
    if not title:
        raise ValueError("Each record needs a title")
    host = urlsplit(url).hostname.removeprefix("www.")
    return {
        "id": hashlib.sha256((item["kind"] + "\n" + url).encode()).hexdigest()[:24],
        "provider": provider,
        "kind": item["kind"],
        "url": url,
        "title": title,
        "publisher": clean(item.get("publisher"), 160) or host,
        "original_publisher": clean(item.get("original_publisher"), 160),
        "description": clean(item.get("description"), 3500),
        "text": clean(item.get("text"), 120000),
        "tags": clean(item.get("tags"), 1500),
        "date": clean(item.get("date"), 80),
        "locator": clean(item.get("locator"), 200),
        "license_hint": clean(item.get("license_hint"), 350),
        "source_type": clean(item.get("source_type"), 100),
        "rights": {"status": "unknown"},
        "verdict": "unchecked",
    }


def create_catalog(source: Path, db: Path) -> dict:
    """Incremental append/update from one-record-per-line JSON. Roll back a malformed batch."""
    if not source.is_file() or source.resolve() == db.resolve():
        raise ValueError("Use a separate UTF-8 JSONL input and SQLite destination")
    db.parent.mkdir(parents=True, exist_ok=True)
    new = not db.exists()
    with closing(sqlite3.connect(db)) as con:
        if new:
            con.executescript(SCHEMA)
            con.execute(f"PRAGMA application_id={APP_ID}")
        if con.execute("PRAGMA application_id").fetchone()[0] != APP_ID:
            raise ValueError("Not a CineCore discovery catalog")
        counts = Counter()
        with con, source.open(encoding="utf-8-sig") as f:
            for line, raw in enumerate(f, 1):
                if not raw.strip():
                    continue
                try:
                    if len(raw) > MAX_BYTES:
                        raise ValueError("Catalog row too large")
                    row = normalize(json.loads(raw), "catalog")
                except (ValueError, TypeError) as exc:
                    raise ValueError(f"Invalid source at line {line}. {exc}") from exc
                payload = json.dumps(row, ensure_ascii=False, sort_keys=True)
                old = con.execute(
                    "SELECT id,payload FROM assets WHERE kind=? AND url=?",
                    (row["kind"], row["url"]),
                ).fetchone()
                if old and old[1] == payload:
                    counts["unchanged"] += 1
                    continue
                if old:
                    counts["updated"] += 1
                    idx = old[0]
                    con.execute(
                        "UPDATE assets SET payload=? WHERE id=?", (payload, idx)
                    )
                    con.execute("DELETE FROM lookup WHERE rowid=?", (idx,))
                else:
                    counts["added"] += 1
                    idx = con.execute(
                        "INSERT INTO assets(kind,url,payload) VALUES(?,?,?)",
                        (row["kind"], row["url"], payload),
                    ).lastrowid
                con.execute(
                    "INSERT INTO lookup(rowid,title,body,tags) VALUES (?,?,?,?)",
                    (
                        idx,
                        row["title"],
                        row["description"] + " " + row["text"],
                        " ".join([row["tags"], row["date"], row["publisher"]]),
                    ),
                )
        return {
            "catalog": str(db),
            "total": con.execute("SELECT count(*) FROM assets").fetchone()[0],
            **counts,
        }


def local_search(con, kind, query, limit, required=()):
    keys = tokens(query)[:24]
    if not keys:
        return []
    # A rare object or event should narrow a large collection before the
    # generic terms are allowed to compete. Keep the union of both passes.
    hits = {}
    for join in (" AND ", " OR "):
        match = join.join('"' + k + '"' for k in keys)
        if join == " OR " and required:
            match = " AND ".join(f'"{k}"' for k in sorted(required)) + f" AND ({match})"
        rows = con.execute(
            "SELECT payload FROM lookup JOIN assets ON assets.id=lookup.rowid "
            "WHERE lookup MATCH ? AND assets.kind=? ORDER BY bm25(lookup, 6, 1, 3),assets.id LIMIT ?",
            (match, kind, limit),
        )
        for raw, in rows:
            item = json.loads(raw)
            hits[item["url"]] = item
        if len(hits) >= limit or len(keys) == 1:
            break
    return list(hits.values())[:limit]


def endpoint(provider, kind, query, limit, lang):
    """Only fixed public metadata API origins. No redirects, cookies, keys, proxies or paid tiers."""
    if provider == "youtube" and kind == "video":
        return "www.youtube.com", "ytsearch", {"q": query, "limit": limit}
    if provider == "nasa" and kind == "video":
        return "images-api.nasa.gov", "/search", {
            "q": query, "media_type": "video", "page_size": limit,
        }
    if provider == "archive":
        media = "movies" if kind == "video" else "audio"
        term = " ".join(re.findall(r"[\w-]+", query, flags=re.UNICODE))
        return (
            "archive.org",
            "/advancedsearch.php",
            {
                "q": f"({term}) AND mediatype:{media}",
                "rows": limit,
                "output": "json",
                "fl[]": [
                    "title",
                    "identifier",
                    "description",
                    "creator",
                    "licenseurl",
                    "date",
                    "subject",
                ],
            },
        )
    if provider == "commons":
        filetype = {"video": "video", "music": "audio", "sfx": "audio"}.get(
            kind, "bitmap|drawing"
        )
        return (
            "commons.wikimedia.org",
            "/w/api.php",
            {
                "action": "query",
                "generator": "search",
                "gsrsearch": f"{query} filetype:{filetype}",
                "gsrnamespace": 6,
                "gsrlimit": limit,
                "prop": "imageinfo|info",
                "inprop": "url",
                "iiprop": "extmetadata|mediatype",
                "iiextmetadatafilter": "Artist|LicenseShortName|ImageDescription|DateTimeOriginal",
                "format": "json",
                "formatversion": 2,
            },
        )
    if provider == "openverse":
        category = "images" if kind in ("graphic", "photo") else "audio"
        params = {"q": query, "page_size": min(limit, 20), "mature": "false"}
        if category == "audio":
            params["category"] = "music" if kind == "music" else "sound_effect"
        return "api.openverse.org", f"/v1/{category}/", params
    if provider == "wikipedia" and re.fullmatch("[a-z]{2,3}", lang):
        return (
            f"{lang}.wikipedia.org",
            "/w/api.php",
            {
                "action": "query",
                "generator": "search",
                "gsrsearch": query,
                "gsrlimit": min(limit, 10),
                "prop": "info|extracts",
                "inprop": "url",
                "exintro": 1,
                "explaintext": 1,
                "exlimit": 10,
                "format": "json",
                "formatversion": 2,
            },
        )
    if provider == "crossref":
        return (
            "api.crossref.org",
            "/works",
            {
                "query.bibliographic": query,
                "rows": limit,
                "select": "URL,title,abstract,publisher,DOI,type",
            },
        )
    if provider == "europepmc":
        return (
            "www.ebi.ac.uk",
            "/europepmc/webservices/rest/search",
            {
                "query": query,
                "pageSize": limit,
                "format": "json",
                "resultType": "core",
            },
        )
    raise ValueError("Unsupported metadata provider or language")


def youtube_metadata(*args):
    try:
        result = subprocess.run([
            sys.executable, "-I", "-X", "utf8", "-m", "yt_dlp", "--ignore-config",
            "--no-plugin-dirs", "--no-cache-dir", "--no-cookies", "--no-cookies-from-browser",
            "--no-warnings", "--socket-timeout", "12", "--retries", "0", "--extractor-retries", "0",
            "--skip-download", *args,
        ], capture_output=True, timeout=30)
    except subprocess.TimeoutExpired:
        raise RuntimeError("YouTube metadata timeout") from None
    if result.returncode:
        if b"No module named yt_dlp" in result.stderr:
            raise RuntimeError("Missing yt-dlp in the Studio Python environment. Run the full installer.")
        raise RuntimeError("YouTube metadata unavailable. Try another provider or an authorized local clip.")
    if len(result.stdout) > MAX_BYTES:
        raise ValueError("Provider response too large")
    return [json.loads(row) for row in result.stdout.splitlines() if row.strip()]


def get_json(host, route, params):
    if host == "www.youtube.com" and route == "ytsearch":
        return {"entries": youtube_metadata(
            "--flat-playlist", "--print", "%(.{id,title,channel,uploader,duration,live_status})j",
            "--", f"ytsearch{params['limit']}:{params['q']}")}
    conn = http.client.HTTPSConnection(host, timeout=18)
    try:
        conn.request(
            "GET",
            route + "?" + urlencode(params, doseq=True),
            headers={
                "User-Agent": "CineCore/0.9 (+https://github.com/bababyVN/CineCore)",
                "Accept": "application/json",
                "Accept-Encoding": "identity",
            },
        )
        response = conn.getresponse()
        if response.status != 200:
            raise RuntimeError(f"HTTP {response.status}")
        if "json" not in response.getheader("Content-Type", "").lower():
            raise ValueError("Expected JSON metadata")
        raw = response.read(MAX_BYTES + 1)
        if len(raw) > MAX_BYTES:
            raise ValueError("Provider response too large")
        data = json.loads(raw)
        if not isinstance(data, dict):
            raise ValueError("Invalid metadata response")
        if "error" in data:
            code = data["error"].get("code", "") if isinstance(data["error"], dict) else ""
            if not re.fullmatch("[a-z0-9_-]{1,80}", str(code)):
                code = "unknown"
            raise ValueError(f"Provider rejected metadata request ({code})")
        return data
    finally:
        conn.close()


def parse_rows(provider, kind, data):
    if provider == "youtube" and kind == "video":
        for item in data["entries"]:
            vid = item.get("id")
            if (isinstance(vid, str) and re.fullmatch(r"[\w-]{11}", vid, re.ASCII)
                    and item.get("live_status") not in ("is_live", "is_upcoming")):
                yield {"url": "https://www.youtube.com/watch?v=" + vid,
                       "title": item.get("title"), "publisher": item.get("channel") or item.get("uploader"),
                       "source_type": "video metadata", "license_hint": "Check download and reuse permission. Use a cleared local copy or an approved video-only pick."}
    elif provider == "archive":
        for a in data["response"]["docs"]:
            if a.get("identifier"):
                yield {
                    "url": "https://archive.org/details/"
                    + quote(a["identifier"], safe=""),
                    "title": a.get("title"),
                    "description": a.get("description"),
                    "tags": a.get("subject"),
                    "publisher": a.get("creator"),
                    "date": a.get("date"),
                    "license_hint": a.get("licenseurl"),
                }
    elif provider == "nasa":
        for item in data["collection"]["items"]:
            a = (item.get("data") or [{}])[0]
            if a.get("media_type") == "video" and a.get("nasa_id"):
                yield {
                    "url": "https://images.nasa.gov/details/" + quote(a["nasa_id"], safe=""),
                    "title": a.get("title"),
                    "description": a.get("description"),
                    "tags": a.get("keywords"),
                    "publisher": a.get("center") or "NASA",
                    "date": a.get("date_created"),
                    "license_hint": "Check NASA media usage guidelines and any third-party credits.",
                }
    elif provider in {"commons", "wikipedia"}:
        for a in data.get("query", {}).get("pages", []):
            if provider == "wikipedia":
                yield {
                    "url": a.get("fullurl"),
                    "title": a.get("title"),
                    "text": a.get("extract"),
                    "publisher": "Wikipedia",
                    "locator": "Lead section",
                    "source_type": "encyclopedia",
                }
                continue
            info = (a.get("imageinfo") or [{}])[0]
            accepted = {"video": {"VIDEO"}, "music": {"AUDIO"}, "sfx": {"AUDIO"}}.get(
                kind, {"BITMAP", "DRAWING"}
            )
            if info.get("mediatype") not in accepted:
                continue
            meta = info.get("extmetadata", {})
            yield {
                "url": a.get("fullurl"),
                "title": a.get("title"),
                "publisher": meta.get("Artist", {}).get("value"),
                "description": meta.get("ImageDescription", {}).get("value"),
                "date": meta.get("DateTimeOriginal", {}).get("value"),
                "license_hint": meta.get("LicenseShortName", {}).get("value"),
            }
    elif provider == "openverse":
        for a in data["results"]:
            if not a.get("mature"):
                yield {
                    "url": a.get("foreign_landing_url"),
                    "title": a.get("title"),
                    "publisher": a.get("creator"),
                    "tags": [x.get("name", "") for x in a.get("tags") or []],
                    "license_hint": a.get("license_url") or a.get("license"),
                }
    elif provider == "crossref":
        for a in data["message"]["items"]:
            yield {
                "url": a.get("URL"),
                "title": a.get("title"),
                "publisher": a.get("publisher"),
                "text": a.get("abstract"),
                "locator": "Abstract",
                "source_type": a.get("type"),
            }
    elif provider == "europepmc":
        for a in data["resultList"]["result"]:
            if a.get("id") and a.get("source"):
                yield {
                    "url": "https://europepmc.org/article/"
                    + quote(a["source"], safe="")
                    + "/"
                    + quote(a["id"], safe=""),
                    "title": a.get("title"),
                    "publisher": a.get("journalTitle") or a.get("authorString"),
                    "text": a.get("abstractText"),
                    "date": a.get("firstPublicationDate"),
                    "locator": "Abstract",
                    "source_type": "literature",
                }


def passage(text, terms):
    """Locate a verbatim candidate passage in normalized text, never auto-certify a statement."""
    if not text:
        return None
    pieces = list(re.finditer(r".{1,420}?(?:[.!?](?=\s|$)|$)|.{1,420}", text))
    best = max(
        pieces, key=lambda m: len(terms.intersection(tokens(m.group()))), default=None
    )
    if not best or not terms.intersection(tokens(best.group())):
        return None
    start, end = best.span()
    return {
        "excerpt": text[start:end],
        "start_char": start,
        "end_char": end,
        "sha256_text": hashlib.sha256(text.encode()).hexdigest(),
        "verdict": "unchecked",
    }


def ranked(rows, job, limit, inspect=None):
    terms = set(tokens(job["text"]))
    entities = [set(tokens(e)) for e in job.get("entities", []) if tokens(e)]
    focus = [set(tokens(term)) for term in job.get("action_terms", [])]
    exclude = [set(tokens(term)) for term in job.get("exclude_terms", [])]
    by_url = {}
    for source in rows:
        item = dict(source)
        key = item["url"]
        body = item.pop("text", "")
        title = set(tokens(item["title"]))
        if any(term <= title for term in exclude):
            continue
        words = title.union(
            tokens(" ".join([item["tags"], item["date"], item["description"], body]))
        )
        hits = terms & words
        if not terms or not hits or (len(terms) > 2 and len(hits) < 2):
            continue
        matched = sum(e <= words for e in entities)
        if job["kind"] == "video" and matched < len(entities):
            continue
        # A trailer seldom names a two-second action. Keep strong subject
        # matches for a local picture search, outside every coverage count.
        missing_action = job["kind"] == "video" and focus and not any(term <= words for term in focus)
        if missing_action and (inspect is None or not entities or len(hits) < 2):
            continue
        score = (len(hits) + 0.55 * len(title & terms)) / len(terms)
        if entities:
            score += 0.6 * matched / len(entities)
        if job["kind"] == "video":
            publisher = set(tokens(item["publisher"]))
            score += 0.35 * len(terms & publisher) / len(terms | publisher)
        if missing_action:
            if key not in inspect or score > inspect[key]["retrieval_score"]:
                inspect[key] = dict(item, retrieval_score=score)
            continue
        item.update(
            retrieval_score=round(score, 4),
            terms=sorted(hits),
            missing_entities=[
                e for e in job.get("entities", []) if not set(tokens(e)) <= words
            ],
            passage=passage(body, terms),
            needs_trim_review=job["kind"] == "video",
        )
        if key not in by_url or score > by_url[key]["retrieval_score"]:
            by_url[key] = item
    return diverse(by_url.values(), limit)


def diverse(items, limit):
    # Round-robin publishers after sorting within each source family.
    families = defaultdict(list)
    for item in sorted(items, key=lambda r: (-r["retrieval_score"], r["url"])):
        origin = (item["original_publisher"] or item["publisher"]).casefold()
        families[origin].append(item)
    chosen = []
    for depth in range(max(map(len, families.values()), default=0)):
        for members in families.values():
            if depth < len(members):
                chosen.append(members[depth])
                if len(chosen) == limit:
                    return chosen
    return chosen


def video_queue(results, field="candidates"):
    """One row per original landing page, retaining all matched beats."""
    unique = {}
    for row in results:
        if row["kind"] != "video":
            continue
        for hit in row[field]:
            entry = unique.setdefault(hit["id"], {
                "id": hit["id"], "origin": hit["url"], "title": hit["title"],
                "provider": hit["provider"], "publisher": hit["publisher"],
                "acquisition": "reviewed_local_file" if hit["provider"] == "youtube" else "review_origin",
                "supports_video_only_pick": hit["provider"] == "youtube",
                "license_hint": hit["license_hint"], "beats": [],
                "rights": {"status": "unknown", "basis": "", "reviewer": "", "attribution": ""},
            })
            if row["beat"] not in entry["beats"]:
                entry["beats"].append(row["beat"])
    return list(unique.values())


def search_providers(kind, query, youtube=False):
    if kind != "video":
        return PROVIDERS[kind]
    if youtube or re.search(r"\b(youtube|movieclips?|movie|trailer|film|cinema|interviews?|phim|phỏng vấn|điện ảnh|hậu trường|official clip)\b", query, re.I):
        return ("youtube", "commons", "archive")
    # NASA is domain-specific. Do not send unrelated terms to a third API.
    if re.search(r"\b(nasa|apollo|space|earth|moon|mars|satellite|artemis|astronaut|shuttle|orbit|rocket|iss|hubble|vũ trụ|tên lửa|mặt trăng|trái đất)\b", query, re.I):
        return ("nasa", "commons", "archive")
    return ("commons", "archive")


def chapter_coverage(rows):
    chapters = {}
    for row in rows:
        label = row["chapter_index"], row["chapter"]
        group = chapters.setdefault(label, [])
        group.append(row)
    stats = []
    for (index, label), group in chapters.items():
        candidates = [hit for row in group for hit in row["candidates"]]
        beats = {row["beat"] for row in group}
        covered = {row["beat"] for row in group if row["candidates"]}
        stats.append({
            "chapter_index": index, "chapter": label,
            "jobs": len(group), "beats": len(beats),
            "jobs_with_web_response": sum(bool(r["providers_succeeded"]) for r in group),
            "beats_with_candidates": len(covered),
            "beats_without_candidates": sorted(beats - covered),
            "unique_candidates": len({hit["url"] for hit in candidates}),
            "publisher_labels": len({(h["original_publisher"] or h["publisher"]).casefold()
                                     for h in candidates}),
        })
    return sorted(stats, key=lambda r: r["chapter_index"] or 0)


def _minutes(job):
    start = job.get("start_ms")
    if start is None:
        return ()
    return range(start // 60_000 + 1, ((job.get("end_ms") or start + 1) - 1) // 60_000 + 2)


def minute_coverage(rows, costs, minute_count):
    # This page only. One shared query costs one request even across beats.
    groups = defaultdict(list)
    term_beats = defaultdict(set)
    for row in rows:
        for minute in _minutes(row):
            groups[minute].append(row)
            term_beats[_key(row)].add(row["beat"])
    stats = []
    pools = defaultdict(list)
    for minute in range(1, minute_count + 1):
        group = groups[minute]
        choices = defaultdict(set)
        needed = defaultdict(int)
        for r in group:
            choices[r["beat"]].update(hit["url"] for hit in r["candidates"])
            needed[r["beat"]] = max(needed[r["beat"]], r["min_comparisons"])
        urls = frozenset().union(*choices.values())
        thin = sorted(beat for beat, hits in choices.items() if len(hits) < needed[beat])
        generic = sorted(set(choices) - {r["beat"] for r in group
                                        if r["candidates"] and len(term_beats[_key(r)]) == 1})
        entry = {
            "minute": minute, "beats": len(choices), **costs[minute],
            "with_response": len({r["beat"] for r in group if r["providers_succeeded"]}),
            "with_candidates": sum(bool(c) for c in choices.values()),
            "unique_candidates": len(urls),
            "beats_without_candidates": sorted(b for b, c in choices.items() if not c),
            "beats_without_comparison": thin, "beats_without_specific_query": generic,
            "ready_for_inspection": bool(group) and not thin and not generic,
        }
        if urls:
            pools[urls].append(entry)
        stats.append(entry)
    for repeats in pools.values():
        if len(repeats) > 1:
            for entry in repeats:
                entry.update(repeated_candidate_pool=True, ready_for_inspection=False)
    return stats


def _expand_video_jobs(jobs, candidate_target, limit):
    """Create reviewed search angles when a large source pool is requested.

    This expands search coverage, not evidence. Every generated row retains the
    original beat and entities, while the angle is explicit in its query text.
    """
    if not candidate_target:
        return jobs
    video_jobs = [j for j in jobs if isinstance(j, dict) and j.get("kind") == "video"]
    if not video_jobs:
        return jobs
    providers = 2
    # Public metadata endpoints return many duplicates across adjacent queries.
    # Budget against a conservative five new landing pages per provider call,
    # while keeping the review list itself small.
    expected_distinct_per_call = max(1, min(5, limit))
    # Stop at meaningful combinations even when the requested target is unreachable.
    variants = max(2, min(5000, math.ceil(
        candidate_target / max(1, len(video_jobs) * providers * expected_distinct_per_call)
    )))
    general = ["original footage", "demonstration", "close up", "wide shot", "on location",
               "behind the scenes", "archive footage", "documentary", "interview", "newsreel",
               "public event", "broadcast excerpt", "museum archive", "library archive",
               "press footage", "historic footage", "full clip", "television appearance",
               "news footage", "oral history", "eyewitness", "unedited material",
               "public domain film", "background footage", "field documentary"]
    cinema = ["official clip", "movie scene", "official trailer", "opening scene", "featurette",
              "behind the scenes", "scene comparison", "deleted scene", "extended clip",
              "making of", "cast interview", "cinematography", "original trailer"]
    craft = ["demonstration", "step by step", "on set", "close up", "camera test",
             "behind the scenes", "tutorial", "setup", "breakdown", "before and after"]
    def angles(job):
        words = set(tokens(job["text"]))
        if words & {"cinematography", "vfx", "lighting", "tutorial", "exposure", "diffusion", "lens"}:
            return craft
        if words & {"film", "movie", "scene", "trailer", "movieclips", "phim", "cinema"}:
            return cinema
        return general
    modifiers = [
        "original", "full", "raw", "unedited", "high quality", "HD", "archival",
        "public archive", "news archive", "television archive", "film archive",
        "documentary source", "historical record", "licensed footage", "open license",
    ]
    modifiers.extend([
        "on location", "live", "restored", "silent", "with sound", "outtakes", "unedited reel",
        "colour", "black and white", "public collection", "first person", "field recording",
        "long take", "widescreen", "digitized", "rare",
    ])
    modifiers.insert(0, "")
    variants_by_job = {i: angles(job) for i, job in enumerate(jobs) if job["kind"] == "video"}
    # Try every reviewed phrase verbatim before expanding any one beat.
    out = [dict(job, _source_job_index=i) for i, job in enumerate(jobs)]
    for round_no in range(min(variants - 1, len(modifiers) * len(general))):
        for index, options in variants_by_job.items():
            job = jobs[index]
            suffix, angle = divmod(round_no, len(options))
            if suffix >= len(modifiers):
                continue
            angle = f"{options[angle]} {modifiers[suffix]}".strip()
            if len(job["text"]) + len(angle) < 500 and angle not in job["text"].casefold():
                out.append(dict(job, text=f"{job['text']} {angle}", search_angle=angle,
                                _source_job_index=index))
    return out


def _key(job):
    return job["kind"], " ".join(job["text"].split())


def _validated_groups(jobs, offset):
    groups = {}
    for i, job in enumerate(jobs, offset):
        if (
            not isinstance(job, dict)
            or job.get("kind") not in KINDS
            or type(job.get("beat")) is not int or job["beat"] < 0
            or not isinstance(job.get("text"), str)
            or not 0 < len(job["text"].strip()) <= 500
            or not isinstance(job.get("entities", []), list)
            or any(not isinstance(e, str) for e in job.get("entities", []))
            or any(not isinstance(job.get(k, []), list) or len(job.get(k, [])) > 12
                   or any(not isinstance(e, str) or len(e) > 120 or not tokens(e)
                          for e in job.get(k, [])) for k in ("action_terms", "exclude_terms"))
            or job.get("min_comparisons", 3) not in (3, 5)
            or any(job.get(k) is not None and (type(job[k]) is not int or job[k] < 0)
                   for k in ("chapter", "chapter_index", "start_ms", "end_ms"))
            or (job.get("start_ms") is not None and job["start_ms"] >= 14_400_000)
            or (job.get("end_ms") is not None and (job.get("start_ms") is None
                or not job["start_ms"] < job["end_ms"] <= 14_400_000))
        ):
            raise ValueError(f"Invalid job at index {i}")
        groups.setdefault(_key(job), []).append(i)
    return groups


def _web_pairs(groups, sweep, providers_by_key):
    """One provider per unique phrase before any second pass, across batches."""
    options = {}
    video = 0
    for key in groups:
        providers = providers_by_key[key]
        if sweep and key[0] == "video" and len(providers) == 2:
            if video % 2:
                providers = providers[::-1]
            video += 1
        options[key] = providers
    return [(key, providers[depth]) for depth in range(max(map(len, options.values()), default=0))
            for key, providers in options.items() if depth < len(providers)]


def _read_cache(resume, signature, allowed, requests=None):
    if resume is None:
        return {}
    if (not isinstance(resume, dict) or resume.get("sweep") is not True or resume.get("mode") != "online"
            or not isinstance(resume.get("web_cache"), list)):
        raise ValueError("Resume requires an online sweep")
    revised = resume.get("search_signature") != signature
    # Only reuse the exact same public request. Local evidence filters and
    # order may change. Never copy a former beat binding, score or approval.
    labels = {token: label for label, token in (requests or {}).items()} if revised else {}
    cached = {}
    for record in resume["web_cache"]:
        if not isinstance(record, dict) or not isinstance(record.get("provider"), str):
            raise ValueError("Invalid resume record")
        job = record.get("job")
        label = (job, record["provider"])
        if revised:
            token = record.get("request_sha256")
            if not isinstance(token, str):
                raise ValueError("Resume this older report with its original plan before revising terms")
            if token not in labels:
                continue
            label = labels[token]
            if label[1] != record["provider"]:
                raise ValueError("Provider mismatch on cached request")
        hits = record.get("rows")
        if (type(job) is not int or label not in allowed or label in cached
                or not isinstance(hits, list) or len(hits) > 20):
            raise ValueError("Unexpected provider, job or cached result count")
        # Restore only validated metadata. Never trust embedded links as
        # endpoints, provider lists, approval flags or query text.
        cached[label] = [normalize({**row, "kind": allowed[label]}, label[1])
                         for row in hits if isinstance(row, dict)]
    if revised and not cached:
        raise ValueError("No matching approved requests to resume. Start a new sweep")
    return cached


def _read_checkpoint(db, signature, allowed):
    # This database holds only successful public metadata responses. One
    # committed row survives interruption even if no report could be written.
    db.execute("PRAGMA trusted_schema=OFF")
    kind = db.execute("PRAGMA application_id").fetchone()[0]
    if not kind and not db.execute("SELECT 1 FROM sqlite_master").fetchone():
        db.execute("CREATE TABLE requests (signature TEXT, job INTEGER, provider TEXT, "
                   "payload TEXT, PRIMARY KEY(signature,job,provider))")
        db.execute(f"PRAGMA application_id={CHECKPOINT_ID}")
    elif kind != CHECKPOINT_ID:
        raise ValueError("An unrelated file occupies the checkpoint path")
    if db.execute("SELECT 1 FROM requests WHERE signature<>? LIMIT 1", (signature,)).fetchone():
        raise ValueError("Keep the interrupted plan unchanged or choose a new output file")
    rows = db.execute("SELECT job,provider,payload FROM requests WHERE signature=?", (signature,))
    return _read_cache({"mode": "online", "sweep": True, "search_signature": signature,
                        "web_cache": [{"job": job, "provider": provider, "rows": json.loads(payload)}
                                      for job, provider, payload in rows]}, signature, allowed)


def _auto_sweep(jobs, offset, batch):
    return (not offset and batch is None and isinstance(jobs, list)
            and any(isinstance(j, dict) and j.get("kind") == "video" and j.get("start_ms") is not None
                    for j in jobs))


def discover(
    jobs, *, catalog=None, online=False, language="vi", max_requests=None,
    limit=8, offset=0, batch=None, sweep=False, resume=None,
    candidate_target=None, duration_minutes=None, youtube=False, candidate_offset=0, checkpoint=None,
    fetch=get_json, pause=time.sleep,
):
    """Search one page or an entire reviewed list with a single request cap."""
    if not isinstance(jobs, list) or len(jobs) > 4096 or not 0 <= offset <= len(jobs):
        raise ValueError("Expected a bounded JSON list and a valid offset")
    sweep = sweep or _auto_sweep(jobs, offset, batch)
    batch = 32 if batch is None else batch
    if youtube and not online:
        raise ValueError("YouTube metadata requires --online")
    if (sweep and offset) or (resume is not None and not (sweep and online)):
        raise ValueError("Use --sweep without offset. Resume requires --sweep --online")
    if duration_minutes is not None and (not math.isfinite(duration_minutes) or not 0 < duration_minutes <= 240):
        raise ValueError("duration_minutes must be positive and at most 240")
    if candidate_target is not None and (type(candidate_target) is not int or not 1 <= candidate_target <= 100_000):
        raise ValueError("candidate_target must be between 1 and 100000")
    if type(candidate_offset) is not int or not 0 <= candidate_offset <= 1_000_000:
        raise ValueError("candidate_offset must be between 0 and 1000000")
    if not (1 <= batch <= 256 and 1 <= limit <= 40
            and (max_requests is None or type(max_requests) is int and 0 <= max_requests <= 5000)
            and re.fullmatch("[a-z]{2,3}", language)):
        raise ValueError("Invalid batch, result, request or language setting")
    if not online and not catalog:
        raise ValueError("Choose a local catalog or explicitly enable web metadata requests")
    base_subset = jobs if sweep else jobs[offset:offset + batch]
    reviewed = _validated_groups(base_subset, 0)
    if online and max_requests != 0 and any(job.get("local_only", False) is not False for job in base_subset):
        raise ValueError("Studio drafts are local only. Write a separate public plan with beat, kind, start_ms, "
                         "end_ms, chapter_index, min_comparisons and approved public text for each action.")
    active = sorted({m for j in base_subset if j["kind"] == "video" for m in _minutes(j)})
    minute_count = max(max(active, default=0), math.ceil(duration_minutes or 0))
    if duration_minutes:
        candidate_target = max(candidate_target or 0, 500, math.ceil(duration_minutes * 500))
    elif active and sweep and candidate_target is None:
        candidate_target = 500 * len(active)
    # Only spend on reviewed terms, never manufacture work for absent minutes.
    initial = (REQUESTS_PER_MINUTE * (len(active) or minute_count or 1) if sweep else 12)
    adaptive = bool(active and sweep and online and max_requests is None)
    request_budget = max(initial, math.ceil((candidate_target or 0) / 5)) if active and sweep else initial
    if max_requests is None:
        max_requests = min(request_budget, 5000)
    if any("_source_job_index" in job for job in base_subset):
        raise ValueError("Reserved discovery index in input")
    # Repeating one generic phrase over many beats needs a revised direction,
    # not more copies of the same variants.
    generic = len(reviewed) == 1 and len(base_subset) > 1
    search_jobs = _expand_video_jobs(base_subset, candidate_target, limit) if online and not generic else base_subset
    # Validate the expanded rows, but preserve the original beat index for
    # output and for next_offset accounting.
    groups = _validated_groups(search_jobs, 0) if search_jobs is not base_subset else reviewed
    signature = hashlib.sha256(json.dumps(
        [jobs, language, limit, candidate_target, duration_minutes, youtube, "minute-coverage-v5"],
        ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()).hexdigest()
    pairs = []
    if online:
        # Generated modifiers must not change where public terms are sent.
        providers_by_key = {}
        for key, indexes in groups.items():
            index = indexes[0]
            original = base_subset[search_jobs[index].get("_source_job_index", index)]
            providers_by_key[key] = search_providers(*_key(original), youtube)
        # If a provider fails, try the other provider on the intended query
        # before spending the remaining budget on optional variations.
        def fair(keys):
            if not sweep:
                return keys
            counts = Counter()
            rounds = {}
            for key in keys:
                job = search_jobs[groups[key][0]]
                start = job.get("start_ms")
                minute = start // 60000 if start is not None and key[0] == "video" else None
                rounds[key] = counts[minute]
                counts[minute] += 1
            return sorted(keys, key=rounds.get)
        pairs = _web_pairs(fair(reviewed), sweep, providers_by_key)
        pairs.extend(_web_pairs(fair([k for k in groups if k not in reviewed]), sweep, providers_by_key))
    labels = {(groups[k][0], provider): k[0] for k, provider in pairs}
    requests = {(i, provider): hashlib.sha256(json.dumps(
        [provider, _key(search_jobs[i]), min(limit*2, 20), language], ensure_ascii=False
    ).encode()).hexdigest() for i, provider in labels}
    cache = _read_cache(resume, signature, labels, requests)
    carried = len(cache)
    if checkpoint is not None:
        cache.update(_read_checkpoint(checkpoint, signature, labels))
    reused = len(cache)
    # Interrupted retries keep the original ceiling. Explicit --resume starts
    # a new authorized round; reading a checkpoint never grants more attempts.
    recovered = reused - carried
    available = defaultdict(list)
    succeeded = defaultdict(list)
    usage, deferred, failed = defaultdict(list), defaultdict(list), defaultdict(list)
    errors, disabled, pending = [], set(), []
    by_beat, by_minute = defaultdict(set), defaultdict(set)
    found_urls = set()

    def record(key, provider, hits):
        succeeded[key].append(provider)
        available[key].extend(hits)
        if not hits or key[0] != "video" or not (adaptive or resume):
            return
        for index in groups[key]:
            job = base_subset[search_jobs[index].get("_source_job_index", index)]
            urls = {h["url"] for h in ranked(hits, job, len(hits))}
            by_beat[job["beat"]].update(urls)
            found_urls.update(urls)
            for minute in _minutes(job):
                by_minute[minute].update(urls)

    target = candidate_target or 0

    # A single repair job at 19:56 still gets the full minute budget.
    budgeted = active if active and not duration_minutes else range(1, minute_count + 1)
    goals = {m: target // len(budgeted) + int(i < target % len(budgeted)) for i, m in enumerate(budgeted)}

    def needs_more(key):
        for index in groups[key]:
            job = search_jobs[index]
            if len(by_beat[job["beat"]]) < job.get("min_comparisons", 3):
                return True
            if any(len(by_minute[m]) < goals[m] for m in _minutes(job)):
                return True
        return False

    for key, provider in pairs:
        label = (groups[key][0], provider)
        if label in cache:
            record(key, provider, cache[label])
    if resume and active:
        # Keep the fair order within each group. An untried original or a
        # missing action has priority over yet another hit for a strong beat.
        def priority(pair):
            key = pair[0]
            if key in reviewed and not succeeded[key]:
                return 0
            if key[0] == "video" and any(not by_beat[search_jobs[i]["beat"]] for i in groups[key]):
                return 1
            return 2 if needs_more(key) else 3
        pairs.sort(key=priority)
    attempts = Counter()
    count = 0
    remaining = deque(pairs)
    seen = set()
    satisfied = 0
    stalled = False
    while remaining:
        key, provider = remaining.popleft()
        label = (groups[key][0], provider)
        if label in seen:
            continue
        seen.add(label)
        if label in cache:
            continue
        kind, query = key
        if adaptive and kind == "video" and count + recovered + carried >= initial:
            # A zero-yield first sweep needs new direction. Preserve the
            # remaining terms for explicit retries instead of burning calls.
            if not found_urls and key not in reviewed and not resume and provider not in disabled:
                stalled = True
                deferred[key].append(provider)
                pending.append({"job": label[0], "provider": provider, "reason": "no_matches"})
                continue
            if ((key not in reviewed or succeeded[key]) and not needs_more(key)
                    and (len(found_urls) >= target or any(len(by_minute[m]) < goals[m] for m in active))):
                satisfied += 1
                continue
        if provider in disabled or count + recovered >= max_requests:
            deferred[key].append(provider)
            reason = "provider_paused" if provider in disabled else "request_limit"
        else:
            if count:
                pause(1.1)
            count += 1
            usage[key].append(provider)
            attempts[provider] += 1
            try:
                payload = fetch(*endpoint(provider, kind, query, min(limit * 2, 20), language))
                found = []
                for item in parse_rows(provider, kind, payload):
                    try:
                        found.append(normalize({"kind": kind, **item}, provider))
                    except ValueError:
                        continue
                    if len(found) >= min(limit * 2, 20):
                        break
                cache[label] = found
                record(key, provider, found)
                if checkpoint is not None:
                    with checkpoint:
                        checkpoint.execute("INSERT INTO requests VALUES (?, ?, ?, ?)",
                                           (signature, *label, json.dumps(found, ensure_ascii=False)))
                continue
            except (KeyError, TypeError, AttributeError, ValueError, OSError,
                    RuntimeError, http.client.HTTPException) as exc:
                reason = "failed"
                errors.append({"job": label[0], "provider": provider, "reason": str(exc)[:140]})
                failed[key].append(provider)
                disabled.add(provider)
        pending.append({"job": label[0], "provider": provider, "reason": reason})
        if sweep and kind == "video" and provider in disabled and not succeeded[key] and count + recovered < max_requests:
            # Preserve the minute's turn even if its assigned provider is down.
            fallback = next((p for p in providers_by_key[key] if p not in disabled
                             and (label[0], p) not in seen), None)
            if fallback:
                remaining.appendleft((key, fallback))

    # Expanded search angles are discovery implementation details. Merge them
    # back into one result per original beat before handing the report to an
    # agent, while retaining a separate full discovery pool for breadth gates.
    results_by_job = {}
    discovery_pool = set()
    per_minute = defaultdict(set)
    # An index with 100k relevant originals must not be reduced to 64 files
    # per query. Additional candidate pages can always reach the next window.
    terms = sum(k[0] == "video" for k in reviewed)
    catalog_depth = max(limit * 8, candidate_offset + limit + 1,
                        math.ceil((candidate_target or 0) / max(1, terms)))
    def rank_batches(con=None):
        # Query SQLite once per unique term. Release each local result pool
        # after its matches, including duplicates from other input batches.
        keys = list(groups)
        for start in range(0, len(keys), batch):
            for key in keys[start:start + batch]:
                rows = available[key]
                if con is not None and key in reviewed:
                    required = set()
                    if key[0] == "video":
                        required = set(tokens(key[1]))
                        for i in reviewed[key]:
                            required.intersection_update(w for e in base_subset[i].get("entities", []) for w in tokens(e))
                    rows = rows + local_search(con, *key, catalog_depth if key[0] == "video" else limit * 8, required)
                for index in groups[key]:
                    job = search_jobs[index]
                    source_job_index = job.get("_source_job_index", index)
                    global_job = source_job_index if sweep else offset + source_job_index
                    original = jobs[global_job]
                    item = results_by_job.setdefault(global_job, {
                        "job": global_job, "beat": original["beat"], "start_ms": original.get("start_ms"),
                        "end_ms": original.get("end_ms"),
                        "min_comparisons": original.get("min_comparisons", 3),
                        "action_terms": original.get("action_terms", []),
                        "kind": original["kind"], "chapter": original.get("chapter"),
                        "chapter_index": original.get("chapter_index"),
                        "text": original["text"], "scope": original.get("scope", ""),
                        "phase": original.get("phase", ""),
                        "providers_queried": [], "providers_deferred": [],
                        "providers_failed": [], "providers_succeeded": [],
                        "candidates_by_url": {}, "inspect_by_url": {}, "search_variants": 0,
                    })
                    item["search_variants"] += 1
                    for field, values in (("providers_queried", usage[key]),
                                          ("providers_deferred", deferred[key]),
                                          ("providers_failed", failed[key]),
                                          ("providers_succeeded", succeeded[key])):
                        for value in values:
                            if value not in item[field]:
                                item[field].append(value)
                    # Generated modifiers are retrieval hints, never evidence of relevance.
                    matches = ranked(rows, original, len(rows) if original["kind"] == "video" else limit,
                                     item["inspect_by_url"])
                    if original["kind"] == "video":
                        urls = {c["url"] for c in matches}
                        discovery_pool.update(urls)
                        for m in _minutes(original):
                            per_minute[m].update(urls)
                    for candidate in matches[:candidate_offset + limit + 1]:
                        old = item["candidates_by_url"].get(candidate["url"])
                        if old is None or candidate["retrieval_score"] > old["retrieval_score"]:
                            item["candidates_by_url"][candidate["url"]] = candidate
    if catalog:
        uri = Path(catalog).resolve().as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as con:
            con.execute("PRAGMA query_only=ON")
            if con.execute("PRAGMA application_id").fetchone()[0] != APP_ID:
                raise ValueError("Not a CineCore discovery catalog")
            rank_batches(con)
    else:
        rank_batches()
    results = []
    for _, item in sorted(results_by_job.items()):
        matched = item.pop("candidates_by_url")
        inspect = item.pop("inspect_by_url")
        begin = candidate_offset if item["kind"] == "video" else 0
        candidates = diverse(matched.values(), begin + limit + 1)
        alternatives = diverse((h for url, h in inspect.items() if url not in matched), begin + limit + 1)
        item["inspect_only"] = alternatives[begin:begin + limit]
        item["candidates"] = candidates[begin:begin + limit]
        item["more_candidates"] = item["kind"] == "video" and max(len(candidates), len(alternatives)) > begin + limit
        results.append(item)
    end = offset + len(base_subset)
    queue = video_queue(results)
    inspect_queue = video_queue(results, "inspect_only")
    video_jobs = [r for r in results if r["kind"] == "video"]
    missing = sorted({r["beat"] for r in video_jobs} - {b for q in queue for b in q["beats"]})
    unqueried = [r["job"] for r in video_jobs if not r["providers_queried"] and not r["providers_succeeded"]]
    costs = defaultdict(lambda: dict(request_budget=0, requests=0, successful_requests=0, reused_requests=0))
    for i, m in enumerate(active):
        if online:
            costs[m]["request_budget"] = max_requests // len(active) + int(i < max_requests % len(active))
    for key, indexes in groups.items():
        job = search_jobs[indexes[0]]
        if job["kind"] == "video" and job.get("start_ms") is not None:
            cost = costs[job["start_ms"] // 60_000 + 1]
            cost["requests"] += len(usage[key])
            fresh = len(usage[key]) - len(failed[key])
            cost["successful_requests"] += fresh
            cost["reused_requests"] += len(succeeded[key]) - fresh
    minutes = minute_coverage(video_jobs, costs, minute_count)
    weak = [m["minute"] for m in minutes if not m["ready_for_inspection"]]
    # Count each URL only once for film-wide breadth and also check the
    # individual minutes. Shared material may still serve separate actions.
    short, retry = [], []
    inspect_beats = {b for q in inspect_queue for b in q["beats"]}
    for m in minutes:
        number = m["minute"]
        goal = goals.get(number, 0)
        total = len(per_minute[number])
        m.update(discovery_pool_urls=total, candidate_target=goal, candidate_gap=max(0, goal-total))
        if total < goal:
            short.append(number)
        if not m["beats"]:
            retry.append(dict(minute=number, action="CHECK_PLAN", beats=[]))
            continue
        empty = set(m["beats_without_candidates"])
        thin = set(m["beats_without_comparison"])
        for action, beats in (("SEARCH", empty - inspect_beats),
                              ("LOOK_INSIDE", empty & inspect_beats),
                              ("COMPARE", thin - empty),
                              ("REWRITE", set(m["beats_without_specific_query"]) - thin)):
            if beats:
                retry.append(dict(minute=number, action=action, beats=sorted(beats)))
        if m.get("repeated_candidate_pool"):
            retry.append(dict(minute=number, action="VARY_SOURCES", beats=[]))
        if total < goal:
            retry.append(dict(minute=number, action="WIDEN", gap=goal-total, beats=[]))
    retry.sort(key=lambda task: {"CHECK_PLAN": 1, "WIDEN": 2}.get(task["action"], 0))
    target_met = len(discovery_pool) >= target and (not active or not short)
    more = any(item["more_candidates"] for item in video_jobs)
    answered = sum(bool(r["providers_succeeded"]) for r in video_jobs)
    state = ("NO_VIDEO_JOBS" if not video_jobs else "LOCAL_ONLY" if not online else
             "NO_REQUESTS" if not count and not reused else "NO_RESPONSE" if not answered else
             "PARTIAL" if answered < len(video_jobs) else "RESPONDED")
    if state == "NO_REQUESTS":
        next_step = "No web requests were made. Check the approved request budget and the Studio profile."
    elif state == "NO_RESPONSE":
        next_step = "No video provider responded successfully. Inspect provider_errors, retry pending terms when available or use a cleared local catalog."
    elif state == "PARTIAL":
        next_step = "Finish the first pass for uncovered beats. Check errors, then resume the same sweep with a fresh output."
    elif missing and inspect_queue:
        next_step = ("Review inspect_only_queue and search inside authorized clips with studio-find. "
                     "Do not count unobserved actions. Continue searching for missing beats.")
    elif missing and online:
        next_step = "Refine the missing beats first. Check entities, actions, dates and native-language aliases."
    elif weak and online:
        next_step = ("Resume pending searches, then revise weak minutes with specific actions and entities. "
                     "Reconcile absent minutes with minute-plan.json and approved local footage.")
    elif short or not target_met:
        next_step = ("Continue the same sweep with --resume. " if pending and online and sweep else "") + (
            "Search weak minutes with new approved terms or another collection. Inspect actual footage in parallel.")
    elif pending:
        next_step = ("Check provider errors and remaining budget. Resume this reviewed sweep with --resume and a fresh --out."
                     if sweep else "Some requests are pending. Use --sweep on reviewed jobs before claiming coverage.")
    elif end < len(jobs):
        next_step = "Only one batch was read. Continue at next_offset or use --sweep."
    elif not online:
        next_step = "Local catalog only. Review matches or authorize a separate search of public terms."
    else:
        next_step = "Review video_queue. Use studio-acquire for individually cleared picks or an authorized local folder."
    unique_urls = len({hit["url"] for r in results for hit in r["candidates"]})
    # `candidates` is intentionally capped for agent review. The breadth gate
    # must count the complete validated discovery pool before that cap.
    video_unique_urls = len(discovery_pool)
    return {
        "mode": "online" if online else "catalog_only",
        "schema": 1, "sweep": sweep, "jobs": len(results),
        "batches": (len(base_subset) + batch - 1) // batch,
        "distinct_queries": len(groups), "catalog_lookups": len(reviewed) if catalog else 0,
        "requests": count, "requests_by_provider": dict(attempts),
        "request_limit": max_requests if online else 0,
        "initial_request_budget": initial if online else 0,
        "skipped_satisfied_requests": satisfied,
        "needs_new_terms": stalled,
        "request_budget_formula": "24 per active minute first, extend for gaps to max(24/min, target/5), up to 5000 per call. Explicit max_requests overrides.",
        "default_request_budget": request_budget if online else 0,
        "successful_requests": len(cache) - reused, "reused_requests": reused,
        "recovered_requests": recovered,
        "planned_provider_queries": len(pairs),
        "pending_requests": len(pending),
        "deferred_requests": len(pending) - len(errors),
        "pending": pending, "next_offset": end if end < len(jobs) else None,
        "search_signature": signature,
        "web_cache": [{"job": k[0], "provider": k[1], "request_sha256": requests[k], "rows": rows,
                       "source_jobs": sorted({offset + search_jobs[i].get("_source_job_index", i)
                                              for i in groups[_key(search_jobs[k[0]])]})}
                      for k, rows in cache.items() if sweep or labels[k] == "video"],
        "unique_urls": unique_urls,
        "provider_errors": errors, "results": results,
        "video": {
            "jobs": len(video_jobs), "unique_candidates": len(queue),
            "inspect_only_urls": len(inspect_queue),
            "beats_to_search_inside": sorted({b for q in inspect_queue for b in q["beats"]} & set(missing)),
            "publisher_labels": len({(hit["original_publisher"] or hit["publisher"]).casefold()
                                     for r in video_jobs for hit in r["candidates"]}),
            "materialized": 0, "beats_without_candidates": missing,
            "jobs_without_web_request": unqueried,
            "jobs_without_web_response": [r["job"] for r in video_jobs if not r["providers_succeeded"]],
            "chapters": chapter_coverage(video_jobs),
            "web_status": state,
            "minutes_on_page": minutes,
            "retry": retry,
            "minutes_needing_search": weak,
            "minutes_below_candidate_target": short,
            "research_status": ("NO_VIDEO_JOBS" if not video_jobs else
                                "REVISE_OR_RESUME" if weak or missing or not target_met else
                                "INSPECT_CANDIDATES"),
            "candidate_offset": candidate_offset,
            "next_candidate_offset": candidate_offset + limit if more else None,
            "minutes_without_jobs": [m["minute"] for m in minutes if not m["beats"]],
            "minutes_ready_for_inspection": [m["minute"] for m in minutes if m["ready_for_inspection"]],
            "minutes_with_response": sum(bool(m["with_response"]) for m in minutes),
            "minutes_with_candidates": sum(bool(m["with_candidates"]) for m in minutes),
            "untimed_jobs": sum(r["start_ms"] is None for r in video_jobs),
            "next": next_step,
            "candidate_target": candidate_target,
            "candidate_target_unit": "distinct_landing_page_urls",
            "candidate_target_met": target_met,
            "candidate_gap": 0 if candidate_target is None else max(0, candidate_target - video_unique_urls),
            "sum_minute_gaps": sum(m["candidate_gap"] for m in minutes),
            "discovery_pool_urls": video_unique_urls,
            "discovery_pool_complete": not pending and not satisfied and end == len(jobs) and not offset and bool(video_jobs),
            "review_candidates_per_job": limit,
        },
        "video_queue": queue, "inspect_only_queue": inspect_queue, "auto_approved": 0,
        "scope": "Untrusted discovery metadata. Verify original documents, event, time window and rights.",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    index = sub.add_parser("index")
    index.add_argument("--input", type=Path, required=True)
    index.add_argument("--catalog", type=Path, required=True)
    search = sub.add_parser("search")
    search.add_argument("--plan", type=Path, required=True)
    search.add_argument("--out", type=Path, required=True)
    search.add_argument("--catalog", type=Path)
    search.add_argument("--online", action="store_true")
    search.add_argument("--youtube", action="store_true", help="Include YouTube metadata beyond film and interview queries")
    search.add_argument("--language", default="vi")
    search.add_argument("--max-requests", type=int, help="Limit all attempts. Timed sweeps start with 24 per active minute and extend for gaps.")
    search.add_argument("--offset", type=int, default=0)
    search.add_argument("--batch", type=int, help="Explicit batch size. Timed video plans default to a sweep.")
    search.add_argument("--limit", type=int, default=8)
    search.add_argument("--sweep", action="store_true", help="Process all reviewed jobs in bounded batches")
    search.add_argument("--resume", type=Path, help="Reuse identical public requests and rerank for the current reviewed sweep")
    search.add_argument("--duration-minutes", type=float, help="Target 500 distinct candidate URLs per finished minute")
    search.add_argument("--candidate-target", type=int, help="Explicit distinct candidate URL target")
    search.add_argument("--candidate-offset", type=int, default=0, help="Next ranked candidates per original video job")
    a = parser.parse_args()
    if a.cmd == "index":
        summary = create_catalog(a.input, a.catalog)
    else:
        if a.out.exists() or a.out.is_symlink():
            raise ValueError("Use a new discovery path")
        raw = a.plan.read_text(encoding="utf-8-sig")
        jobs = json.loads(raw)
        a.out.parent.mkdir(parents=True, exist_ok=True)
        checkpoint = a.out.with_name(a.out.name + ".partial.sqlite")
        persistent = a.online and (a.sweep or _auto_sweep(jobs, a.offset, a.batch))
        if persistent and (checkpoint.is_symlink() or checkpoint.resolve().parent != a.out.parent.resolve()
                           or checkpoint.exists() and (checkpoint.stat().st_nlink != 1
                           or checkpoint.stat().st_size < 100)):
            raise ValueError("Invalid checkpoint path")
        with closing(sqlite3.connect(checkpoint)) if persistent else nullcontext() as db:
            if db is not None and not checkpoint.stat().st_size:
                # Even invalid input must leave a usable, identified checkpoint.
                _read_checkpoint(db, "", {})
            data = discover(
                jobs, catalog=a.catalog, online=a.online, language=a.language,
                max_requests=a.max_requests, limit=a.limit, batch=a.batch,
                offset=a.offset, sweep=a.sweep, checkpoint=db,
                resume=json.loads(a.resume.read_text(encoding="utf-8-sig")) if a.resume else None,
                candidate_target=a.candidate_target, duration_minutes=a.duration_minutes, youtube=a.youtube,
                candidate_offset=a.candidate_offset,
            )
        data["plan_sha256"] = hashlib.sha256(raw.encode()).hexdigest()
        # Publish a complete report. A crash cannot leave a truncated JSON
        # file blocking a retry of the same output.
        with tempfile.TemporaryDirectory(dir=a.out.parent) as temp:
            saved = Path(temp) / "reviewed.json"
            with saved.open("x", encoding="utf-8") as f:
                json.dump(data, f, ensure_ascii=False, separators=(",", ":"))
            os.link(saved, a.out)
        if persistent:
            checkpoint.unlink()
        summary = {k: v for k, v in data.items() if k not in {"results", "video_queue", "inspect_only_queue", "pending", "web_cache"}}
        summary["video"] = dict(data["video"])
        for field in ("jobs_without_web_request", "jobs_without_web_response", "beats_without_candidates", "beats_to_search_inside", "chapters",
                      "minutes_on_page", "minutes_needing_search", "minutes_without_jobs",
                      "minutes_below_candidate_target", "minutes_ready_for_inspection", "retry"):
            values = summary["video"][field]
            summary["video"][field + "_count"] = len(values)
            if len(values) > 12 or field in ("chapters", "minutes_on_page", "retry"):
                summary["video"][field] = values[:12]
                if field == "retry":
                    summary["video"][field] = [dict(row, beats=row["beats"][:12], beat_count=len(row["beats"]))
                                               for row in values[:12]]
                if field in ("chapters", "minutes_on_page"):
                    summary["video"][field] = [{k: len(v) if isinstance(v, list) else v
                                                for k, v in c.items()} for c in values[:12]]
        summary["details"] = "Full lists and candidate metadata are in out. Summary lists are limited to 12."
        summary["out"] = str(a.out)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == "__main__":
    main()

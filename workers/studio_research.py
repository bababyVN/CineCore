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
import time
import unicodedata
from collections import Counter, defaultdict, deque
from contextlib import closing
from pathlib import Path
from urllib.parse import parse_qsl, quote, urlencode, urlsplit, urlunsplit

KINDS = ("video", "article", "music", "sfx", "graphic", "photo")
PROVIDERS = {
    "video": ("commons", "archive", "nasa"),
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
MAX_BYTES = 4_000_000


def clean(value, limit=2000):
    if isinstance(value, list):
        value = " ".join(map(str, value))
    value = html.unescape(re.sub(r"<[^>]*>", " ", str(value or "")))
    return " ".join(value.split())[:limit]


def tokens(text):
    normalized = unicodedata.normalize("NFC", text.casefold())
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


def local_search(con, kind, query, limit):
    keys = tokens(query)[:24]
    if not keys:
        return []
    match = " OR ".join('"' + k + '"' for k in keys)
    rows = con.execute(
        "SELECT payload FROM lookup JOIN assets ON assets.id=lookup.rowid "
        "WHERE lookup MATCH ? AND assets.kind=? ORDER BY bm25(lookup, 6, 1, 3),assets.id LIMIT ?",
        (match, kind, min(250, limit * 8)),
    )
    return [json.loads(r[0]) for r in rows]


def endpoint(provider, kind, query, limit, lang):
    """Only fixed public metadata API origins. No redirects, cookies, keys, proxies or paid tiers."""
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


def get_json(host, route, params):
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
    if provider == "archive":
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


def ranked(rows, job, limit):
    terms = set(tokens(job["text"]))
    entities = [set(tokens(e)) for e in job.get("entities", []) if tokens(e)]
    by_url = {}
    for source in rows:
        item = dict(source)
        key = item["url"]
        body = item.pop("text", "")
        title = set(tokens(item["title"]))
        words = title.union(
            tokens(" ".join([item["tags"], item["date"], item["description"], body]))
        )
        hits = terms & words
        if not terms or not hits or (len(terms) > 2 and len(hits) < 2):
            continue
        matched = sum(e <= words for e in entities)
        score = (len(hits) + 0.55 * len(title & terms)) / len(terms)
        if entities:
            score += 0.6 * matched / len(entities)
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
    # Round-robin publishers after sorting within each source family.
    families = defaultdict(list)
    for item in sorted(
        by_url.values(), key=lambda r: (-r["retrieval_score"], r["url"])
    ):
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


def video_queue(results):
    """One row per original landing page, retaining all matched beats."""
    unique = {}
    for row in results:
        if row["kind"] != "video":
            continue
        for hit in row["candidates"]:
            entry = unique.setdefault(hit["id"], {
                "id": hit["id"], "origin": hit["url"], "title": hit["title"],
                "provider": hit["provider"], "publisher": hit["publisher"],
                "license_hint": hit["license_hint"], "beats": [],
                "rights": {"status": "unknown", "basis": "", "reviewer": "", "attribution": ""},
            })
            if row["beat"] not in entry["beats"]:
                entry["beats"].append(row["beat"])
    return list(unique.values())


def search_providers(kind, query):
    if kind != "video":
        return PROVIDERS[kind]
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


def minute_coverage(rows):
    # Only the current, approved page is visible here. Never claim project coverage.
    groups = defaultdict(list)
    for row in rows:
        if row["start_ms"] is not None:
            groups[row["start_ms"] // 60000 + 1].append(row)
    return [{"minute": minute, "beats": len({r["beat"] for r in group}),
             "with_response": len({r["beat"] for r in group if r["providers_succeeded"]}),
             "with_candidates": len({r["beat"] for r in group if r["candidates"]})}
            for minute, group in sorted(groups.items())]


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
    angles = [
        "archive footage", "newsreel", "interview", "performance", "film scene",
        "behind the scenes", "television appearance", "public event", "press footage",
        "full clip", "original footage", "period footage", "rehearsal", "documentary",
        "close up", "wide shot", "reaction", "action", "location", "photograph in motion",
        "native archive", "historical footage", "festival footage", "broadcast excerpt",
        "public domain film", "museum archive", "library archive", "news footage",
        "stage performance", "sports footage", "portrait interview", "biographical clip",
    ]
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
    angle_variants = [f"{angle} {suffix}".strip() for suffix in ("", *modifiers) for angle in angles]
    # Try every reviewed phrase verbatim before expanding any one beat.
    out = [dict(job, _source_job_index=i) for i, job in enumerate(jobs)]
    for angle in angle_variants[:variants - 1]:
        for index, job in enumerate(jobs):
            if job["kind"] == "video" and len(job["text"]) + len(angle) < 500:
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
            or any(job.get(k) is not None and (type(job[k]) is not int or job[k] < 0)
                   for k in ("chapter", "chapter_index", "start_ms"))
        ):
            raise ValueError(f"Invalid job at index {i}")
        groups.setdefault(_key(job), []).append(i)
    return groups


def _web_pairs(groups, sweep):
    """One provider per unique phrase before any second pass, across batches."""
    options = {}
    video = 0
    for key in groups:
        providers = search_providers(*key)
        if sweep and key[0] == "video" and len(providers) == 2:
            if video % 2:
                providers = providers[::-1]
            video += 1
        options[key] = providers
    return [(key, providers[depth]) for depth in range(max(map(len, options.values()), default=0))
            for key, providers in options.items() if depth < len(providers)]


def _read_cache(resume, signature, allowed):
    if resume is None:
        return {}
    if (not isinstance(resume, dict) or resume.get("search_signature") != signature
            or resume.get("sweep") is not True or resume.get("mode") != "online"
            or not isinstance(resume.get("web_cache"), list)):
        raise ValueError("Resume requires the same reviewed sweep, language and result limit")
    cached = {}
    for record in resume["web_cache"]:
        if not isinstance(record, dict) or not isinstance(record.get("provider"), str):
            raise ValueError("Invalid resume record")
        job = record.get("job")
        label = (job, record["provider"])
        hits = record.get("rows")
        if (type(job) is not int or label not in allowed or label in cached
                or not isinstance(hits, list) or len(hits) > 20):
            raise ValueError("Unexpected provider, job or cached result count")
        # Restore only validated metadata. Never trust embedded links as
        # endpoints, provider lists, approval flags or query text.
        cached[label] = [normalize({**row, "kind": allowed[label]}, label[1])
                         for row in hits if isinstance(row, dict)]
    return cached


def discover(
    jobs, *, catalog=None, online=False, language="vi", max_requests=None,
    limit=8, offset=0, batch=32, sweep=False, resume=None,
    candidate_target=None, duration_minutes=None,
    fetch=get_json, pause=time.sleep,
):
    """Search one page or an entire reviewed list with a single request cap."""
    if not isinstance(jobs, list) or len(jobs) > 4096 or not 0 <= offset <= len(jobs):
        raise ValueError("Expected a bounded JSON list and a valid offset")
    if (sweep and offset) or (resume is not None and not (sweep and online)):
        raise ValueError("Use --sweep without offset. Resume requires --sweep --online")
    if duration_minutes is not None:
        if not math.isfinite(duration_minutes) or duration_minutes <= 0:
            raise ValueError("duration_minutes must be positive")
        candidate_target = max(candidate_target or 0, max(500, math.ceil(duration_minutes * 500)))
    if candidate_target is not None and not 1 <= candidate_target <= 100_000:
        raise ValueError("candidate_target must be between 1 and 100000")
    if max_requests is None:
        # A resumable first pass must fit in an ordinary agent tool call.
        max_requests = 24 if sweep else 12
    if not (1 <= batch <= 256 and 1 <= limit <= 40 and 0 <= max_requests <= 5000
            and re.fullmatch("[a-z]{2,3}", language)):
        raise ValueError("Invalid batch, result, request or language setting")
    if not online and not catalog:
        raise ValueError("Choose a local catalog or explicitly enable web metadata requests")
    base_subset = jobs if sweep else jobs[offset:offset + batch]
    reviewed = _validated_groups(base_subset, 0)
    if any("_source_job_index" in job for job in base_subset):
        raise ValueError("Reserved discovery index in input")
    search_jobs = _expand_video_jobs(base_subset, candidate_target, limit)
    # Validate the expanded rows, but preserve the original beat index for
    # output and for next_offset accounting.
    groups = _validated_groups(search_jobs, 0) if search_jobs is not base_subset else reviewed
    signature = hashlib.sha256(json.dumps(
        [jobs, language, limit, candidate_target, duration_minutes]
        + (["originals-first-v2"] if candidate_target else []),
        ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()).hexdigest()
    pairs = []
    if online:
        # If a provider fails, try the other provider on the intended query
        # before spending the remaining budget on optional variations.
        keys = list(reviewed)
        if sweep:
            counts = Counter()
            rounds = {}
            for key in keys:
                job = base_subset[reviewed[key][0]]
                start = job.get("start_ms")
                minute = start // 60000 if start is not None and key[0] == "video" else None
                rounds[key] = counts[minute]
                counts[minute] += 1
            keys.sort(key=rounds.get)
        pairs = _web_pairs(keys, sweep)
        pairs.extend(_web_pairs([k for k in groups if k not in reviewed], sweep))
    labels = {(groups[k][0], provider): k[0] for k, provider in pairs}
    cache = _read_cache(resume, signature, labels)
    reused = len(cache)
    available = defaultdict(list)
    succeeded = defaultdict(list)
    usage, deferred, failed = defaultdict(list), defaultdict(list), defaultdict(list)
    errors, disabled, pending = [], set(), []
    for key, provider in pairs:
        label = (groups[key][0], provider)
        if label in cache:
            succeeded[key].append(provider)
            available[key].extend(cache[label])
    attempts = Counter()
    count = 0
    remaining = deque(pairs)
    seen = set()
    while remaining:
        key, provider = remaining.popleft()
        label = (groups[key][0], provider)
        if label in seen:
            continue
        seen.add(label)
        if label in cache:
            continue
        kind, query = key
        if provider in disabled or count >= max_requests:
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
                available[key].extend(found)
                succeeded[key].append(provider)
                continue
            except (KeyError, TypeError, AttributeError, ValueError, OSError,
                    RuntimeError, http.client.HTTPException) as exc:
                reason = "failed"
                errors.append({"job": label[0], "provider": provider, "reason": str(exc)[:140]})
                failed[key].append(provider)
                disabled.add(provider)
        pending.append({"job": label[0], "provider": provider, "reason": reason})
        if sweep and kind == "video" and provider in disabled and not succeeded[key] and count < max_requests:
            # Preserve the minute's turn even if its assigned provider is down.
            fallback = next((p for p in search_providers(*key) if p not in disabled), None)
            if fallback:
                remaining.appendleft((key, fallback))

    # Expanded search angles are discovery implementation details. Merge them
    # back into one result per original beat before handing the report to an
    # agent, while retaining a separate full discovery pool for breadth gates.
    results_by_job = {}
    discovery_pool = defaultdict(dict)
    def rank_batches(con=None):
        # Query SQLite once per unique term. Release each local result pool
        # after its matches, including duplicates from other input batches.
        keys = list(groups)
        for start in range(0, len(keys), batch):
            for key in keys[start:start + batch]:
                rows = available[key]
                if con is not None:
                    rows = rows + local_search(con, *key, limit)
                for row in rows:
                    if row.get("kind") == "video":
                        discovery_pool["video"][row["url"]] = row
                for index in groups[key]:
                    job = search_jobs[index]
                    source_job_index = job.get("_source_job_index", index)
                    global_job = source_job_index if sweep else offset + source_job_index
                    original = jobs[global_job]
                    item = results_by_job.setdefault(global_job, {
                        "job": global_job, "beat": original["beat"], "start_ms": original.get("start_ms"),
                        "kind": original["kind"], "chapter": original.get("chapter"),
                        "chapter_index": original.get("chapter_index"),
                        "text": original["text"], "scope": original.get("scope", ""),
                        "phase": original.get("phase", ""),
                        "providers_queried": [], "providers_deferred": [],
                        "providers_failed": [], "providers_succeeded": [],
                        "candidates_by_url": {}, "search_variants": 0,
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
                    for candidate in ranked(rows, original, limit):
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
        candidates = sorted(item.pop("candidates_by_url").values(),
                            key=lambda r: (-r["retrieval_score"], r["url"]))[:limit]
        item["candidates"] = candidates
        results.append(item)
    end = offset + len(base_subset)
    queue = video_queue(results)
    video_jobs = [r for r in results if r["kind"] == "video"]
    missing = sorted({r["beat"] for r in video_jobs} - {b for q in queue for b in q["beats"]})
    unqueried = [r["job"] for r in video_jobs if not r["providers_queried"] and not r["providers_succeeded"]]
    minutes = minute_coverage(video_jobs)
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
    elif missing and online:
        next_step = "Refine the missing beats first. Check entities, actions, dates and native-language aliases."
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
    video_unique_urls = len(discovery_pool["video"])
    return {
        "mode": "online" if online else "catalog_only",
        "schema": 1, "sweep": sweep, "jobs": len(results),
        "batches": (len(base_subset) + batch - 1) // batch,
        "distinct_queries": len(groups), "catalog_lookups": len(groups) if catalog else 0,
        "requests": count, "requests_by_provider": dict(attempts),
        "request_limit": max_requests if online else 0,
        "request_budget_formula": "explicit cap or 24 per sweep call, 12 per batch call",
        "successful_requests": len(cache) - reused, "reused_requests": reused,
        "planned_provider_queries": len(pairs),
        "pending_requests": len(pending),
        "deferred_requests": len(pending) - len(errors),
        "pending": pending, "next_offset": end if end < len(jobs) else None,
        "search_signature": signature,
        "web_cache": [{"job": k[0], "provider": k[1], "rows": rows}
                      for k, rows in cache.items()] if sweep else [],
        "unique_urls": unique_urls,
        "provider_errors": errors, "results": results,
        "video": {
            "jobs": len(video_jobs), "unique_candidates": len(queue),
            "publisher_labels": len({(hit["original_publisher"] or hit["publisher"]).casefold()
                                     for r in video_jobs for hit in r["candidates"]}),
            "materialized": 0, "beats_without_candidates": missing,
            "jobs_without_web_request": unqueried,
            "jobs_without_web_response": [r["job"] for r in video_jobs if not r["providers_succeeded"]],
            "chapters": chapter_coverage(video_jobs),
            "web_status": state,
            "minutes_on_page": minutes,
            "minutes_with_response": sum(bool(m["with_response"]) for m in minutes),
            "minutes_with_candidates": sum(bool(m["with_candidates"]) for m in minutes),
            "untimed_jobs": sum(r["start_ms"] is None for r in video_jobs),
            "next": next_step,
            "candidate_target": candidate_target,
            "candidate_target_unit": "distinct_landing_page_urls",
            "candidate_target_met": candidate_target is None or video_unique_urls >= candidate_target,
            "candidate_gap": 0 if candidate_target is None else max(0, candidate_target - video_unique_urls),
            "discovery_pool_urls": video_unique_urls,
            "discovery_pool_complete": not pending and end == len(jobs) and not offset and bool(video_jobs),
            "review_candidates_per_job": limit,
        },
        "video_queue": queue, "auto_approved": 0,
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
    search.add_argument("--language", default="vi")
    search.add_argument("--max-requests", type=int, help="Total attempts per call. Default 12, or 300 for an explicit sweep.")
    search.add_argument("--offset", type=int, default=0)
    search.add_argument("--batch", type=int, default=32)
    search.add_argument("--limit", type=int, default=8)
    search.add_argument("--sweep", action="store_true", help="Process all reviewed jobs in bounded batches")
    search.add_argument("--resume", type=Path, help="Previous online sweep for these exact jobs")
    search.add_argument("--duration-minutes", type=float, help="Target 500 distinct candidate URLs per finished minute")
    search.add_argument("--candidate-target", type=int, help="Explicit distinct candidate URL target")
    a = parser.parse_args()
    if a.cmd == "index":
        summary = create_catalog(a.input, a.catalog)
    else:
        if a.out.exists():
            raise ValueError("Use a new discovery path")
        raw = a.plan.read_text(encoding="utf-8-sig")
        jobs = json.loads(raw)
        data = discover(
            jobs, catalog=a.catalog, online=a.online, language=a.language,
            max_requests=a.max_requests, limit=a.limit, batch=a.batch,
            offset=a.offset, sweep=a.sweep,
            resume=json.loads(a.resume.read_text(encoding="utf-8-sig")) if a.resume else None,
            candidate_target=a.candidate_target, duration_minutes=a.duration_minutes,
        )
        data["plan_sha256"] = hashlib.sha256(raw.encode()).hexdigest()
        a.out.parent.mkdir(parents=True, exist_ok=True)
        with a.out.open("x", encoding="utf-8") as f:
            json.dump(data, f, ensure_ascii=False, indent=2)
        summary = {k: v for k, v in data.items() if k not in {"results", "video_queue", "pending", "web_cache"}}
        summary["video"] = dict(data["video"])
        for field in ("jobs_without_web_request", "jobs_without_web_response", "beats_without_candidates", "chapters", "minutes_on_page"):
            values = summary["video"][field]
            summary["video"][field + "_count"] = len(values)
            if len(values) > 12 or field == "chapters":
                summary["video"][field] = values[:12]
                if field == "chapters":
                    summary["video"][field] = [{**c, "beats_without_candidates": len(c["beats_without_candidates"])}
                                               for c in values[:12]]
        summary["details"] = "Full lists and candidate metadata are in out. Summary lists are limited to 12."
        summary["out"] = str(a.out)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == "__main__":
    main()

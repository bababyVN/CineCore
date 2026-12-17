"""CineCore source discovery. Metadata only. No media download, LLM, credentials or automatic approval."""

from __future__ import annotations

import argparse
import hashlib
import html
import http.client
import json
import re
import sqlite3
import time
import unicodedata
from collections import Counter, defaultdict
from contextlib import closing
from pathlib import Path
from urllib.parse import parse_qsl, quote, urlencode, urlsplit, urlunsplit

KINDS = ("video", "article", "music", "sfx", "graphic", "photo")
PROVIDERS = {
    "video": ("commons", "archive"),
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
        if not isinstance(data, dict) or "error" in data:
            raise ValueError("Provider rejected metadata request")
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


def discover(
    jobs,
    *,
    catalog=None,
    online=False,
    language="vi",
    max_requests=12,
    limit=8,
    offset=0,
    batch=32,
    fetch=get_json,
    pause=time.sleep,
):
    if not isinstance(jobs, list) or len(jobs) > 4096 or not 0 <= offset <= len(jobs):
        raise ValueError("Expected a bounded JSON list and a valid offset")
    if not (
        1 <= batch <= 256
        and 1 <= limit <= 40
        and 0 <= max_requests <= 300
        and re.fullmatch("[a-z]{2,3}", language)
    ):
        raise ValueError("Invalid batch, result, request or language setting")
    if not online and not catalog:
        raise ValueError(
            "Choose a local catalog or explicitly enable web metadata requests"
        )
    subset = jobs[offset : offset + batch]
    groups = {}
    for i, job in enumerate(subset):
        if (
            not isinstance(job, dict)
            or job.get("kind") not in KINDS
            or type(job.get("beat")) is not int
            or job["beat"] < 0
            or not isinstance(job.get("text"), str)
            or not 0 < len(job["text"].strip()) <= 500
            or not isinstance(job.get("entities", []), list)
            or any(not isinstance(e, str) for e in job.get("entities", []))
        ):
            raise ValueError(f"Invalid job at index {offset + i}")
        key = (job["kind"], " ".join(job["text"].split()))
        groups.setdefault(key, [])
    errors, disabled = [], set()
    if catalog:
        db_uri = Path(catalog).resolve().as_uri() + "?mode=ro"
        with closing(sqlite3.connect(db_uri, uri=True)) as con:
            con.execute("PRAGMA query_only=ON")
            if con.execute("PRAGMA application_id").fetchone()[0] != APP_ID:
                raise ValueError("Not a CineCore discovery catalog")
            for (kind, query), rows in groups.items():
                rows.extend(local_search(con, kind, query, limit))
    count = 0
    deferred = 0
    if online:
        # Fairness across beats before a second provider gets the same job.
        for depth in range(max(map(len, PROVIDERS.values()))):
            for (kind, query), rows in groups.items():
                if depth >= len(PROVIDERS[kind]):
                    continue
                provider = PROVIDERS[kind][depth]
                if count >= max_requests or provider in disabled:
                    deferred += 1
                    continue
                if count:
                    pause(1.1)
                count += 1
                try:
                    payload = fetch(
                        *endpoint(provider, kind, query, min(limit * 2, 20), language)
                    )
                    for item in parse_rows(provider, kind, payload):
                        try:
                            rows.append(normalize({"kind": kind, **item}, provider))
                        except ValueError:
                            continue
                except (
                    KeyError,
                    TypeError,
                    AttributeError,
                    ValueError,
                    OSError,
                    RuntimeError,
                    http.client.HTTPException,
                ) as exc:
                    errors.append({"provider": provider, "reason": str(exc)[:140]})
                    disabled.add(provider)
    results = []
    unique = set()
    for i, job in enumerate(subset):
        rows = groups[(job["kind"], " ".join(job["text"].split()))]
        picks = ranked(rows, job, limit)
        unique.update(p["url"] for p in picks)
        results.append(
            {
                "job": offset + i,
                "beat": job["beat"],
                "kind": job["kind"],
                "text": job["text"],
                "scope": job.get("scope", ""),
                "phase": job.get("phase", ""),
                "candidates": picks,
            }
        )
    end = offset + len(subset)
    return {
        "schema": 1,
        "jobs": len(results),
        "requests": count,
        "deferred_requests": deferred,
        "next_offset": end if end < len(jobs) else None,
        "unique_urls": len(unique),
        "provider_errors": errors,
        "results": results,
        "auto_approved": 0,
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
    search.add_argument("--max-requests", type=int, default=12)
    search.add_argument("--offset", type=int, default=0)
    search.add_argument("--batch", type=int, default=32)
    search.add_argument("--limit", type=int, default=8)
    a = parser.parse_args()
    if a.cmd == "index":
        summary = create_catalog(a.input, a.catalog)
    else:
        if a.out.exists():
            raise ValueError("Use a new discovery path")
        raw = a.plan.read_text(encoding="utf-8-sig")
        data = discover(
            json.loads(raw),
            catalog=a.catalog,
            online=a.online,
            language=a.language,
            max_requests=a.max_requests,
            offset=a.offset,
            limit=a.limit,
            batch=a.batch,
        )
        data["plan_sha256"] = hashlib.sha256(raw.encode()).hexdigest()
        a.out.parent.mkdir(parents=True, exist_ok=True)
        with a.out.open("x", encoding="utf-8") as f:
            json.dump(data, f, ensure_ascii=False, indent=2)
        summary = {k: v for k, v in data.items() if k != "results"}
        summary["out"] = str(a.out)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == "__main__":
    main()

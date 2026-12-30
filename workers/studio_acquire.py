"""Materialize individually cleared videos or index authorized local clips in place.

Discovery is untrusted. Only the reviewed id and original public landing page
can select an item. Resolve the media through the provider's own API. Never
invent an observation, a picture classification or a rights decision.
"""
from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import re
from pathlib import Path
from urllib.parse import quote, unquote, urljoin, urlsplit

if __package__:
    from . import media_extractor as media
    from .studio_research import get_json, youtube_metadata
else:
    import media_extractor as media
    from studio_research import get_json, youtube_metadata

MIB = 1024**2
PROVIDERS = {
    "archive.org": "/details/",
    "commons.wikimedia.org": "/wiki/File:",
    "images.nasa.gov": "/details/",
}


def landing(origin):
    youtube = re.fullmatch(r"https://www\.youtube\.com/watch\?v=([A-Za-z0-9_-]{11})", origin)
    if youtube:
        return "www.youtube.com", youtube[1]
    u = urlsplit(origin)
    prefix = PROVIDERS.get(u.netloc)
    if (u.scheme != "https" or not prefix or not u.path.startswith(prefix)
            or u.query or u.fragment or any(ord(c) < 32 for c in origin)):
        raise ValueError("Unsupported landing page. Use an authorized local file instead.")
    key = unquote(u.path[len(prefix):], errors="strict")
    if (not key or key in {".", ".."} or len(key) > 512 or re.search(r"[/\\%\x00-\x1f]", key)):
        raise ValueError("Invalid provider identifier")
    return u.netloc, key


def reviewed_picks(discovery, picks):
    queue = discovery.get("video_queue") if isinstance(discovery, dict) else None
    if not isinstance(queue, list) or not isinstance(picks, list) or not 1 <= len(picks) <= 128:
        raise ValueError("Expected discovery.video_queue and 1 to 128 reviewed picks")
    candidates = {}
    for rows in (queue, discovery.get("inspect_only_queue", [])):
        if not isinstance(rows, list):
            raise ValueError("Expected a discovery list")
        index = {r["id"]: r for r in rows if isinstance(r, dict) and isinstance(r.get("id"), str)}
        if len(index) != len(rows):
            raise ValueError("Invalid or duplicate discovery id")
        for key, row in index.items():
            if key in candidates and row.get("origin") != candidates[key].get("origin"):
                raise ValueError("Conflicting discovery origin")
            beats = row.get("beats", [])
            if not isinstance(beats, list) or any(type(b) is not int or b < 0 for b in beats):
                raise ValueError("Invalid discovery beat list")
            entry = candidates.setdefault(key, dict(row, beats=[]))
            entry["beats"] = sorted(set(entry["beats"]).union(beats))
    selected = {}
    for pick in picks:
        if not isinstance(pick, dict):
            raise ValueError("Expected an object for each pick")
        key, origin = pick.get("id"), pick.get("origin")
        if (not isinstance(key, str) or not isinstance(origin, str) or key in selected
                or key not in candidates or candidates[key].get("origin") != origin
                or key != hashlib.sha256(("video\n" + origin).encode()).hexdigest()[:24]):
            raise ValueError("Duplicate pick or id/origin mismatch with discovery")
        rights = pick.get("rights")
        if (not isinstance(rights, dict)
                or rights.get("status") not in ("owned", "licensed", "approved", "public_domain")
                or rights.get("reviewer") not in ("agent", "user")
                or not isinstance(rights.get("basis"), str) or not rights["basis"].strip()
                or not isinstance(rights.get("attribution", ""), str)
                or set(rights) - {"status", "basis", "reviewer", "attribution"}):
            raise ValueError(f"{key} requires cleared rights, basis and reviewer (user or agent)")
        if "media_url" in pick:
            raise ValueError("Do not supply a media_url. Use the reviewed landing page.")
        row = candidates[key]
        beats = row.get("beats", [])
        selected[key] = dict(id=key, origin=origin, rights=rights, beats=beats, video_only=pick.get("video_only") is True,
                             title=str(row.get("title") or key)[:360], file=pick.get("file"))
    # Preserve the actual match against a timed query, not just a queue label.
    # Only store hashes of terms. Never copy an entire search into every batch.
    results = discovery.get("results", [])
    if not isinstance(results, list) or any(not isinstance(r, dict) for r in results):
        raise ValueError("Invalid discovery results")
    # A result can aggregate many search angles. Match the original job
    # against a real response before crediting a public lookup for it.
    responses = set()
    cache = discovery.get("web_cache", [])
    if not isinstance(cache, list):
        raise ValueError("Invalid discovery response cache")
    for record in cache:
        if (not isinstance(record, dict) or not isinstance(record.get("provider"), str)
                or not isinstance(record.get("rows"), list)):
            raise ValueError("Invalid discovery response")
        jobs = record.get("source_jobs", [record.get("job")])
        if not isinstance(jobs, list) or any(type(j) is not int or j < 0 for j in jobs):
            raise ValueError("Invalid discovery response jobs")
        for item in record["rows"]:
            if not isinstance(item, dict) or not isinstance(item.get("id"), str):
                raise ValueError("Invalid discovery response row")
            row = selected.get(item["id"])
            if row and row["origin"] == item.get("url") and item.get("provider") == record["provider"]:
                responses.update((j, record["provider"], row["id"]) for j in jobs)
    for result in results:
        if result.get("kind") != "video":
            continue
        beat, start, end = (result.get(k) for k in ("beat", "start_ms", "end_ms"))
        query = result.get("text")
        if (any(type(v) is not int for v in (beat, start, end)) or not 0 <= start < end <= 14_400_000
                or not isinstance(query, str) or not query.strip()):
            continue
        term = " ".join(query.casefold().split())
        succeeded = result.get("providers_succeeded", [])
        for field in ("candidates", "inspect_only"):
            hits = result.get(field, [])
            if not isinstance(hits, list) or not isinstance(succeeded, list):
                raise ValueError("Invalid discovery candidates")
            for hit in hits:
                if not isinstance(hit, dict) or not isinstance(hit.get("id"), str):
                    raise ValueError("Invalid discovery candidate")
                row = selected.get(hit["id"])
                if not row or hit.get("url") != row["origin"] or beat not in row["beats"]:
                    continue
                provider = hit.get("provider")
                if provider == "catalog":
                    if not discovery.get("catalog_lookups"):
                        continue
                elif (not isinstance(provider, str) or provider not in succeeded or type(result.get("job")) is not int
                      or (result["job"], provider, row["id"]) not in responses):
                    continue
                row.setdefault("search", []).append(dict(
                    beat=beat, start_ms=start, end_ms=end, inspect_only=field == "inspect_only",
                    query_sha256=hashlib.sha256(term.encode()).hexdigest()))
    return list(selected.values())


def resolve(row, limit, fetch=get_json):
    """Look up the media for this item only. Never follow user-supplied download links."""
    host, key = landing(row["origin"])
    if host == "www.youtube.com":
        if not row.get("video_only"):
            raise ValueError("Use an authorized local copy or explicitly approve a video-only download with video_only=true")
        # Resolve one public, non-live, unprotected picture stream. No audio
        # fallback, browser session, custom URL, playlist or signed URL on disk.
        entry, = youtube_metadata(
            "--no-playlist", "-f", f"bestvideo[protocol=https][acodec=none][ext=mp4][height<=1080][filesize<={limit}]",
            "--print", "%(.{id,availability,has_drm,live_status,acodec,filesize,url})j", "--", row["origin"])
        if (entry["id"] != key or entry["availability"] != "public" or entry["has_drm"] is not False
                or entry["live_status"] not in ("not_live", "was_live") or entry["acodec"] != "none"
                or not 0 < entry["filesize"] <= limit):
            raise ValueError("No eligible public video-only stream")
        return entry["url"]
    if row.get("video_only"):
        raise ValueError("Video-only selection is supported for YouTube only")
    escaped = quote(key, safe="")
    if host == "archive.org":
        result = fetch(host, "/metadata/" + escaped, {})
        if result.get("metadata", {}).get("identifier") != key:
            raise ValueError("Archive identifier mismatch")
        files = [f for f in result["files"] if not f.get("private")
                 and Path(f["name"]).suffix.lower() in media.VIDEO
                 and not re.search(r"[/\\%\x00-\x1f]", f["name"])]
        if row.get("file"):
            files = [f for f in files if f["name"] == row["file"]]
        elif len({f.get("original") or f["name"] for f in files}) > 1:
            raise ValueError("Multiple Archive films. Set file to an exact reviewed filename.")
        files = [f for f in files if 0 < int(f.get("size") or 0) <= limit]
        if not files:
            raise ValueError("No public video fits the item, filename and remaining budget")
        best = max(files, key=lambda f: (int(f.get("height") or 0), int(f["size"])))
        return f"https://archive.org/download/{escaped}/" + quote(best["name"], safe="")
    if host == "commons.wikimedia.org":
        query = {"action": "query", "format": "json", "formatversion": 2,
                 "titles": "File:" + key, "prop": "imageinfo", "iiprop": "url|mediatype|size"}
        entry = fetch(host, "/w/api.php", query)["query"]["pages"][0]
        info = entry["imageinfo"][0]
        if (entry["title"].replace(" ", "_") != "File:" + key.replace(" ", "_")
                or info["mediatype"] != "VIDEO" or not 0 < int(info["size"]) <= limit):
            raise ValueError("No matching Commons video within budget")
        return info["url"]
    items = fetch("images-api.nasa.gov", "/asset/" + escaped, {})["collection"]["items"]
    # Some NASA manifests still list http URLs. Only use HTTPS on the NASA CDN.
    for suffix in ("~large.mp4", "~orig.mp4", "~medium.mp4", "~small.mp4"):
        for item in items:
            u = urlsplit(item["href"])
            if (u.scheme in {"http", "https"} and u.netloc == "images-assets.nasa.gov"
                    and unquote(u.path) == f"/video/{key}/{key}{suffix}"):
                return "https://" + u.netloc + u.path
    raise ValueError("No matching NASA MP4 rendition")


def media_endpoint(url, origin, original_name=None):
    """Check every hop, including redirects to Archive's storage mirrors."""
    host, key = landing(origin)
    u = urlsplit(url)
    if host == "www.youtube.com":
        if (u.scheme != "https" or not re.fullmatch(r"[a-z0-9-]+\.googlevideo\.com", u.netloc)
                or u.path != "/videoplayback" or u.fragment or not u.query or not url.isascii()
                or any(ord(c) < 33 or ord(c) == 127 for c in url)):
            raise ValueError("Unexpected YouTube media endpoint")
        return u
    path = unquote(u.path, errors="strict")
    if (u.scheme != "https" or u.query or u.fragment or re.search(r"[\\%\x00-\x1f]", path)
            or any(c in (".", "..") for c in path.split("/"))
            or Path(path).suffix.lower() not in media.VIDEO
            or (original_name and path.split("/")[-1] != original_name)):
        raise ValueError("Unexpected video URL or redirect")
    if host == "archive.org":
        ok = (re.fullmatch(r"(?:[a-z0-9-]+\.)?archive\.org", u.netloc)
              and re.fullmatch(r"/(?:download|\d+/items|items)/" + re.escape(key) + "/[^/]+", path))
    elif host == "images.nasa.gov":
        ok = (u.netloc == "images-assets.nasa.gov" and
              re.fullmatch("/video/" + re.escape(key) + "/" + re.escape(key) + r"~\w+\.mp4", path))
    else:
        ok = (u.netloc == "upload.wikimedia.org" and path.startswith("/wikipedia/commons/")
              and path.split("/")[-1].replace(" ", "_") == key.replace(" ", "_"))
    if not ok:
        raise ValueError("Video host or item differs from reviewed provider")
    return u


def download(url, origin, target, budget, per_file):
    first_name = unquote(urlsplit(url).path).split("/")[-1]
    for _ in range(4):
        u = media_endpoint(url, origin, first_name)
        conn = http.client.HTTPSConnection(u.netloc, timeout=30)
        try:
            conn.request("GET", u.path + ("?" + u.query if u.query else ""), headers={
                "User-Agent": "CineCore/0.10.0 (+https://github.com/bababyVN/CineCore)",
                "Accept-Encoding": "identity",
            })
            response = conn.getresponse()
            if response.status in (301, 302, 303, 307, 308):
                url = urljoin(url, response.getheader("Location") or "")
                continue
            if response.status != 200:
                raise ValueError(f"Video HTTP {response.status}")
            length = int(response.getheader("Content-Length") or 0)
            if length <= 0 or length > min(per_file, budget["remaining"]):
                raise ValueError("Missing video length or transfer exceeds budget")
            if "text/" in response.getheader("Content-Type", "").lower():
                raise ValueError("Provider returned a page instead of a video")
            with target.open("xb") as out:
                remaining = length
                while remaining:
                    chunk = response.read(min(remaining, MIB))
                    if not chunk:
                        raise ValueError("Incomplete video transfer")
                    budget["remaining"] -= len(chunk)
                    remaining -= len(chunk)
                    out.write(chunk)
            return
        finally:
            conn.close()
    raise ValueError("Too many media redirects")


def local_files(folder):
    root = folder.resolve(strict=True)
    if not root.is_dir() or str(root).startswith(("//", "\\\\")):
        raise ValueError("Expected a local video directory")
    for path in sorted(root.rglob("*")):
        if (path.suffix.lower() not in media.VIDEO or path.is_symlink() or not path.is_file()
                or not path.resolve().is_relative_to(root)
                or any(p in media.SKIP_PARTS for p in path.relative_to(root).parts)
                # A downloader's partial file can have a valid container header
                # and a plausible duration while its tail is corrupt. Never
                # register it as footage. It must be completed and renamed by
                # the acquisition step first.
                or path.name.casefold().endswith((".partial", ".part", ".tmp"))
                or any(t in path.name.casefold() for t in (".tmp.", ".partial.", ".part."))):
            continue
        yield {"path": path, "origin": path.as_uri(), "title": path.stem, "beats": [],
               "rights": {"status": "unknown"}}


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def acquire(out_dir, *, local_dir=None, online=False, discovery=None, picks=None,
            max_file_mib=512, max_total_mib=2048):
    if (bool(online) == bool(local_dir) or bool(discovery) != bool(picks)
            or online and not discovery):
        raise ValueError("Choose --local-dir or --online. Supply discovery and picks together, required online.")
    if not 1 <= max_file_mib <= 2048 or not 1 <= max_total_mib <= 8192:
        raise ValueError("Invalid transfer limits")
    out = out_dir.resolve()
    if out.exists():
        raise ValueError("Choose a fresh acquisition directory")
    report = load(discovery) if discovery else {}
    rows = (reviewed_picks(report, load(picks)) if discovery
            else list(local_files(local_dir)))
    if local_dir and discovery:
        # A reviewed landing page can also be bound to an authorized local
        # copy. The untrusted pick can only name a file in the scanned folder.
        files = {item["path"].relative_to(local_dir.resolve()).as_posix(): item["path"]
                 for item in local_files(local_dir)}
        for row in rows:
            name = row["file"]
            if not isinstance(name, str) or name not in files:
                raise ValueError("Use a unique relative video file under --local-dir for each pick")
            row["path"] = files.pop(name)
    out.mkdir(parents=True)
    if online:
        (out / "media").mkdir()
    else:
        (out / "media-index.json").unlink(missing_ok=True)
    budget = {"remaining": max_total_mib * MIB}
    accepted, rejected, duplicates = [], [], []
    sources, bindings, atoms, inspected = [], {}, [], {}
    for row in rows:
        origin = row["origin"]
        temporary = None
        try:
            if online:
                limit = min(max_file_mib * MIB, budget["remaining"])
                if not limit:
                    raise ValueError("Batch media budget exhausted")
                url = resolve(row, limit)
                endpoint = media_endpoint(url, origin)
                suffix = ".mp4" if row["video_only"] else Path(endpoint.path).suffix.lower()
                path = out / "media" / (row["id"] + suffix)
                temporary = path.with_suffix(".part")
                download(url, origin, temporary, budget, limit)
            else:
                path = row["path"]
            candidate = temporary or path
            probe = media._probe(candidate)
            if online and row["video_only"] and any(s.get("codec_type") == "audio" for s in probe["streams"]):
                raise ValueError("Unexpected audio stream in a video-only pick")
            stream = media.video_stream(probe)
            if not stream:
                raise ValueError("No usable timed video stream")
            width, height = int(stream.get("width") or 0), int(stream.get("height") or 0)
            if min(width, height) < 240:
                raise ValueError("Video dimensions unknown or short side below 240 px")
            digest = media.sha256(candidate)
            sid = "clip_" + digest[:24]
            if sid in bindings:
                duplicates.append({"origin": origin, "duplicate_of": sid, "beats": row["beats"]})
                continue
            size = candidate.stat().st_size
            if not size:
                raise ValueError("Empty source file")
            if temporary:
                temporary.rename(path)
            inspected[path] = digest, probe
            uri = str(path)
            bindings[sid] = {"uri": uri, "origin": origin, "rights": row["rights"], "sha256": digest}
            length = probe["duration_ms"]
            sources.append({"id": sid, "title": row["title"], "path": uri, "phase": "now",
                            "source_url": origin, "page_url": origin,
                            "origin_packs": [f"beat_{b}" for b in row["beats"]]})
            # The initial atom spans the entire file. It supplies a source clock,
            # never evidence for a proposition, action, identity or dialogue.
            atoms.append({"atom_id": sid + "_full", "source_id": sid, "source_title": row["title"],
                          "uri": uri, "kind": "video", "phase": "now", "start_ms": 0,
                          "end_ms": length, "width": width, "height": height, "observations": []})
            accepted.append({"id": sid, "candidate_id": row.get("id"), "origin": origin, "uri": uri,
                             "beats": row["beats"], "search": row.get("search", []), "sha256": digest, "bytes": size,
                             "duration_ms": length, "width": width, "height": height,
                             "low_resolution": min(width, height) < 540,
                             "rights": row["rights"], "needs_trim_review": True})
        except (ValueError, TypeError, KeyError, IndexError, AttributeError, OverflowError,
                OSError, RuntimeError, http.client.HTTPException) as exc:
            rejected.append({"origin": origin, "beats": row["beats"], "reason": str(exc)[:240]})
        finally:
            if temporary:
                temporary.unlink(missing_ok=True)

    attempted = {row.get("id") for row in rows}
    missing = {b for row in rejected + duplicates for b in row["beats"]}
    replacements = {b: [] for b in sorted(missing)}
    for field in ("video_queue", "inspect_only_queue"):
        for lead in report.get(field, []):
            if lead["id"] in attempted:
                continue
            for beat in lead.get("beats", []):
                if beat in replacements and len(replacements[beat]) < 5 and lead["id"] not in replacements[beat]:
                    replacements[beat].append(lead["id"])
    retry = [dict(beat=b, action="REVIEW_OTHER_PICKS" if ids else "SEARCH", candidate_ids=ids)
             for b, ids in replacements.items()]
    summary = {
        "schema": 1, "mode": "online_approved" if online else "local",
        "out_dir": str(out), "receipt": str(out / "receipt.json"),
        "registered_videos": len(accepted), "materialized": len(accepted),
        "downloaded": len(accepted) if online else 0,
        "transfer_bytes": max_total_mib * MIB - budget["remaining"],
        "duplicate_count": len(duplicates), "rejected_count": len(rejected),
        "retry_count": len(retry), "retry": retry[:12],
        "video_seconds": sum(s["duration_ms"] for s in accepted) / 1000,
        "rights_pending": sum(s["rights"]["status"] == "unknown" for s in accepted),
        "verified_trims": 0, "rights_auto_approved": 0,
        "next": ("Resolve receipt.json retry first. Review replacement rights individually or change the search. "
                 "Keep successful files. Do not borrow a different beat's video." if retry else
                 "Add this project-relative directory to studio.json footage_batches. "
                 "Review bindings.json rights, inspect exact clips, record observations, then studio-plan."
                 if accepted else
                 "No usable video. Inspect receipt.json, retry a different source or supply local footage."),
    }
    media_root = out / "media" if online else Path(local_dir).resolve()
    index = media.extract(media_root, out / "media-index.json", inspected=inspected)
    summary["inventory"] = index["inventory"]
    media._write(out / "sources.json", {"topic": "Studio acquisition", "sources": sources})
    media._write(out / "bindings.json", bindings)
    media._write(out / "vault.json", {"topic": "Unreviewed Studio clips", "model_id": "none", "atoms": atoms})
    media._write(out / "receipt.json", {**summary, "sources": accepted, "retry": retry,
                                        "duplicates": duplicates, "rejected": rejected})
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local-dir", type=Path)
    parser.add_argument("--discovery", type=Path)
    parser.add_argument("--picks", type=Path)
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--max-file-mib", type=int, default=512)
    parser.add_argument("--max-total-mib", type=int, default=2048)
    args = parser.parse_args()
    try:
        result = acquire(**vars(args))
    except (ValueError, OSError) as exc:
        parser.error(str(exc))
    print(json.dumps(result, ensure_ascii=False))
    return 0 if result["registered_videos"] else 1


if __name__ == "__main__":
    raise SystemExit(main())

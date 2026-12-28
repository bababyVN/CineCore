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
    from .studio_research import get_json
else:
    import media_extractor as media
    from studio_research import get_json

MIB = 1024**2
PROVIDERS = {
    "archive.org": "/details/",
    "commons.wikimedia.org": "/wiki/File:",
    "images.nasa.gov": "/details/",
}


def landing(origin):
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
    candidates = {r["id"]: r for r in queue if isinstance(r, dict) and isinstance(r.get("id"), str)}
    if len(candidates) != len(queue):
        raise ValueError("Invalid or duplicate discovery id")
    selected = {}
    for pick in picks:
        if not isinstance(pick, dict):
            raise ValueError("Expected an object for each pick")
        key, origin = pick.get("id"), pick.get("origin")
        if (not isinstance(key, str) or not isinstance(origin, str) or key in selected
                or key not in candidates or candidates[key].get("origin") != origin
                or key != hashlib.sha256(("video\n" + origin).encode()).hexdigest()[:24]):
            raise ValueError("Duplicate pick or id/origin mismatch with discovery.video_queue")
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
        if not isinstance(beats, list) or any(type(b) is not int or b < 0 for b in beats):
            raise ValueError("Invalid discovery beat list")
        selected[key] = dict(id=key, origin=origin, rights=rights, beats=beats,
                             title=str(row.get("title") or key)[:360], file=pick.get("file"))
    return list(selected.values())


def resolve(row, limit, fetch=get_json):
    """Look up the media for this item only. Never follow user-supplied download links."""
    host, key = landing(row["origin"])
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
            conn.request("GET", u.path, headers={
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
                or ".partial." in path.name.casefold()
                or ".part." in path.name.casefold()):
            continue
        yield {"path": path, "origin": path.as_uri(), "title": path.stem, "beats": [],
               "rights": {"status": "unknown"}}


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def acquire(out_dir, *, local_dir=None, online=False, discovery=None, picks=None,
            max_file_mib=512, max_total_mib=2048):
    if (online and (local_dir or not discovery or not picks)
            or not online and (not local_dir or discovery or picks)):
        raise ValueError("Use --local-dir alone or --online with --discovery and --picks")
    if not 1 <= max_file_mib <= 2048 or not 1 <= max_total_mib <= 8192:
        raise ValueError("Invalid transfer limits")
    out = out_dir.resolve()
    if out.exists():
        raise ValueError("Choose a fresh acquisition directory")
    rows = (reviewed_picks(load(discovery), load(picks)) if online
            else list(local_files(local_dir)))
    out.mkdir(parents=True)
    if online:
        (out / "media").mkdir()
    else:
        (out / "media-index.json").unlink(missing_ok=True)
    budget = {"remaining": max_total_mib * MIB}
    accepted, rejected, duplicates = [], [], []
    sources, bindings, atoms = [], {}, []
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
                suffix = Path(endpoint.path).suffix.lower()
                path = out / "media" / (row["id"] + suffix)
                temporary = path.with_suffix(".part")
                download(url, origin, temporary, budget, limit)
            else:
                path = row["path"]
            candidate = temporary or path
            probe = media._probe(candidate)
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
                             "beats": row["beats"], "sha256": digest, "bytes": size,
                             "duration_ms": length, "width": width, "height": height,
                             "low_resolution": min(width, height) < 540,
                             "rights": row["rights"], "needs_trim_review": True})
        except (ValueError, TypeError, KeyError, IndexError, AttributeError, OverflowError,
                OSError, RuntimeError, http.client.HTTPException) as exc:
            rejected.append({"origin": origin, "beats": row["beats"], "reason": str(exc)[:240]})
        finally:
            if temporary:
                temporary.unlink(missing_ok=True)

    summary = {
        "schema": 1, "mode": "online_approved" if online else "local",
        "out_dir": str(out), "receipt": str(out / "receipt.json"),
        "registered_videos": len(accepted), "materialized": len(accepted),
        "downloaded": len(accepted) if online else 0,
        "transfer_bytes": max_total_mib * MIB - budget["remaining"],
        "duplicate_count": len(duplicates), "rejected_count": len(rejected),
        "video_seconds": sum(s["duration_ms"] for s in accepted) / 1000,
        "rights_pending": sum(s["rights"]["status"] == "unknown" for s in accepted),
        "verified_trims": 0, "rights_auto_approved": 0,
        "next": ("Add this project-relative directory to studio.json footage_batches. "
                 "Review bindings.json rights, inspect exact clips, record observations, then studio-plan."
                 if accepted else
                 "No usable video. Inspect receipt.json, retry a different source or supply local footage."),
    }
    media_root = out / "media" if online else Path(local_dir).resolve()
    index = media.extract(media_root, out / "media-index.json")
    summary["inventory"] = index["inventory"]
    media._write(out / "sources.json", {"topic": "Studio acquisition", "sources": sources})
    media._write(out / "bindings.json", bindings)
    media._write(out / "vault.json", {"topic": "Unreviewed Studio clips", "model_id": "none", "atoms": atoms})
    media._write(out / "receipt.json", {**summary, "sources": accepted,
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

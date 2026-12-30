"""Whole-cut checks for repeated pictures and public excerpts. Local, no model required."""
from collections import defaultdict
from urllib.parse import parse_qs, urlsplit
import re


PLATFORMS = ("youtube.com", "youtu.be", "youtube-nocookie.com", "vimeo.com", "tiktok.com",
             "instagram.com", "facebook.com", "fb.watch", "twitter.com", "x.com",
             "bilibili.com", "b23.tv")


def _origin(name, record):
    # A provenance note may include a URL. A free-text credit alone isn't an identity.
    keys = ("origin", "source_origin", "source", "reuse_origin")
    values = [record[k].strip() for k in keys if isinstance(record.get(k), str) and record[k].strip()]
    origin = next((record[k].strip() for k in keys[:2]
                   if isinstance(record.get(k), str) and record[k].strip()), name)
    for value in values:
        for url in re.findall(r"https?://[^\s<>]+", value, re.I):
            parts = urlsplit(url.rstrip(".,)]"))
            host = (parts.hostname or "").removeprefix("www.")
            platform = next((p for p in PLATFORMS if host == p or host.endswith("." + p)), None)
            if not platform:
                if origin == name:
                    origin = url
                continue
            path = parts.path.strip("/")
            if platform in PLATFORMS[:3]:
                vid = parse_qs(parts.query).get("v", [""])[0]
                if platform == "youtu.be":
                    vid = path.split("/")[0]
                elif path.startswith(("shorts/", "live/", "embed/")):
                    vid = path.split("/")[1]
                if vid:
                    return "youtube:" + vid, True
            if platform == "facebook.com" and path == "watch":
                path += "/" + parse_qs(parts.query).get("v", [""])[0]
            if platform == "twitter.com":
                platform = "x.com"
            return platform + "/" + path, True
    return origin, bool(record.get("public_source"))


def validate_plan(data):
    """Protect local and public pictures even when a legacy plan omits the switch."""
    policy = data.get("source_reuse_policy", {})
    if not isinstance(policy, dict):
        raise ValueError("source_reuse_policy must be an object")
    cuts = data.get("cuts", [])
    assets = data.get("assets", {})
    low = float(policy.get("min_seconds", 1))
    high = float(policy.get("max_seconds", 10))
    limit = float(policy.get("max_average_seconds", 5))
    if not (1 <= low <= high <= 10 and 0 < limit <= 5 and policy.get("max_consecutive_from_origin", 1) == 1):
        raise ValueError("source_reuse_policy requires 1-10s segments, <=5s average and no consecutive origin")
    # The legacy switch can extend public limits to local footage, never relax the floor.
    all_public = policy.get("enabled") and policy.get("public_only") is False
    origins = {name: _origin(name, rec) for name, rec in assets.items()}
    scenes, windows, public, durations = {}, defaultdict(list), set(), []
    used = defaultdict(int)
    lengths = {}
    last, unkeyed = None, []
    for i, cut in enumerate(cuts):
        asset = cut["asset"]
        if asset not in assets:
            raise ValueError(f"source_reuse_policy unknown asset at cut {i}")
        record = assets[asset]
        origin, online = origins[asset]
        online = bool(online or all_public)
        end = cuts[i+1]["at"] if i+1 < len(cuts) else data["frames"]
        seconds = (end - cut["at"]) / data["fps"]
        start = cut.get("in_us", 0)
        stop = start + round(seconds * 1_000_000)
        until = cut.get("until_us", stop)
        if start < 0 or stop <= start or until < stop:
            raise ValueError(f"invalid source interval at cut {i}")

        names = []
        for key in ("scene_id", "scene_key"):
            if key in cut:
                value = cut[key]
                if not isinstance(value, str) or not value.strip():
                    raise ValueError(f"invalid {key} at cut {i}")
                names.append(" ".join(value.casefold().split()))
        if not names:
            unkeyed.append(i)
        for scene in dict.fromkeys(names):
            if scene in scenes:
                raise ValueError(f"scene is reused at cuts {scenes[scene]} and {i}: {scene}")
            scenes[scene] = i

        digest = record.get("sha256")
        offset = record.get("source_origin_us", record.get("source_origin_ms", 0))
        if type(offset) is not int or offset < 0:
            raise ValueError(f"invalid source origin offset at cut {i}")
        if "source_origin_us" not in record:
            offset *= 1000
        identities = {("origin", origin)}
        if "reuse_origin" in record:
            mirror = record["reuse_origin"]
            if not isinstance(mirror, str) or not mirror.strip():
                raise ValueError(f"invalid reuse_origin at cut {i}")
            identities.add(("mirror", mirror.strip()))
        for key in identities:
            windows[key].append((start + offset, stop + offset, i, online))
        if digest:
            identities.add(("file", digest))
            windows["file", digest].append((start, stop, i, online))
        if last and (online or last[1]) and identities & last[0]:
            raise ValueError(f"public source origin repeats on adjacent cuts {i-1} and {i}")
        last = identities, online
        if not online:
            continue
        for kind, length in (("segment", seconds), ("interval", (until - start) / 1_000_000)):
            if not low - 1e-6 <= length <= high + 1e-6:
                raise ValueError(f"public source {kind} at cut {i} is {length:.3f}s, expected {low:g}-{high:g}s")
        length = int(record.get("source_duration_us") or float(record.get("duration_ms") or 0) * 1000)
        if length <= 0:
            raise ValueError(f"public source asset {asset} needs an observed source duration")
        if until > length:
            raise ValueError(f"public source interval at cut {i} exceeds the source duration")
        public.add(origin)
        durations.append((stop - start) / 1_000_000)
        used[asset] += stop - start
        lengths[asset] = length

    # Compare in source time, so a flashback into a distinct shot stays legal.
    for spans in windows.values():
        spans.sort()
        for prev, cur in zip(spans, spans[1:]):
            if cur[0] < prev[1] or (cur[0] == prev[1] and (prev[3] or cur[3])):
                raise ValueError(f"contiguous/overlapping source interval at cuts {prev[2]} and {cur[2]}")
    average = sum(durations) / len(durations) if durations else 0.0
    if average > limit + 1e-6:
        raise ValueError(f"public source average is {average:.3f}s, expected <= {limit:g}s")
    coverage = {name: round(n / lengths[name], 6) for name, n in used.items()}
    for name, n in used.items():
        if n >= lengths[name]:
            raise ValueError(f"public source asset {name} cannot be used in full")
    return {
        "enabled": bool(cuts), "checked_cuts": len(durations), "origins": len(public),
        "min_seconds": low, "max_seconds": high, "max_average_seconds": limit,
        "average_seconds": round(average, 6), "source_coverage": coverage, "non_contiguous": True,
        "picture_cuts": len(cuts), "unique_scene_ids": len(scenes), "cuts_without_scene_key": unkeyed,
    }

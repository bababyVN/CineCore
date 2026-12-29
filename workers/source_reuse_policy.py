"""Hard checks for transformative public-video reuse.

The policy is deliberately small. It protects the edit from turning a public
source into a continuous repost while leaving the director free to choose the
actual moments. It is checked before rendering, so every host gets the same
answer.
"""
from __future__ import annotations

from collections import defaultdict
from urllib.parse import urlsplit


DEFAULT_MIN_SECONDS = 5.0
DEFAULT_MAX_SECONDS = 10.0


def _number(value, fallback):
    try:
        return float(value)
    except (TypeError, ValueError):
        return fallback


def _origin(asset_name, record):
    value = record.get("reuse_origin") or record.get("origin") or record.get("source_origin")
    if not isinstance(value, str) or not value.strip():
        value = asset_name
    return value.strip()


def _public_platform(value):
    host = (urlsplit(value).hostname or "").casefold().removeprefix("www.")
    return host in {
        "youtube.com", "youtu.be", "youtube-nocookie.com", "vimeo.com",
        "tiktok.com", "instagram.com", "facebook.com", "fb.watch",
        "twitter.com", "x.com", "bilibili.com", "b23.tv",
    }


def validate_plan(data):
    """Return a JSON-safe report or raise ``ValueError`` for unsafe reuse.

    The check is opt-in at plan level. A plan can also set ``public_only`` to
    apply the rule only to public-platform assets while allowing continuous
    local footage. ``cuts`` are output picture segments, so each selected
    public segment must itself be five to ten seconds long.
    """
    policy = data.get("source_reuse_policy") or {}
    if not isinstance(policy, dict) or not policy.get("enabled"):
        return {"enabled": False, "checked_cuts": 0}
    cuts = data.get("cuts") or []
    assets = data.get("assets") or {}
    min_seconds = _number(policy.get("min_seconds"), DEFAULT_MIN_SECONDS)
    max_seconds = _number(policy.get("max_seconds"), DEFAULT_MAX_SECONDS)
    if not (0 < min_seconds <= max_seconds <= 60):
        raise ValueError("source_reuse_policy needs 0 < min_seconds <= max_seconds <= 60")
    public_only = bool(policy.get("public_only", True))
    max_consecutive = int(policy.get("max_consecutive_from_origin", 1))
    if max_consecutive != 1:
        raise ValueError("source_reuse_policy requires max_consecutive_from_origin=1")
    spans = []
    for i, cut in enumerate(cuts):
        start = int(cut.get("at", -1))
        end = int(cuts[i + 1].get("at", data.get("frames", -1))) if i + 1 < len(cuts) else int(data.get("frames", -1))
        asset = cut.get("asset")
        record = assets.get(asset)
        if not isinstance(record, dict):
            raise ValueError(f"source_reuse_policy unknown asset at cut {i}")
        origin = _origin(str(asset), record)
        applies = not public_only or bool(record.get("public_source")) or _public_platform(origin)
        if not applies:
            continue
        seconds = (end - start) / float(data["fps"])
        if seconds < min_seconds - 1e-6 or seconds > max_seconds + 1e-6:
            raise ValueError(
                f"public source segment at cut {i} is {seconds:.3f}s, "
                f"expected {min_seconds:g}-{max_seconds:g}s"
            )
        source_start = int(cut.get("in_us", 0))
        source_end = int(cut.get("until_us", source_start + round(seconds * 1_000_000)))
        if source_end <= source_start:
            raise ValueError(f"source_reuse_policy invalid source interval at cut {i}")
        source_seconds = (source_end - source_start) / 1_000_000.0
        if source_seconds < min_seconds - 1e-6 or source_seconds > max_seconds + 1e-6:
            raise ValueError(
                f"public source interval at cut {i} is {source_seconds:.3f}s, "
                f"expected {min_seconds:g}-{max_seconds:g}s"
            )
        spans.append((i, origin, source_start, source_end))
    previous = None
    last_by_origin = defaultdict(list)
    for i, origin, source_start, source_end in spans:
        if previous is not None and previous[1] == origin:
            raise ValueError(
                f"public source origin repeats on adjacent cuts {previous[0]} and {i}"
            )
        prior = last_by_origin[origin]
        if prior and source_start <= prior[-1][3]:
            raise ValueError(
                f"public source origin reuses a contiguous/overlapping interval at cut {i}"
            )
        last_by_origin[origin].append((i, origin, source_start, source_end))
        previous = (i, origin, source_start, source_end)
    return {
        "enabled": True,
        "checked_cuts": len(spans),
        "origins": len(last_by_origin),
        "min_seconds": min_seconds,
        "max_seconds": max_seconds,
        "non_contiguous": True,
    }

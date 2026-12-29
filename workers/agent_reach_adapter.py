"""Optional local adapter for Panniantong/agent-reach.

Agent Reach handles channel reach, subtitles and bounded JSON envelopes. It is
kept outside CineCore's editorial engine. CineCore still owns frame inspection,
rights decisions and exact trims.
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import time
from pathlib import Path
from urllib.parse import urlsplit


def _binary():
    return os.environ.get("AGENT_REACH_BIN") or shutil.which("agent-reach")


def _safe_url(value):
    part = urlsplit(str(value or ""))
    if part.scheme not in {"http", "https"} or not part.hostname:
        return ""
    return value


def call(channel, action, args, *, cache_dir=None, timeout=120, ttl_seconds=86_400):
    """Call a local Agent Reach action and preserve its JSON error envelope."""
    exe = _binary()
    if not exe:
        return {"ok": False, "result": None,
                "error": {"code": "NEED_SETUP", "message": "agent-reach executable not found"},
                "hint": "Install the open-source GitHub release locally. Do not use the unrelated PyPI package.",
                "provider": "agent-reach", "cache_hit": False, "requests": 0, "pending": True}
    key = hashlib.sha256(json.dumps([channel, action, args], sort_keys=True).encode()).hexdigest()
    cache = Path(cache_dir) if cache_dir else None
    cached = cache / f"{key}.json" if cache else None
    if cached and cached.is_file() and time.time() - cached.stat().st_mtime <= ttl_seconds:
        payload = json.loads(cached.read_text(encoding="utf-8"))
        payload.update(cache_hit=True, requests=0, pending=False)
        return payload
    try:
        proc = subprocess.run([exe, channel, action, *map(str, args)], text=True,
                              capture_output=True, timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        return {"ok": False, "result": None,
                "error": {"code": "TIMEOUT", "message": f"agent-reach timed out after {timeout}s"},
                "hint": "Resume the same query after the provider cools down.",
                "provider": "agent-reach", "cache_hit": False, "requests": 1, "pending": True}
    try:
        payload = json.loads(proc.stdout.strip() or "{}")
    except json.JSONDecodeError:
        payload = {"ok": False, "result": None,
                   "error": {"code": "UPSTREAM_BROKEN", "message": proc.stderr.strip()[:300]}}
    payload.setdefault("provider", "agent-reach")
    payload.update(cache_hit=False, requests=1, pending=proc.returncode != 0)
    if cached and payload.get("ok"):
        cache.mkdir(parents=True, exist_ok=True)
        cached.write_text(json.dumps(payload, ensure_ascii=False, sort_keys=True), encoding="utf-8")
    return payload


def youtube_search(query, limit=10, *, cache_dir=None, timeout=120):
    response = call("youtube", "search", [query, "--limit", str(limit)],
                    cache_dir=cache_dir, timeout=timeout)
    if not response.get("ok"):
        return response
    items = []
    for item in response.get("result") or response.get("items") or []:
        url = _safe_url(item.get("url")) if isinstance(item, dict) else ""
        if not url:
            continue
        items.append({
            "kind": "video", "provider": "agent-reach:youtube", "url": url,
            "title": str(item.get("title") or "")[:360],
            "publisher": str(item.get("author") or item.get("channel") or "youtube")[:160],
            "description": str(item.get("text") or "")[:3500],
            "source_type": "youtube", "rights": {"status": "unknown"},
        })
    response["result"] = items
    response["candidate_count"] = len(items)
    return response

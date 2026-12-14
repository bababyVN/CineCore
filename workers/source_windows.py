"""Cue-aware Unicode search, bounded subtitle retrieval and section planning."""
import html
import json
import re
import unicodedata
import urllib.parse
import urllib.request


def words(text):
    return re.findall(r"[^\W_]+(?:['’-][^\W_]+)*", unicodedata.normalize("NFC", text), flags=re.UNICODE)


def select_query(queries, photo, era="", entity=""):
    options = []
    for item in queries or ():
        if isinstance(item, str):
            item = {"q": item}
        if not isinstance(item, dict) or not str(item.get("q") or "").strip():
            continue
        kind = item.get("kind", "")
        if kind and not kind.startswith("photo_" if photo else "video_"):
            continue
        if era and item.get("era") and item["era"].casefold() != era.casefold():
            continue
        if entity and item.get("entity") and item["entity"].casefold() != entity.casefold():
            continue
        options.append(item)
    return max(options, key=lambda q: (bool(q.get("kind")), bool(q.get("era")), str(q["q"]).isascii()), default={})


def clean_query(topic, cue, narration, photo, queries=(), era="", entity=""):
    chosen = select_query(queries, photo, era, entity)
    if chosen:
        return unicodedata.normalize("NFC", " ".join(str(chosen["q"]).split()))[:220]
    raw = re.sub(r"^(Wide exterior shot of|Close-up of|Portrait of|Present day[^:]*:)\s*", "",
                 cue or narration or "", flags=re.IGNORECASE)
    stop = {"with", "from", "that", "this", "into", "their", "candid", "editorial", "style"}
    seen, result = set(), []
    for token in words(entity or topic)[:8] + words(raw):
        key = token.casefold()
        if key not in seen and key not in stop:
            seen.add(key)
            result.append(token)
    return " ".join(result[:18])


def parse_captions(raw, ext):
    if ext == "json3":
        for event in json.loads(raw).get("events", []):
            text = "".join(part.get("utf8", "") for part in event.get("segs", []))
            if text.strip() and "tStartMs" in event:
                yield event["tStartMs"]/1000, text
    else:
        for block in re.split(r"\n\s*\n", raw.replace("\r", "")):
            m = re.search(r"(?m)^(?:(\d+):)?(\d\d):(\d\d)[.,](\d{3})\s+-->[^\n]*\n", block)
            if m:
                h, minute, second, ms = [int(x or 0) for x in m.groups()]
                yield h*3600+minute*60+second+ms/1000, html.unescape(re.sub("<[^>]+>", "", block[m.end():]))


def best_window(lines, query, duration):
    tokens = {t.casefold() for t in words(query) if len(t) >= 2}
    if not tokens or not duration:
        return None
    matches = []
    for start, text in lines:
        if 0 <= start < duration:
            hit = tokens.intersection(t.casefold() for t in words(text))
            if hit:
                matches.append((start, hit))
    matches.sort(key=lambda p: p[0])
    best, center = 0, None
    for i, (t, hits) in enumerate(matches):
        nearby = set(hits)
        for u, other in matches[i+1:i+16]:
            if u > t+12:
                break
            nearby.update(other)
        score = len(nearby) + len(hits)*.25
        if score > best:
            best, center = score, t
    if center is None:
        return None
    lo = max(0., min(duration-30., center-15.))
    return lo, min(duration, lo+30.)


def transcript_window(meta, query, duration):
    if not query.strip() or not duration:
        return None
    for kind in ("subtitles", "automatic_captions"):
        languages = meta.get(kind) or {}
        order = dict.fromkeys([meta.get("language"), "vi", "en", *list(languages)[:2]])
        for lang in order:
            for item in languages.get(lang, []) or []:
                ext = item.get("ext")
                if ext not in ("json3", "vtt"):
                    continue
                try:
                    raw = item.get("data")
                    if not raw:
                        url = item["url"]
                        if urllib.parse.urlparse(url).scheme != "https":
                            continue
                        with urllib.request.urlopen(url, timeout=6) as r:
                            raw = r.read(4_000_000).decode("utf-8-sig")
                    window = best_window(parse_captions(raw, ext), query, duration)
                    if window:
                        return (*window, kind)
                    break
                except (OSError, ValueError, KeyError, TypeError):
                    continue
    chapters = [(c["start_time"], c.get("title", "")) for c in meta.get("chapters") or [] if "start_time" in c]
    window = best_window(chapters, query, duration)
    return (*window, "chapters") if window else None


def section(duration, best, seconds, window=None):
    if seconds <= 0:
        raise ValueError("Clip length must be positive")
    lo, hi = window[:2] if window else (0., duration or seconds)
    length = min(float(seconds), hi-lo)
    return max(lo, min(hi-length, best-length*.35)), length

"""Metadata only. Keep one compact feature direction per trustworthy timestamp."""
from __future__ import annotations

import math


def source_offset_ms(decoded_ms, requested_ms, start_ms, end_ms, fps):
    """Some backends report zero or stale timestamps after a seek. Reject those."""
    if not math.isfinite(decoded_ms) or not math.isfinite(fps) or fps <= 0:
        return None
    actual = round(decoded_ms)
    if not start_ms <= actual < end_ms or abs(actual - requested_ms) > max(50, 1500 / fps):
        return None
    return actual - start_ms


def reaction_offsets(offsets, shot_size):
    """Subdivide trustworthy intervals, at most two extra probes per base interval."""
    if shot_size not in ("CU", "MS"):
        return []
    extra = []
    for a, b in zip(offsets, offsets[1:]):
        if a is None or b is None or b - a < 400:
            continue
        parts = 3 if b - a >= 750 else 2
        extra.extend(a + (b - a) * i // parts for i in range(1, parts))
    return extra[:8]


def pack_samples(offsets, rows):
    """Rows must correspond 1:1 with decoded frames. Never invent missing timestamps."""
    if not offsets or len(rows) != len(offsets):
        return []
    result = []
    for ms, row in zip(offsets, rows):
        if ms is None or ms < 0 or (result and ms <= result[-1]["at_ms"]):
            continue
        peak = max((abs(x) for x in row), default=0.0)
        if peak <= 0 or not all(map(math.isfinite, row)):
            continue
        result.append({"at_ms": ms, "vector": [round(x * 127.0 / peak) for x in row]})
    return result if len(result) >= 3 else []

"""Route only difficult editorial beats to a more expensive mode.

This is deliberately local and deterministic. It consumes a CineCore
studio-plan report and produces a review queue. It never approves a source or
changes a timeline.
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path


ACTION_WORDS = re.compile(r"\b(bị|đánh|giết|rơi|chạy|bắt|trốn|cứu|nổ|khóc|cười|la|đập|mất|chết)\b", re.I)
CAUSE_WORDS = re.compile(r"\b(vì|do|khiến|dẫn đến|sau đó|nhưng|tuy nhiên|để rồi|bởi)\b", re.I)
EMOTION_WORDS = re.compile(r"\b(sợ|đau|hy vọng|tham|hối hận|hoang mang|nức nở|mỉm cười|cô độc|kinh hoàng|xót xa)\b", re.I)


def _score(row: dict) -> tuple[float, list[str]]:
    reasons: list[str] = []
    selected = row.get("selected") or {}
    narration = row.get("narration", "")
    visual = row.get("proposition", "")
    score = 0.0
    confidence = float(selected.get("confidence", 0.0) or 0.0)
    emotion = float(selected.get("emotion", 0.0) or 0.0)
    framing = float(selected.get("framing", 0.0) or 0.0)
    if confidence < 0.86:
        score += 2.0
        reasons.append("low_visual_confidence")
    if emotion < 0.35 and EMOTION_WORDS.search(narration):
        score += 2.0
        reasons.append("emotion_visual_gap")
    if ACTION_WORDS.search(narration) and not ACTION_WORDS.search(visual):
        score += 1.5
        reasons.append("action_visual_gap")
    if CAUSE_WORDS.search(narration):
        score += 1.0
        reasons.append("causal_transition")
    if row.get("review"):
        score += 1.5
        reasons.append("existing_review")
    if row.get("issues"):
        score += 3.0
        reasons.append("existing_issue")
    if len(narration.split()) >= 28:
        score += 0.75
        reasons.append("dense_sentence")
    if framing < 0.7:
        score += 0.5
        reasons.append("weak_framing")
    return score, reasons


def route(report: dict, high_fraction: float = 0.2, low_fraction: float = 0.4) -> dict:
    rows = []
    for row in report.get("decisions", []):
        score, reasons = _score(row)
        rows.append({"beat": row.get("beat"), "score": round(score, 3), "reasons": reasons})
    rows.sort(key=lambda x: (-x["score"], x["beat"] or 0))
    difficult = [r for r in rows if r["score"] >= 2.0]
    # Keep High bounded even if a noisy report marks every beat as difficult.
    cap = max(1, round(len(rows) * max(0.05, min(0.5, high_fraction))))
    high = difficult[:cap]
    high_ids = {r["beat"] for r in high}
    # Low is reserved for clean, local, low-ambiguity beats. A beat with an
    # existing issue or review is never downgraded, even when its numeric
    # score is small. This is the ROI guardrail that prevents cheap mode from
    # hiding a provenance or continuity problem.
    easy = [
        r
        for r in reversed(rows)
        if r["beat"] not in high_ids
        and r["score"] < 1.0
        and not any(reason in r["reasons"] for reason in ("existing_issue", "existing_review"))
    ]
    low_cap = round(len(rows) * max(0.0, min(0.75, low_fraction)))
    low = easy[:low_cap]
    low_ids = {r["beat"] for r in low}
    for r in rows:
        r["recommended_mode"] = (
            "high" if r["beat"] in high_ids else "low" if r["beat"] in low_ids else "medium"
        )
    counts = {
        "high": len(high),
        "medium": len(rows) - len(high) - len(low),
        "low": len(low),
    }
    # Planning estimate only. Local ASR, indexing and rendering are outside
    # this value. It lets the agent compare a routed plan with all-High.
    per_beat = {"high": 24_000_000, "medium": 6_000_000, "low": 1_200_000}
    estimated_tokens = sum(
        counts[mode] * per_beat[mode] / len(rows) for mode in counts
    ) if rows else 0
    all_high = len(rows) * per_beat["high"] / len(rows) if rows else 0
    return {
        "schema": 2,
        "source_status": report.get("status"),
        "total_beats": len(rows),
        "high_beats": counts["high"],
        "medium_beats": counts["medium"],
        "low_beats": counts["low"],
        "high_fraction": round(len(high) / len(rows), 4) if rows else 0.0,
        "low_fraction": round(len(low) / len(rows), 4) if rows else 0.0,
        "estimated_context_tokens": round(estimated_tokens),
        "estimated_all_high_tokens": round(all_high),
        "estimated_token_savings": round(max(0.0, all_high - estimated_tokens)),
        "beats": sorted(rows, key=lambda x: x["beat"] or 0),
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("report", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--high-fraction", type=float, default=0.2)
    ap.add_argument("--low-fraction", type=float, default=0.4)
    args = ap.parse_args()
    report = json.loads(args.report.read_text(encoding="utf-8-sig"))
    result = route(report, args.high_fraction, args.low_fraction)
    text = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.out:
        args.out.write_text(text, encoding="utf-8")
    else:
        print(text)


if __name__ == "__main__":
    main()

"""Route only difficult editorial beats to a more expensive mode.

This is deliberately local and deterministic. It consumes a CineCore
studio-plan report and produces a review queue. It never approves a source or
changes a timeline.
"""

from __future__ import annotations

import argparse
import json
import math
import re
from pathlib import Path

ACTION_WORDS = re.compile(
    r"\b(bị|đánh|giết|rơi|chạy|bắt|trốn|cứu|nổ|khóc|cười|la|đập|mất|chết)\b",
    flags=re.IGNORECASE,
)
CAUSE_WORDS = re.compile(
    r"\b(vì|do|khiến|dẫn đến|sau đó|nhưng|tuy nhiên|để rồi|bởi)\b",
    flags=re.IGNORECASE,
)
EMOTION_WORDS = re.compile(
    r"\b(sợ|đau|hy vọng|tham|hối hận|hoang mang|nức nở|mỉm cười|cô độc|kinh hoàng|xót xa)\b",
    flags=re.IGNORECASE,
)


def _number(value: object, default: float = 0.0) -> float:
    """Read report numbers defensively so one malformed beat cannot stop routing."""
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    return number if math.isfinite(number) else default


def _fraction(value: object, default: float) -> float:
    parsed = _number(value, default)
    return max(0.0, min(1.0, parsed)) if math.isfinite(parsed) else default


def _score(row: dict) -> tuple[float, list[str]]:
    reasons: list[str] = []
    selected = row.get("selected") or {}
    if not isinstance(selected, dict):
        selected = {}
    narration = row.get("narration", "")
    visual = row.get("proposition", "")
    if not isinstance(narration, str):
        narration = str(narration)
    if not isinstance(visual, str):
        visual = str(visual)
    score = 0.0
    confidence = _number(selected.get("confidence"))
    emotion = _number(selected.get("emotion"))
    framing = _number(selected.get("framing"))
    # A reviewed map/stat/quote card is an intentional fallback. It has no
    # selected media atom by design and must not be mistaken for a missing take.
    approved_graphic = bool(row.get("graphic"))
    if not selected and not approved_graphic:
        score += 4.0
        reasons.append("missing_selected_take")
    if confidence < 0.86 and not approved_graphic:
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
    if row.get("pending"):
        score += 0.75
        reasons.append("pending_candidates")
    if selected.get("performance") and emotion < 0.5:
        score += 1.25
        reasons.append("performance_uncertain")
    if len(narration.split()) >= 28:
        score += 0.75
        reasons.append("dense_sentence")
    if framing < 0.7:
        score += 0.5
        reasons.append("weak_framing")
    return score, reasons


def route(
    report: dict,
    high_fraction: float = 0.2,
    low_fraction: float = 0.4,
    escalation_mode: str = "high",
) -> dict:
    if not isinstance(escalation_mode, str):
        raise TypeError("escalation_mode must be high, xhigh or max")
    escalation_mode = escalation_mode.strip().lower().replace("-", "")
    if escalation_mode not in {"high", "xhigh", "max"}:
        raise ValueError("escalation_mode must be high, xhigh or max")
    rows = []
    decisions = report.get("decisions", [])
    if not isinstance(decisions, list):
        raise TypeError("report.decisions must be a list")
    for row in decisions:
        if not isinstance(row, dict):
            raise TypeError("each decision must be an object")
        beat = row.get("beat")
        if isinstance(beat, bool) or not isinstance(beat, int) or beat < 0:
            raise TypeError("beat must be a non-negative integer")
        score, reasons = _score(row)
        rows.append({"beat": beat, "score": round(score, 3), "reasons": reasons})
    rows.sort(key=lambda x: (-x["score"], x["beat"]))
    difficult = [r for r in rows if r["score"] >= 2.0]
    # Keep High bounded even if a noisy report marks every beat as difficult.
    fraction_limit = 1.0 if escalation_mode in {"xhigh", "max"} else 0.5
    requested_high_fraction = _fraction(high_fraction, 0.2)
    requested_low_fraction = _fraction(low_fraction, 0.4)
    cap = round(len(rows) * max(0.05, min(fraction_limit, requested_high_fraction))) if difficult else 0
    if difficult:
        cap = max(1, cap)
    # A critical beat is never silently left in Medium just because a caller
    # chose a small High fraction. The cap remains a useful default for noisy
    # reports, while evidence failures always escalate.
    critical = [r for r in difficult if r["score"] >= 5.0]
    cap = max(cap, len(critical))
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
    low_cap = round(len(rows) * min(0.75, requested_low_fraction))
    low = easy[:low_cap]
    low_ids = {r["beat"] for r in low}
    for r in rows:
        if r["beat"] in high_ids:
            # Max is reserved for critical evidence failures. XHigh is the
            # flagship escalation for ordinary difficult beats. This keeps a
            # broad request from turning every uncertain beat into Max.
            if escalation_mode == "max" and r["score"] >= 5.0:
                mode = "max"
            elif escalation_mode in {"xhigh", "max"}:
                mode = "xhigh"
            else:
                mode = "high"
        else:
            mode = "low" if r["beat"] in low_ids else "medium"
        r["recommended_mode"] = mode
    counts = {
        "max": sum(r["recommended_mode"] == "max" for r in rows),
        "xhigh": sum(r["recommended_mode"] == "xhigh" for r in rows),
        "high": sum(r["recommended_mode"] == "high" for r in rows),
        "medium": sum(r["recommended_mode"] == "medium" for r in rows),
        "low": len(low),
    }
    for r in rows:
        r["risk"] = (
            "critical" if r["score"] >= 5.0
            else "high" if r["score"] >= 2.0
            else "normal" if r["score"] >= 1.0
            else "low"
        )
    # Mode budgets are project-level targets for a 30-minute film. Weight them
    # by the routed beat mix instead of multiplying a project budget by every
    # beat, which would produce impossible multi-billion-token estimates.
    project_budget = {
        "max": 96_000_000,
        "xhigh": 48_000_000,
        "high": 24_000_000,
        "medium": 6_000_000,
        "low": 1_200_000,
    }
    beat_count = len(rows)
    estimated_tokens = (
        round(sum(counts[mode] * project_budget[mode] for mode in counts) / beat_count)
        if beat_count else 0
    )
    all_high = project_budget["high"] if beat_count else 0
    return {
        "schema": 2,
        "source_status": report.get("status"),
        "total_beats": len(rows),
        "max_beats": counts["max"],
        "xhigh_beats": counts["xhigh"],
        "high_beats": counts["high"],
        "escalated_beats": counts["max"] + counts["xhigh"] + counts["high"],
        "medium_beats": counts["medium"],
        "low_beats": counts["low"],
        "high_fraction": round(len(high) / len(rows), 4) if rows else 0.0,
        "low_fraction": round(len(low) / len(rows), 4) if rows else 0.0,
        "estimated_context_tokens": round(estimated_tokens),
        "estimated_all_high_tokens": round(all_high),
        "estimated_token_savings": round(max(0.0, all_high - estimated_tokens)),
        "estimated_token_savings_ratio": round(max(0.0, all_high - estimated_tokens) / all_high, 4) if all_high else 0.0,
        "routing_policy": {
            "local_first": True,
            "high_is_reserved_for": ["critical", "high"],
            "escalation_mode": escalation_mode,
            "max_is_reserved_for": ["critical evidence failures"],
            "issues_never_downgraded": True,
            "all_clean_projects_get_high": False,
            "budget_basis": "project_target_weighted_by_beat_mode",
        },
        "beats": sorted(rows, key=lambda x: x["beat"] or 0),
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("report", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--high-fraction", type=float, default=0.2)
    ap.add_argument("--low-fraction", type=float, default=0.4)
    ap.add_argument("--escalation-mode", choices=("high", "xhigh", "max"), default="high")
    args = ap.parse_args()
    report = json.loads(args.report.read_text(encoding="utf-8-sig"))
    result = route(report, args.high_fraction, args.low_fraction, args.escalation_mode)
    text = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.out:
        args.out.write_text(text, encoding="utf-8")
    else:
        print(text)


if __name__ == "__main__":
    main()

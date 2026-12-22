"""Small dependency-free adapter for agent orchestration.

The Rust Studio planner stores the same policy in each report. This module is
for an agent that needs to decide how much remote context to send before it
calls the planner. Token values are planning targets, not provider billing.
"""

from __future__ import annotations

import argparse
import json
import math
from dataclasses import asdict, dataclass


@dataclass(frozen=True)
class ProductionMode:
    name: str
    target_context_tokens_30m: int
    soft_context_limit_tokens_30m: int
    max_web_queries: int
    candidates_per_beat: int
    alternatives_per_beat: int
    research_passes: int
    critique_passes: int
    emotional_timing_weight: float
    intentional_lead_lag_ms: int
    requires_final_review: bool
    value_of_information_gate: bool


POLICIES = {
    # All modes share the same editorial core.  The mode changes the amount of
    # remote context, candidate alternatives and review work only.  It must not
    # make a Medium cut use a different timing or emotional grammar from Max.
    "max": ProductionMode("max", 96_000_000, 160_000_000, 1_024, 32, 10, 6, 6, 1.2, 900, True, True),
    "xhigh": ProductionMode("xhigh", 48_000_000, 80_000_000, 512, 18, 6, 4, 4, 1.2, 900, True, True),
    "high": ProductionMode("high", 24_000_000, 40_000_000, 256, 12, 4, 3, 3, 1.2, 900, False, False),
    "medium": ProductionMode("medium", 6_000_000, 10_000_000, 96, 6, 2, 2, 2, 1.2, 900, False, False),
    "low": ProductionMode("low", 1_200_000, 2_000_000, 24, 3, 0, 1, 1, 1.2, 900, False, False),
}


def policy(mode: str) -> ProductionMode:
    mode = mode.strip().lower().replace("-", "")
    try:
        return POLICIES[mode]
    except KeyError as exc:
        raise ValueError("mode must be max, xhigh, high, medium or low") from exc


def scaled_budget(mode: str, duration_seconds: float, beat_count: int) -> dict[str, int]:
    """Scale the 30-minute planning budget without pretending cost is linear."""
    if not math.isfinite(duration_seconds) or duration_seconds <= 0:
        raise ValueError("duration_seconds must be positive")
    if beat_count < 1:
        raise ValueError("beat_count must be positive")
    p = policy(mode)
    scale = max(duration_seconds / 1800.0, beat_count / 180.0, 0.25)
    return {
        "target_context_tokens": round(p.target_context_tokens_30m * scale),
        "soft_context_limit_tokens": round(p.soft_context_limit_tokens_30m * scale),
        "max_web_queries": p.max_web_queries,
        "candidate_limit": p.candidates_per_beat,
        "alternative_limit": p.alternatives_per_beat,
        "research_passes": p.research_passes,
        "critique_passes": p.critique_passes,
        "requires_final_review": p.requires_final_review,
        "value_of_information_gate": p.value_of_information_gate,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", nargs="?", default="medium")
    parser.add_argument("--duration-seconds", type=float, default=1800)
    parser.add_argument("--beats", type=int, default=180)
    args = parser.parse_args()
    p = policy(args.mode)
    print(json.dumps({"policy": asdict(p), "budget": scaled_budget(args.mode, args.duration_seconds, args.beats)}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()

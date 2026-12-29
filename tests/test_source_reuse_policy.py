from __future__ import annotations

import pytest

from workers.source_reuse_policy import validate_plan


def plan(cuts, assets=None):
    return {
        "schema": 1, "fps": 10, "frames": 200,
        "source_reuse_policy": {"enabled": True, "public_only": True},
        "assets": assets or {
            "a.mp4": {"origin": "https://www.youtube.com/watch?v=aaaaaaaaaaa"},
            "b.mp4": {"origin": "https://www.youtube.com/watch?v=bbbbbbbbbbb"},
        },
        "cuts": cuts,
    }


def test_public_segments_must_be_five_to_ten_seconds_and_report_origins():
    report = validate_plan(plan([
        {"at": 0, "asset": "a.mp4", "in_us": 0},
        {"at": 60, "asset": "b.mp4", "in_us": 20_000_000},
        {"at": 140, "asset": "a.mp4", "in_us": 40_000_000},
    ]))
    assert report["checked_cuts"] == 3 and report["origins"] == 2


def test_adjacent_public_origin_is_rejected():
    with pytest.raises(ValueError, match="adjacent"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 60, "asset": "a.mp4", "in_us": 20_000_000},
            {"at": 120, "asset": "b.mp4", "in_us": 40_000_000},
        ]))


def test_contiguous_source_intervals_are_rejected_even_after_another_origin():
    with pytest.raises(ValueError, match="contiguous/overlapping"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 60, "asset": "b.mp4", "in_us": 20_000_000},
            {"at": 140, "asset": "a.mp4", "in_us": 6_000_000},
        ]))


def test_disabled_policy_preserves_existing_local_reels():
    assert validate_plan({"schema": 1, "fps": 24, "cuts": [], "assets": {}})["enabled"] is False


def test_explicit_source_until_is_checked_too():
    with pytest.raises(ValueError, match="source interval"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0, "until_us": 11_000_000},
            {"at": 60, "asset": "b.mp4", "in_us": 20_000_000},
        ]))

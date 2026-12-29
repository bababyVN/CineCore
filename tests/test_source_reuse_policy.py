from __future__ import annotations

import pytest

from workers.source_reuse_policy import validate_plan


def plan(cuts, assets=None, frames=100):
    return {
        "schema": 1, "fps": 10, "frames": frames,
        "source_reuse_policy": {"enabled": True, "public_only": True},
        "assets": assets or {
            "a.mp4": {"origin": "https://www.youtube.com/watch?v=aaaaaaaaaaa", "source_duration_us": 100_000_000},
            "b.mp4": {"origin": "https://www.youtube.com/watch?v=bbbbbbbbbbb", "source_duration_us": 100_000_000},
        },
        "cuts": cuts,
    }


def test_public_segments_are_one_to_ten_seconds_and_report_average_and_coverage():
    report = validate_plan(plan([
        {"at": 0, "asset": "a.mp4", "in_us": 0},
        {"at": 20, "asset": "b.mp4", "in_us": 20_000_000},
        {"at": 60, "asset": "a.mp4", "in_us": 40_000_000},
    ]))
    assert report["checked_cuts"] == 3 and report["origins"] == 2
    assert report["average_seconds"] == pytest.approx(3.333333, abs=1e-6)
    assert report["source_coverage"]["a.mp4"] == pytest.approx(0.06, abs=1e-6)


def test_public_segment_over_ten_seconds_is_rejected():
    with pytest.raises(ValueError, match="expected 1-10s"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 101, "asset": "b.mp4", "in_us": 20_000_000},
        ], frames=200))


def test_public_average_over_five_seconds_is_rejected():
    with pytest.raises(ValueError, match="average"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 60, "asset": "b.mp4", "in_us": 20_000_000},
            {"at": 100, "asset": "a.mp4", "in_us": 40_000_000},
        ], frames=200))


def test_adjacent_public_origin_is_rejected():
    with pytest.raises(ValueError, match="adjacent"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 20, "asset": "a.mp4", "in_us": 20_000_000},
            {"at": 40, "asset": "b.mp4", "in_us": 40_000_000},
        ]))


def test_contiguous_source_intervals_are_rejected_even_after_another_origin():
    with pytest.raises(ValueError, match="contiguous/overlapping"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0},
            {"at": 20, "asset": "b.mp4", "in_us": 20_000_000},
            {"at": 40, "asset": "a.mp4", "in_us": 2_000_000},
        ]))


def test_disabled_policy_preserves_existing_local_reels():
    assert validate_plan({"schema": 1, "fps": 24, "cuts": [], "assets": {}})["enabled"] is False


def test_explicit_source_until_is_checked_too():
    with pytest.raises(ValueError, match="source interval"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0, "until_us": 11_000_000},
            {"at": 60, "asset": "b.mp4", "in_us": 20_000_000},
        ]))


def test_a_public_source_cannot_be_consumed_in_full():
    assets = {
        "a.mp4": {"origin": "https://www.youtube.com/watch?v=aaaaaaaaaaa", "source_duration_us": 4_000_000},
    }
    with pytest.raises(ValueError, match="cannot be used in full"):
        validate_plan(plan([{"at": 0, "asset": "a.mp4", "in_us": 0}], assets=assets, frames=40))


def test_public_scene_id_cannot_be_reused_even_with_separate_windows():
    with pytest.raises(ValueError, match="scene is reused"):
        validate_plan(plan([
            {"at": 0, "asset": "a.mp4", "in_us": 0, "scene_id": "bathroom-brush"},
            {"at": 20, "asset": "b.mp4", "in_us": 20_000_000, "scene_id": "office"},
            {"at": 40, "asset": "a.mp4", "in_us": 40_000_000, "scene_id": "bathroom-brush"},
        ]))


def test_unique_scene_ids_are_reported():
    report = validate_plan(plan([
        {"at": 0, "asset": "a.mp4", "in_us": 0, "scene_id": "bathroom"},
        {"at": 20, "asset": "b.mp4", "in_us": 20_000_000, "scene_key": "office"},
    ]))
    assert report["unique_scene_ids"] == 2


def test_public_source_needs_observed_duration_to_enforce_coverage():
    assets = {"a.mp4": {"origin": "https://www.youtube.com/watch?v=aaaaaaaaaaa"}}
    with pytest.raises(ValueError, match="observed source duration"):
        validate_plan(plan([{"at": 0, "asset": "a.mp4", "in_us": 0}], assets=assets, frames=20))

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


@pytest.mark.parametrize("url", ["https://youtu.be/aaaaaaaaaaa?t=19",
                                 "https://m.youtube.com/shorts/aaaaaaaaaaa",
                                 "https://www.youtube-nocookie.com/embed/aaaaaaaaaaa"])
def test_no_switch_needed_and_source_url_cannot_be_hidden_by_a_rename(url):
    data = plan([{"at": 0, "asset": "a.mp4"}, {"at": 20, "asset": "b.mp4", "in_us": 10_000_000}], frames=40)
    data["assets"]["b.mp4"].update(origin="renamed", source="Credit (" + url + ")")
    del data["source_reuse_policy"]
    with pytest.raises(ValueError, match="adjacent"):
        validate_plan(data)
    data["source_reuse_policy"] = {"enabled": False}
    with pytest.raises(ValueError, match="adjacent"):
        validate_plan(data)


def test_reupload_offset_flashback_and_trim_limit_are_distinct():
    data = plan([{"at": 0, "asset": "a.mp4", "until_us": 6_000_000},
                 {"at": 20, "asset": "c.mp4"},
                 {"at": 40, "asset": "b.mp4", "in_us": 2_000_000}], frames=60)
    data["assets"]["c.mp4"] = {"source": "local response"}
    data["assets"]["a.mp4"].update(reuse_origin="master", source_origin_ms=9000)
    data["assets"]["b.mp4"].update(reuse_origin="master", source_origin_us=1_000_000)
    assert validate_plan(data)["average_seconds"] == 2
    data["assets"]["b.mp4"]["source_origin_us"] = 5_000_000
    with pytest.raises(ValueError, match="contiguous/overlapping"):
        validate_plan(data)


def test_same_local_bytes_or_either_action_alias_cannot_repeat_in_minute_twenty():
    data = plan([{"at": 40*i, "asset": str(i), "scene_key": f"action {i}"}
                 for i in range(300)], {str(i): {"sha256": f"{i:064x}"} for i in range(300)}, frames=12000)
    data["cuts"][0]["scene_id"] = "  Waiter  turns "
    assert validate_plan(data)["picture_cuts"] == 300
    data["cuts"][-1]["scene_key"] = "waITER turns"
    with pytest.raises(ValueError, match="scene is reused at cuts 0 and 299"):
        validate_plan(data)
    del data["cuts"][-1]["scene_key"]
    assert validate_plan(data)["cuts_without_scene_key"] == [299]
    data["assets"]["299"]["sha256"] = data["assets"]["0"]["sha256"]
    with pytest.raises(ValueError, match="contiguous/overlapping"):
        validate_plan(data)


@pytest.mark.parametrize("key,value", [("scene_id", " "), ("scene_key", 3), ("scene_id", None)])
def test_invalid_action_keys_are_not_silently_ignored(key, value):
    with pytest.raises(ValueError, match=key):
        validate_plan(plan([{"at": 0, "asset": "a.mp4", key: value}], frames=20))

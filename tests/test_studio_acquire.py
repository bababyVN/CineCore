import json
from pathlib import Path

import pytest

from workers import studio_acquire as acquire


def discovery():
    origin = "https://archive.org/details/sample-film"
    ident = acquire.hashlib.sha256(("video\n" + origin).encode()).hexdigest()[:24]
    return {"video_queue": [{"id": ident, "origin": origin, "title": "sample", "beats": [4]}]}, ident, origin


def test_landing_page_never_becomes_a_download_url():
    data, ident, origin = discovery()
    picks = [{"id": ident, "origin": origin, "rights": {
        "status": "licensed", "basis": "written license", "reviewer": "user"},
        "media_url": "https://example.invalid/clip.mp4"}]
    with pytest.raises(ValueError, match="media_url"):
        acquire.reviewed_picks(data, picks)


def test_pick_must_match_queue_and_cleared_rights():
    data, ident, origin = discovery()
    with pytest.raises(ValueError, match="cleared rights"):
        acquire.reviewed_picks(data, [{"id": ident, "origin": origin,
                                       "rights": {"status": "unknown"}}])
    with pytest.raises(ValueError, match="id/origin"):
        acquire.reviewed_picks(data, [{"id": ident, "origin": "https://archive.org/details/other",
                                       "rights": {"status": "licensed", "basis": "x",
                                                  "reviewer": "user"}}])


def test_empty_local_batch_is_explicit_and_fresh(tmp_path):
    source = tmp_path / "source"
    source.mkdir()
    output = tmp_path / "batch"
    result = acquire.acquire(output, local_dir=source)
    assert result["registered_videos"] == result["materialized"] == 0
    receipt = json.loads((output / "receipt.json").read_text(encoding="utf-8"))
    assert receipt["rejected"] == []
    assert json.loads((output / "media-index.json").read_text(encoding="utf-8"))["inventory"]["needs_video_search"]
    assert "No usable video" in receipt["next"]
    with pytest.raises(ValueError, match="fresh"):
        acquire.acquire(output, local_dir=source)

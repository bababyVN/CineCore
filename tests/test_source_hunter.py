from __future__ import annotations

import sys
from pathlib import Path
from types import SimpleNamespace


def test_video_hunt_keeps_multiple_distinct_candidates(monkeypatch, tmp_path: Path):
    """A broad query must produce a review pool, not only the first hit."""
    from workers import source_hunter

    class FakeYDL:
        def __init__(self, _opts):
            pass

        def __enter__(self):
            return self

        def __exit__(self, *_args):
            return False

        def extract_info(self, _query, download=False):
            assert download is False
            return {"entries": []}

    monkeypatch.setitem(sys.modules, "yt_dlp", SimpleNamespace(YoutubeDL=FakeYDL))
    monkeypatch.setattr(
        source_hunter,
        "search_tmdb_trailers",
        lambda *_args, **_kwargs: [
            {"url": "https://example.test/a", "title": "A"},
            {"url": "https://example.test/b", "title": "B"},
        ],
    )
    monkeypatch.setattr(source_hunter, "search_youtube_api", lambda *_args, **_kwargs: [])
    monkeypatch.setattr(source_hunter, "search_pexels_videos", lambda *_args, **_kwargs: [])
    monkeypatch.setattr(source_hunter, "search_archive_org", lambda *_args, **_kwargs: [])

    def fake_snipe(*, url, dest_mp4, **_kwargs):
        dest_mp4.write_bytes(b"fake video")
        return dest_mp4, {"title": url.rsplit("/", 1)[-1]}

    monkeypatch.setattr(source_hunter, "_snipe_url_to_dest", fake_snipe)
    used = set()
    found = source_hunter.hunt_ytdlp_clip(
        "documentary beat",
        tmp_path,
        used_urls=used,
        max_clips=2,
    )

    assert [row["title"] for row in found] == ["a", "b"]
    assert len(used) == 2
    assert all(Path(row["path"]).is_file() for row in found)


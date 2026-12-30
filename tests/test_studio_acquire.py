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


def test_youtube_needs_separate_video_only_approval_and_fixed_public_stream(monkeypatch):
    origin = "https://www.youtube.com/watch?v=abc_123-XYZ"
    url = "https://example.googlevideo.com/videoplayback?token=fixture"
    meta = dict(id=origin[-11:], url=url, acodec="none", live_status="not_live",
                availability="public", has_drm=False, filesize=1024)
    def resolve(*args):
        assert args[-1] == origin and "[acodec=none]" in args[2]
        return [meta]
    monkeypatch.setattr(acquire, "youtube_metadata", resolve)
    with pytest.raises(ValueError, match="video_only"):
        acquire.resolve({"origin":origin}, 1024)
    pick = dict(origin=origin, video_only=True)
    assert acquire.resolve(pick, 1024) == url
    assert acquire.media_endpoint(url, origin).hostname == "example.googlevideo.com"
    for bad in (url.replace("https", "http"), url.replace(".com/", ".com.invalid/"),
                url.replace("example.", "user@"), url.replace("videoplayback", "other")):
        with pytest.raises(ValueError):
            acquire.media_endpoint(bad, origin)
    for changed in (dict(id="wrong"), dict(acodec="aac"), dict(filesize=1025), dict(has_drm=True),
                    dict(availability="private"), dict(live_status="is_live")):
        monkeypatch.setattr(acquire, "youtube_metadata", lambda *args: [{**meta, **changed}])
        with pytest.raises(ValueError):
            acquire.resolve(pick, 1024)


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


def test_failed_pick_returns_an_untried_lead_for_the_same_beat(tmp_path, monkeypatch):
    data, ident, origin = discovery()
    for name, beat in (("other", 3), ("second", 4)):
        url = "https://archive.org/details/" + name
        key = acquire.hashlib.sha256(("video\n" + url).encode()).hexdigest()[:24]
        data["video_queue"].append(dict(id=key, origin=url, beats=[beat]))
    d, p = tmp_path / "discovery.json", tmp_path / "picks.json"
    d.write_text(json.dumps(data))
    p.write_text(json.dumps([dict(id=ident, origin=origin, rights=dict(
        status="licensed", basis="local test", reviewer="user"))]))
    def unavailable(*args):
        raise ValueError("Video HTTP 403")
    monkeypatch.setattr(acquire, "resolve", unavailable)
    report = acquire.acquire(tmp_path / "batch", online=True, discovery=d, picks=p)
    assert report["retry"] == [dict(beat=4, action="REVIEW_OTHER_PICKS", candidate_ids=[key])]
    assert report["downloaded"] == 0 and report["rejected_count"] == 1


def test_search_evidence_requires_the_right_public_response():
    from workers import studio_research
    def fetch(*args):
        return {"entries": [dict(id="abcdefghij1", title="Autumn walk film")]}
    page = studio_research.discover([dict(beat=15, kind="video", text="Autumn walk film",
        start_ms=840000, end_ms=844000)], online=True, fetch=fetch, max_requests=1)
    lead, = page["video_queue"]
    pick = dict(id=lead["id"], origin=lead["origin"], rights=dict(
        status="approved", basis="fixture", reviewer="user"))
    def proof():
        row, = acquire.reviewed_picks(page, [pick])
        return row.get("search", [])
    assert proof()[0]["beat"] == 15
    entry, = page["web_cache"]
    entry["source_jobs"] = [12]
    assert not proof()
    entry["source_jobs"] = [0]
    entry["rows"].clear()
    assert not proof()
    page["results"][0]["candidates"] = ["invalid"]
    with pytest.raises(ValueError, match="candidate"):
        proof()


def test_private_receipt_allows_its_own_digests_only(tmp_path):
    from workers import studio_find as finder
    path = tmp_path / "receipt.json"
    digest = "a"*64
    cue = (0, None, None, None)
    beats = {4: [(cue, None)]}
    def lookup(rows, key=digest):
        path.write_text(json.dumps(dict(schema=1, mode="local", sources=rows)))
        return finder.source_cues(beats, key, finder.batch_beats(path))
    private = [dict(origin="file:///film", sha256=digest, beats=[], candidate_id=None)]
    assert lookup(private) == {4: [cue]}
    assert not lookup(private, "b"*64) and not lookup([])
    assert not lookup([dict(sha256=digest, beats=[3], candidate_id="source")])
    with pytest.raises(ValueError, match="digest"):
        lookup([dict(sha256="", beats=[])])


def test_reviewed_local_copy_preserves_origin_and_only_indexes_the_bound_file(tmp_path, monkeypatch):
    source = tmp_path / "source"
    source.mkdir()
    for name in ("match.mp4", "unrelated.mp4"):
        (source / name).write_bytes(b"fixture")
    origin = "https://www.youtube.com/watch?v=abc_123-XYZ"
    key = acquire.hashlib.sha256(("video\n" + origin).encode()).hexdigest()[:24]
    link = {"id": key, "origin": origin}
    d, p = tmp_path / "discovery.json", tmp_path / "picks.json"
    d.write_text(json.dumps({"video_queue": [], "inspect_only_queue": [dict(link, beats=[4])]}))
    output = tmp_path / "batch"
    def register(name):
        p.write_text(json.dumps([dict(link, file=name, rights={
            "status": "licensed", "basis": "fixture", "reviewer": "user"})]))
        return acquire.acquire(output, local_dir=source, discovery=d, picks=p)

    for unsafe in ("../other.mp4", "partial.mp4", None, str(source / "match.mp4")):
        with pytest.raises(ValueError, match="relative"):
            register(unsafe)
    calls = []
    def probe(path):
        calls.append(path.name)
        return {"duration_ms": 5000, "streams": [{"codec_type": "video", "height": 540, "width": 960}]}
    monkeypatch.setattr(acquire.media, "_probe", probe)
    result = register("match.mp4")
    assert calls == ["match.mp4"] and result["downloaded"] == result["verified_trims"] == 0
    assert result["registered_videos"] == 1
    row = json.loads((output / "receipt.json").read_text())["sources"][0]
    assert row["beats"] == [4] and row["origin"] == origin and row["needs_trim_review"]

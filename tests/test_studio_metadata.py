"""Pure metadata and mocked provider tests. No decoding, downloads, audio or model inference."""

import json
from pathlib import Path
from unittest import mock

import pytest

from workers import model_policy as policy
from workers import studio_research as research

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "examples" / "studio"


def test_incremental_index_and_passages(tmp_path):
    db = tmp_path / "Tư liệu.sqlite"
    source = FIXTURE / "catalog.jsonl"
    assert research.create_catalog(source, db)["added"] == 5
    assert research.create_catalog(source, db)["unchanged"] == 5
    jobs = [
        {"beat": i, "kind": k, "text": q}
        for i, (k, q) in enumerate(
            [
                ("article", "Mẫu thử nặng 2 kg"),
                ("video", "chìa chạm bàn"),
                ("music", "tense instrumental"),
                ("sfx", "chìa chạm bàn field recording"),
                ("graphic", "Minh họa cân mẫu"),
                ("video", "ngoại ô Tokyo"),
            ]
        )
    ]
    with mock.patch("http.client.HTTPSConnection", side_effect=AssertionError):
        r = research.discover(jobs, catalog=db)
    assert [len(i["candidates"]) for i in r["results"]] == [1, 1, 1, 1, 1, 0]
    assert r["requests"] == r["auto_approved"] == 0
    assert r["unique_urls"] == 5
    p = r["results"][0]["candidates"][0]
    assert p["passage"]["excerpt"].strip() == "Mẫu thử nặng 2000 g."
    assert p["verdict"] == p["passage"]["verdict"] == "unchecked"
    assert p["rights"]["status"] == "unknown"
    assert r["results"][1]["candidates"][0]["needs_trim_review"]
    bad = tmp_path / "bad.jsonl"
    bad.write_text(
        json.dumps({"kind": "video", "url": "https://example.org/1", "title": "Tokyo"})
        + "\n{",
        encoding="utf-8",
    )
    with pytest.raises(ValueError, match="line 2"):
        research.create_catalog(bad, db)
    assert research.create_catalog(source, db)["total"] == 5
    with pytest.raises(ValueError):
        research.discover(jobs)
    assert research.discover(jobs, catalog=db, batch=2)["next_offset"] == 2


def test_sweep_visits_all_reviewed_batches_and_reports_missing(tmp_path):
    db = tmp_path / "catalog.sqlite"
    research.create_catalog(FIXTURE / "catalog.jsonl", db)
    jobs = [
        {"beat": i, "kind": "video", "text": text, "chapter": i // 2, "chapter_index": i // 2}
        for i, text in enumerate(["chìa chạm bàn", "ngoại ô Tokyo", "không có tư liệu", "chìa chạm bàn", "ngoại ô Tokyo"])
    ]
    result = research.discover(jobs, sweep=True, catalog=db, batch=2, max_requests=0, pause=lambda _: None)
    assert result["sweep"] and result["jobs"] == len(jobs)
    assert result["batches"] == 3 and result["requests"] == 0
    assert result["video"]["jobs"] == len(jobs)
    assert result["video"]["chapters"]
    assert result["auto_approved"] == 0


def test_fair_request_limit_and_no_automatic_rights():
    def responses(host, route, params):
        calls.append((host, route))
        if host == "commons.wikimedia.org":
            return {
                "query": {
                    "pages": [
                        {
                            "title": "key hits table",
                            "fullurl": "https://example.org/1?utm_source=test",
                            "imageinfo": [
                                {
                                    "mediatype": "VIDEO",
                                    "extmetadata": {
                                        "LicenseShortName": {"value": "CC0"}
                                    },
                                }
                            ],
                        },
                        {
                            "title": "key hits table",
                            "fullurl": "https://example.org/photo",
                            "imageinfo": [{"mediatype": "BITMAP"}],
                        },
                    ]
                }
            }
        if host == "api.openverse.org":
            return {
                "results": [
                    {
                        "title": "piano",
                        "foreign_landing_url": "https://example.org/piano",
                        "license": "cc0",
                        "mature": False,
                    }
                ]
            }
        raise AssertionError(host)

    calls = []
    jobs = [
        {"beat": i, "text": q, "kind": k}
        for i, (k, q) in enumerate(
            [
                ("video", "key hits table"),
                ("video", "key hits table"),
                ("music", "piano"),
            ]
        )
    ]
    result = research.discover(
        jobs, online=True, fetch=responses, pause=lambda _: None, max_requests=2
    )
    assert len(calls) == result["requests"] == 2
    assert result["deferred_requests"] == 3
    assert all(len(j["candidates"]) == 1 for j in result["results"])
    assert result["unique_urls"] == 2
    assert result["results"][0]["candidates"][0]["url"] == "https://example.org/1"
    assert all(
        j["candidates"][0]["rights"]["status"] == "unknown" for j in result["results"]
    )


def test_duration_breadth_merges_search_angles_and_keeps_full_pool():
    calls = []

    def responses(host, route, params):
        if host == "commons.wikimedia.org":
            return {"query": {"pages": []}}
        calls.append((host, params["q"]))
        query = params["q"]
        return {
            "response": {
                "docs": [
                    {
                        "identifier": f"{abs(hash((host, query, i)))}-{i}",
                        "title": query,
                        "description": query,
                        "subject": [],
                        "creator": host,
                    }
                    for i in range(20)
                ]
            }
        }

    jobs = [
        {"beat": i, "kind": "video", "chapter": 1, "chapter_index": 1,
         "text": f"subject {i}", "entities": []}
        for i in range(2)
    ]
    result = research.discover(
        jobs, online=True, sweep=True, duration_minutes=1, limit=8,
        max_requests=500, fetch=responses, pause=lambda _: None,
    )
    assert len(result["results"]) == len(jobs)
    assert {row["beat"] for row in result["results"]} == {0, 1}
    assert all(row["search_variants"] > 1 for row in result["results"])
    assert result["video"]["candidate_target"] == 500
    assert result["video"]["candidate_target_unit"] == "distinct_landing_page_urls"
    assert result["video"]["discovery_pool_complete"]
    assert result["video"]["discovery_pool_urls"] >= 500
    assert result["video"]["candidate_target_met"]
    assert result["video"]["review_candidates_per_job"] == 8
    assert calls


def test_thirty_minute_target_is_reachable_when_the_plan_has_few_beats():
    """A 15,000 URL target must not be capped by a fixed 32-angle expansion."""
    calls = []

    def responses(host, route, params):
        calls.append((host, params["q"]))
        query = params["q"]
        return {"response": {"docs": [
            {"identifier": f"{host}-{abs(hash((query, i)))}-{i}",
             "title": f"{query} {i}", "description": query,
             "subject": [], "creator": host}
            for i in range(20)
        ]}}

    jobs = [{"beat": 1, "kind": "video", "chapter": 1,
             "chapter_index": 1, "text": "subject", "entities": []}]
    result = research.discover(
        jobs, online=True, sweep=True, duration_minutes=30, limit=20,
        max_requests=2500, fetch=responses, pause=lambda _: None,
    )
    assert result["video"]["candidate_target"] == 15_000
    assert result["video"]["candidate_target_met"]
    assert result["video"]["discovery_pool_urls"] >= 15_000
    assert len(calls) >= 750


def test_provider_failure_does_not_become_approval():
    failures = mock.Mock(side_effect=RuntimeError("HTTP 429"))
    jobs = [
        {"beat": 3, "text": "x", "kind": "article"},
        {"beat": 12, "text": "y", "kind": "article"},
    ]
    data = research.discover(jobs, online=True, fetch=failures, pause=lambda _: None)
    assert data["requests"] == 3 and len(data["provider_errors"]) == 3
    assert all(not item["candidates"] for item in data["results"])
    with pytest.raises(ValueError):
        research.discover(jobs, online=True, language="en/evil", fetch=failures)
    assert failures.call_count == 3
    for unsafe in (
        "file:///tmp",
        "javascript:alert()",
        "https://name:secret@example.org/x",
    ):
        with pytest.raises(ValueError):
            research.public_url(unsafe)


def test_model_selection_never_inherits_cloud_permission(monkeypatch):
    monkeypatch.delenv("CINECORE_ALLOW_CLOUD_AI", raising=False)
    monkeypatch.setenv("OPENAI_API_KEY", "dummy")
    with pytest.raises(ValueError, match="disabled"):
        policy.remote_model("openai", "configured")
    monkeypatch.setenv("CINECORE_ALLOW_CLOUD_AI", "1")
    with pytest.raises(ValueError, match="explicit"):
        policy.remote_model("openai", None)
    assert policy.remote_model("auto", None) == ""
    with mock.patch.object(policy, "local_api") as api:
        for name in ("bad:cloud", "https://example.org/bad", "../model"):
            with pytest.raises(ValueError):
                policy.installed_model(name)
        api.assert_not_called()
        api.side_effect = [
            {"models": [{"model": "x:latest"}]},
            {"remote_host": "elsewhere"},
        ]
        with pytest.raises(ValueError, match="Remote"):
            policy.installed_model("x")
        api.side_effect = [
            {"models": [{"model": "x:latest"}]},
            {"capabilities": ["completion"]},
        ]
        with pytest.raises(ValueError, match="image input"):
            policy.installed_model("x", vision=True)


def test_twenty_minutes_get_original_terms_before_any_variants_and_resume():
    jobs = [{"kind": "video", "beat": i, "start_ms": i * 20_000,
             "text": f"harbor platform {i}"} for i in range(60)]
    calls = []

    def fetch(host, route, params):
        query = params.get("q") or params["gsrsearch"]
        calls.append(query)
        return {"query": {"pages": []}, "response": {"docs": []}}

    kwargs = dict(online=True, sweep=True, duration_minutes=20,
                  max_requests=20, fetch=fetch, pause=lambda _: None)
    page = research.discover(jobs, **kwargs)
    assert len(calls) == page["video"]["minutes_with_response"] == 20
    assert page["video"]["web_status"] == "PARTIAL"
    assert not page["video"]["discovery_pool_complete"]
    assert all("archive footage" not in query for query in calls)
    assert [r["beat"] for r in page["results"] if r["providers_succeeded"]] == list(range(0, 60, 3))
    later = research.discover(jobs, resume=page, **kwargs)
    assert later["reused_requests"] == 20 and len(set(calls)) == 40
    assert all(m["with_response"] == 2 for m in later["video"]["minutes_on_page"])
    assert later["video"]["minutes_with_candidates"] == 0


def test_failed_search_is_not_coverage_and_generated_words_are_not_evidence():
    jobs = [{"beat": 7, "kind": "video", "start_ms": 60000, "text": "violinist bows"}]
    def search(fetch, cap):
        return research.discover(jobs, online=True, sweep=True, candidate_target=80,
                                 max_requests=cap, fetch=fetch, pause=lambda _: None)
    offline = mock.Mock(side_effect=OSError("unavailable"))
    assert search(offline, 0)["video"]["web_status"] == "NO_REQUESTS"
    failed = search(offline, 8)
    assert failed["video"]["web_status"] == "NO_RESPONSE"
    assert failed["successful_requests"] == 0 and not failed["video"]["discovery_pool_complete"]
    variants = []
    def unrelated(host, route, params):
        variants.append(params.get("q") or params["gsrsearch"])
        return {"query": {"pages": []}, "response": {"docs": [
            {"title": "Behind the scenes original quality", "identifier": "wrong"}]}}
    assert search(unrelated, 20)["video_queue"] == []
    assert any("behind the scenes" in phrase for phrase in variants)
    for bad in ({"start_ms": -1}, {"start_ms": True}, {"_source_job_index": 1}):
        with pytest.raises(ValueError):
            research.discover([{**jobs[0], **bad}], online=True, fetch=offline)


def test_one_paused_provider_cannot_starve_alternating_minutes():
    jobs = [{"kind": "video", "beat": i, "start_ms": i * 15000, "text": f"steamer arrives {i}"}
            for i in range(80)]
    def fetch(host, route, params):
        if host == "commons.wikimedia.org":
            raise OSError("busy")
        return {"response": {"docs": []}}

    result = research.discover(jobs, online=True, sweep=True, duration_minutes=20,
                               fetch=fetch, pause=lambda _: None)
    assert result["requests"] == 24 and len(result["provider_errors"]) == 1
    assert result["successful_requests"] == 23
    assert result["video"]["minutes_with_response"] == 20
    assert result["video"]["minutes_with_candidates"] == result["auto_approved"] == 0
    assert result["pending_requests"] + result["successful_requests"] == result["planned_provider_queries"]
    assert result["video"]["web_status"] == "PARTIAL"

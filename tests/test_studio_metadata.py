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


@pytest.mark.parametrize("cap, expected, status", [(None, 480, "RESPONDED"), (24, 24, "PARTIAL")])
def test_one_paused_provider_cannot_starve_alternating_minutes(cap, expected, status):
    jobs = [{"kind": "video", "beat": i, "start_ms": i * 15000, "text": f"steamer arrives {i}"}
            for i in range(80)]
    def fetch(host, route, params):
        if host == "commons.wikimedia.org":
            raise OSError("busy")
        return {"response": {"docs": []}}

    result = research.discover(jobs, online=True, sweep=True, duration_minutes=20,
                               max_requests=cap, fetch=fetch, pause=lambda _: None)
    assert result["requests"] == expected and len(result["provider_errors"]) == 1
    assert result["successful_requests"] == expected - 1
    assert result["video"]["minutes_with_response"] == 20
    assert result["video"]["minutes_with_candidates"] == result["auto_approved"] == 0
    assert result["pending_requests"] + result["successful_requests"] == result["planned_provider_queries"]
    assert result["video"]["web_status"] == status
    assert result["video"]["minutes_needing_search"] == list(range(1, 21))


def test_minute_budget_scales_and_empty_or_recycled_results_cannot_hide():
    jobs = [dict(kind="video", beat=i, start_ms=i * 4000, end_ms=(i+1) * 4000,
                 text=f"Harbor worker boards ship {i}", entities=["Harbor"]) for i in range(300)]

    def search(page, repeat=False, **kw):
        def fetch(host, route, params):
            q = params.get("q") or params["gsrsearch"]
            prefix = "same" if repeat else str(abs(hash(q)))
            docs = [dict(title=q, identifier=f"{prefix}-{i}") for i in range(4)]
            return {"response": {"docs": docs}, "query": {"pages": [
                dict(title=q, fullurl="https://example.org/" + doc["identifier"],
                     imageinfo=[{"mediatype": "VIDEO"}]) for doc in docs]}}
        return research.discover(page, online=True, sweep=True, fetch=fetch, pause=lambda _: None, **kw)

    short = search(jobs[:15])
    long = search(jobs)
    assert long["initial_request_budget"] == 20 * short["initial_request_budget"] == 480
    assert long["requests"] == 20 * short["requests"] == 2000
    assert long["video"]["discovery_pool_urls"] == 20 * short["video"]["discovery_pool_urls"] == 8000
    assert len(long["video_queue"]) == 20 * len(short["video_queue"]) == 2400
    assert all(m["request_budget"] == m["requests"] == m["successful_requests"] == 100
               and m["with_candidates"] == 15 for m in long["video"]["minutes_on_page"])
    assert long["video"]["research_status"] == "REVISE_OR_RESUME"
    assert long["video"]["minutes_ready_for_inspection"] == list(range(1, 21))
    assert search(jobs[:120] + jobs[135:])["video"]["minutes_without_jobs"] == [9]
    assert search(jobs, repeat=True)["video"]["minutes_needing_search"] == list(range(1, 21))
    aliases = [dict(j, text=jobs[0]["text"]) for j in jobs]
    reused = search(aliases)
    assert reused["requests"] == 2 and not reused["video"]["minutes_ready_for_inspection"]
    wrong = search([dict(jobs[0], entities=["Anne Hathaway"])], candidate_target=1)
    assert not wrong["video_queue"] and not wrong["video"]["candidate_target_met"]
    assert wrong["video"]["discovery_pool_urls"] == 0
    resumed = search(jobs, max_requests=0, resume=long)
    assert sum(m["reused_requests"] for m in resumed["video"]["minutes_on_page"]) == 2000
    assert resumed["requests"] == 0 and resumed["video"]["minutes_needing_search"] == []
    for change in (dict(end_ms=True), dict(end_ms=0), dict(end_ms=14_400_001)):
        with pytest.raises(ValueError):
            search([dict(jobs[0], **change)])


def test_public_film_metadata_is_flat_isolated_and_only_a_lead():
    jobs = [dict(kind="video", beat=4, start_ms=1000, text="Harbor interview")]
    output = b'{"id":"abc_123-XYZ","title":"Harbor interview"}\n{"id":"../../wrong","title":"Harbor interview"}'
    with mock.patch.object(research.subprocess, "run", return_value=mock.Mock(returncode=0, stdout=output)) as call:
        result = research.discover(jobs, online=True, sweep=True, max_requests=1)
        argv = call.call_args.args[0]
        assert {"-I", "--ignore-config", "--no-plugin-dirs", "--no-cookies", "--no-cookies-from-browser",
                "--flat-playlist", "--skip-download"} <= set(argv)
        assert argv[-2:] == ["--", "ytsearch16:Harbor interview"]
        assert call.call_count == 1
    hit, = result["video_queue"]
    assert hit["origin"] == research.public_url("https://youtu.be/abc_123-XYZ?si=t")
    assert hit["acquisition"] == "reviewed_local_file" and hit["rights"]["status"] == "unknown"
    assert result["video"]["materialized"] == 0 and result["video"]["minutes_needing_search"] == [1]
    with pytest.raises(ValueError, match="online"):
        research.discover(jobs, youtube=True, catalog="local")
    assert "youtube" not in research.search_providers("music", "trailer", True)


def test_refill_only_thin_minutes_and_honor_ceilings():
    jobs = [dict(kind="video", beat=i, text=f"harbor {i}", start_ms=i * 60_000) for i in range(3)]
    def fetch(host, route, params):
        q = params.get("q") or params["gsrsearch"]
        n = 6 if q.startswith(("harbor 2", "(harbor 2")) else 16
        rows = [dict(title=q, identifier=f"{abs(hash(q))}-{i}") for i in range(n)]
        return {"response": {"docs": rows}, "query": {"pages": [
            dict(title=q, fullurl="https://example.org/" + r["identifier"],
                 imageinfo=[{"mediatype": "VIDEO"}]) for r in rows]}}
    opts = dict(online=True, fetch=fetch, pause=lambda _: None)
    first = research.discover(jobs, max_requests=72, **opts)
    assert first["requests"] == 72 and not first["video"]["candidate_target_met"]
    auto = research.discover(jobs, **opts)
    assert auto["video"]["candidate_target_met"]
    assert [m["requests"] for m in auto["video"]["minutes_on_page"]] == [32, 32, 84]
    assert auto["requests"] == 148 < auto["request_limit"]
    assert auto["skipped_satisfied_requests"] + auto["successful_requests"] == auto["planned_provider_queries"]
    assert auto["auto_approved"] == 0


def test_action_missing_from_title_survives_for_inspection_only():
    job = dict(beat=3, kind="video", text="winter garden final trailer film", start_ms=0,
               entities=["garden"], action_terms=["wiping glass"], exclude_terms=["reaction"])
    def fetch(host, route, params):
        assert "wiping" not in params["q"] and "reaction" not in params["q"]
        return {"entries": [dict(id=f"abcdefghij{i}", title=t) for i, t in enumerate(
            ("Winter Garden | Final Trailer", "Winter Garden trailer reaction", "Unrelated film"))]}
    data = research.discover([job], online=True, max_requests=1, fetch=fetch)
    assert not data["video_queue"] and data["video"]["discovery_pool_urls"] == 0
    assert data["video"]["beats_to_search_inside"] == [3]
    assert data["video"]["minutes_needing_search"] == [1]
    assert data["video"]["retry"][0] == dict(minute=1, action="LOOK_INSIDE", beats=[3])
    hit, = data["inspect_only_queue"]
    assert hit["origin"].endswith("abcdefghij0") and hit["rights"]["status"] == "unknown"


def test_repair_last_minute_gets_a_full_search_without_spending_on_earlier_minutes():
    jobs = [dict(beat=300, kind="video", text="park walk film", start_ms=1196000, end_ms=1200000)]
    page = research.discover(jobs, online=True, max_requests=0)
    assert page["requests"] == 0 and page["default_request_budget"] == 100
    assert page["initial_request_budget"] == 24
    video = page["video"]
    assert video["candidate_target"] == video["minutes_on_page"][-1]["candidate_gap"] == 500
    assert video["minutes_below_candidate_target"] == [20]
    assert video["minutes_without_jobs"] == list(range(1,20))
    assert video["retry"][0] == dict(minute=20, action="SEARCH", beats=[300])
    assert all(m["candidate_target"] == 0 for m in video["minutes_on_page"][:-1])


def test_never_send_a_local_director_draft_even_inside_a_public_batch():
    fetch = mock.Mock()
    jobs = [dict(beat=1, kind="video", start_ms=0, text="boat harbor film"),
            dict(beat=2, kind="video", start_ms=5000, text="personal detail", local_only=True)]
    with pytest.raises(ValueError, match="public plan"):
        research.discover(jobs, online=True, fetch=fetch)
    assert research.discover(jobs, online=True, max_requests=0, fetch=fetch)["requests"] == 0
    fetch.assert_not_called()


def test_recovery_skips_completed_requests_and_prioritizes_missing_action(tmp_path):
    jobs = [dict(kind="video", beat=i, text=f"harbor dock {i}", start_ms=i * 60_000) for i in range(3)]
    calls = []
    def fetch(host, route, params):
        q = params.get("q") or params["gsrsearch"]
        calls.append(q)
        if len(calls) == 3:
            raise KeyboardInterrupt
        return {"response": {"docs": []}, "query": {"pages": [
            dict(title=q, fullurl="https://example.org/ship", imageinfo=[{"mediatype": "VIDEO"}])]}}
    from contextlib import closing
    import sqlite3
    with closing(sqlite3.connect(tmp_path / "pending.sqlite")) as db:
        opts = dict(online=True, fetch=fetch, pause=lambda _: None, max_requests=3, checkpoint=db)
        with pytest.raises(KeyboardInterrupt):
            research.discover(jobs, **opts)
        page = research.discover(jobs, **opts)
        assert page["requests"] == 1 and page["recovered_requests"] == 2
    research.discover(jobs, online=True, fetch=fetch, max_requests=1, resume=page)
    assert "harbor dock 1" in calls[-1]


def test_ordered_visual_cues_paging_and_repeated_suggestions():
    import numpy as np
    from workers import studio_find as finder
    # Both middle frames look alike. Only the second has the correct sequence.
    scores = np.array([[0, 1, 0, 0, 0, 1, 0], [0, 0, 1, 0, 1, 0, 0], [1, 0, 0, 0, 0, 0, 1]], dtype=float)
    assert finder.sequence_score(scores, (0, None, 1, 2), 1, 1).argmax() == 5
    assert finder.sequence_score(scores, (0, None, 2, 1), 1, 1).argmax() == 1
    hits = [dict(source=i, seconds=1, score=.9-i/100) for i in range(12)]
    first = finder.choices(hits, 100, 6)[:5]
    second = finder.choices(hits, 100, 11)[5:10]
    assert [h["source"] for h in first+second] == list(range(10))
    assert second[0]["weak"]
    rows = {1:first, 2:second, 3:[dict(source=0, seconds=2.5)], 4:[]}
    assert finder.flag_shared_moments(rows) == [1, 3]
    assert rows[1][0]["shares_moment_with"] == 3


def test_revise_only_unresolved_actions_and_recheck_cached_hits():
    job = dict(beat=2, kind="video", text="Cinema audience film", entities=["cinema"], start_ms=0)
    calls = []
    def fetch(host, route, params):
        calls.append(params["q"])
        return {"entries": [dict(id="abcdefghij1", title="Cinema audience 𝐏𝐋𝐀𝐘𝐋𝐈𝐒𝐓")]}
    first = research.discover([job], online=True, fetch=fetch, max_requests=1)
    assert first["video_queue"]
    revised = [dict(job, text="Theater audience film"), dict(job, exclude_terms=["playlist"])]
    again = research.discover(revised, online=True, resume=first, fetch=fetch, max_requests=1)
    assert calls == ["Cinema audience film", "Theater audience film"]
    assert again["reused_requests"] == 1 and again["requests"] == 1
    assert not again["results"][1]["candidates"]
    with pytest.raises(ValueError, match="matching"):
        research.discover(revised, online=True, resume=first, language="en", max_requests=0)

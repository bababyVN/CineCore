"""End-to-end portable operator test. Text fixtures only. No media or web access."""
from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def invoke(binary, args, cwd, expected=0, stdin=None):
    p = subprocess.run(
        [str(binary), *map(str, args)], input=stdin, cwd=cwd, timeout=60,
        encoding="utf-8", capture_output=True,
        env={**os.environ, "CINECORE_PYTHON": sys.executable, "PYTHONUTF8": "1",
             "CINECORE_HOME": str(cwd / "not a checkout"),
             "CINECORE_WORKERS_DIR": str(cwd / "invalid overrides"),
             "CINECORE_MCP_MODE": "all"},
    )
    assert p.returncode == expected, (args, p.returncode, p.stderr[-1200:], p.stdout[:180])
    return p


def clock(sec):
    return f"{sec//3600:02}:{(sec//60)%60:02}:{sec%60:02},000"


def story(length):
    return "".join(
        f"{i+1}\n{clock(i*10)} --> {clock(i*10+10)}\n"
        + ("Tuy nhiên, " if i and i % 30 == 0 else "")
        + f"chìa chạm bàn tại ga số {i}.\n\n"
        for i in range(length)
    )


def run(exe):
    path = Path(exe).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="Studio tách biệt ") as tmp:
        base = Path(tmp)
        portable = base / path.name
        shutil.copy2(path, portable)
        skills = base / "kỹ năng"
        host = base / "thư mục phim"
        host.mkdir()
        install = ["install-skill", "--skills-dir", skills]
        info = json.loads(invoke(portable, install, base).stdout)
        assert info["status"] == "installed" and not info["client_config_changed"]
        assert json.loads(invoke(portable, install, base).stdout)["status"] == "unchanged"
        tool, root = Path(info["executable"]), Path(info["skill"])
        assert tool.is_file() and tool.read_bytes() == portable.read_bytes()
        assert {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()} == {
            "SKILL.md", "agents/openai.yaml", "scripts/" + tool.name,
        }

        def cli(*args):
            return json.loads(invoke(tool, args, host).stdout)

        doctor = cli("doctor")
        assert doctor["version"] == "0.10.0" and doctor["studio"]["installed_skill"]
        assert not doctor["studio"]["source_checkout_required"]
        assert doctor["readiness"]["discovery"] and not doctor["readiness"]["web_checked"]
        assert cli("studio-guide")["planning_is_offline"]
        for topic in ("start", "search", "evidence", "sound", "delivery"):
            assert cli("studio-guide", "--topic", topic)["topic"] == topic
        assert "produce" not in invoke(tool, ["--help"], host).stdout
        denied = invoke(tool, ["produce", "--project-dir", host], host, expected=1)
        assert "Studio skill" in denied.stderr
        assert "read-only" in invoke(tool, ["studio-start", "--project-dir", root], host, 1).stderr
        fake_repo = base / "development"
        (fake_repo / "crates/cinecore-ir").mkdir(parents=True)
        (fake_repo / "Cargo.toml").write_text("", encoding="utf-8")
        assert "code" in invoke(tool, ["studio-start", "--project-dir", fake_repo / "x"], host, 1).stderr
        assert not (fake_repo / "x").exists()

        args = ["--project-dir", host]
        def stage():
            return cli("studio-guide", *args)["project"]["stage"]
        assert stage() == "need_input"
        (host / "script.txt").write_text("Ga tàu.", encoding="utf-8")
        guide = cli("studio-guide", *args)["project"]
        assert guide["stage"] == "prepare_script" and guide["next_tool"] is None
        assert "factory-intake" in guide["next"]
        intake = cli("factory-intake", "--input", host / "script.txt", "--out", host / "factory.json")
        assert intake["kind"] == "script_or_text" and intake["status"] == "READY_FOR_PLAN"
        assert intake["route"] == "production_mix" and intake["assets"] == 1
        assert not (host / "studio.json").exists() and (host / "script.txt").read_text(encoding="utf-8") == "Ga tàu."
        (host / "lời.srt").write_text(story(180), encoding="utf-8")
        other = host / "second.srt"
        other.write_text(story(4), encoding="utf-8")
        assert stage() == "select_srt"
        begin = ["studio-start", *args, "--genre", "history", "--intent", "Hành trình",
                 "--voice", "approved-voice-reference.wav"]
        assert "one aligned" in invoke(tool, begin, host, 1).stderr
        assert not (host / "studio.json").exists()
        other.unlink()
        assert stage() == "ready"
        first = cli(*begin)
        assert stage() == "resume" and first["status"] == "BLOCK"
        assert first["total"] == 180 and first["chapter_count"] == 6
        assert first["web_requests_executed_by_planner"] == first["media_mix"]["video_ms"] == 0
        assert first["media_mix"]["unresolved_ms"] == 1_800_000
        folder = Path(first["folder"])
        minutes = read(folder / "minute-plan.json")["minutes"]
        assert len(minutes) == 30 and first["minutes_to_review"] == list(range(1, 31))
        assert all(m["unresolved_ms"] == 60000 for m in minutes)
        chapters = read(folder / "chapter-plan.json")["chapters"]
        assert [c["chapter_index"] for c in chapters] == list(range(1, 7))
        assert [c["start_ms"] for c in chapters] == list(range(0, 1_800_000, 300_000))
        assert all(c["video_query_count"] == 60 and c["distinct_selected_video_origins"] == 0
                   for c in chapters)
        budget = read(folder / "source-budget.json")
        assert first["mode"] == intake["mode"] == "high"
        assert budget["query_budget"] == 256 * 30 and budget["max_query_jobs"] == 4096
        assert budget["planned_video_queries"] == 360
        assert all(q["local_only"] for q in read(folder / "video-queries.json"))
        assert budget["next_query_offset"] is None
        assert {r["chapter_index"] for r in read(folder / "video-queries.json")[:6]} == set(range(1, 7))
        assert {q["start_ms"] // 60_000 for q in read(folder / "video-queries.json")[:30]} == set(range(30))
        second = cli("studio-plan", *args, "--query-offset", 96)
        assert second["revision"] == first["revision"]
        other_folder = Path(second["folder"])
        assert read(folder / "solved.json") == read(other_folder / "solved.json")
        jobs = read(folder / "research.json")
        assert jobs[96:] == read(other_folder / "research.json")
        assert len({q["beat"] for q in jobs[:180] if q["kind"] == "video"}) == 180
        resumed = cli("studio-start", *args)
        assert resumed["revision"] == first["revision"] and resumed["folder"] != first["folder"]
        assert "preserved" in invoke(tool, begin, host, 1).stderr
        assert "offset" in invoke(tool, ["studio-plan", *args, "--query-offset", 1_000_000], host, 1).stderr

        catalog, rows, output = host / "mục lục.sqlite", host / "tư liệu.jsonl", host / "kết quả.json"
        rows.write_text(json.dumps({"kind":"video", "url":"https://example.org/fixture",
                                     "title":"chìa chạm bàn tại ga", "publisher":"Fictional"},
                                    ensure_ascii=False) + "\n", encoding="utf-8")
        assert cli("studio-index", "--catalog", catalog, "--input", rows)["added"] == 1
        sweep = cli("studio-discover", "--sweep", "--catalog", catalog,
                    "--plan", folder / "video-queries.json", "--out", output)
        assert sweep["jobs"] == 360 and sweep["requests"] == 0 and sweep["batches"] == 12
        assert sweep["video"]["chapters_count"] == 6
        assert sweep["video"]["web_status"] == "LOCAL_ONLY"
        assert len(read(output)["video_queue"]) == 1 and sweep["video"]["materialized"] == 0
        no_media = host / "empty"
        no_media.mkdir()
        empty = invoke(tool, ["studio-acquire","--local-dir",no_media,"--out-dir",host / "empty-batch"],host,1)
        assert json.loads(empty.stdout)["registered_videos"] == 0
        assert (host / "empty-batch/receipt.json").exists()

        def rpc(profile):
            calls = [("initialize", {"protocolVersion":"2025-06-18"}), ("tools/list", {})]
            def call(name, **kw):
                calls.append(("tools/call", {"name": "cinecore_" + name, "arguments": kw}))
            call("doctor")
            call("studio_guide", project_dir=str(host))
            call("studio_start", project_dir=str(host))
            call("studio_guide", project_dir=str(base))
            call("studio_discover", plan=str(folder / "video-queries.json"), sweep=True,
                 catalog=str(catalog), out=str(host / ("hits-" + profile + ".json")))
            call("studio_discover", online=True, sweep=True, max_requests=0,
                 plan=str(folder / "video-queries.json"), out=str(host / ("web-" + profile + ".json")))
            call("produce")
            if profile == "studio":
                call("factory_intake", input=str(host / "script.txt"), out=str(host / "intake.json"))
                outside = base / "thư mục phim khác.txt"
                outside.write_text("External script", encoding="utf-8")
                call("factory_intake", input=str(outside), out=str(host / "denied.json"))
            call("studio_check", project_dir=str(host), minute=30)
            lines = "".join(json.dumps({"jsonrpc":"2.0", "method":m, "params":v, "id":i}) + "\n"
                            for i,(m,v) in enumerate(calls))
            out = invoke(tool, ["studio-mcp","--workspace",host,"--profile",profile],base,stdin=lines)
            frames = [json.loads(line) for line in out.stdout.splitlines()]
            assert len(frames) == len(calls)
            values = [frame["result"] for frame in frames]
            names = {t["name"] for t in values[1]["tools"]}
            assert values[0]["serverInfo"]["version"] == info["version"]
            instructions = values[0]["instructions"]
            assert "one short question at a time" in instructions
            assert ("cinecore_factory_intake" in instructions) == (profile == "studio")
            assert "cinecore_studio_start" in names and "cinecore_studio_guide" in names
            assert "cinecore_produce" not in names and values[8]["isError"]
            assert ("cinecore_studio_acquire" in names) == (profile == "studio")
            assert values[2]["structuredContent"]["mcp"]["profile"] == profile
            assert values[3]["structuredContent"]["project"]["stage"] == "resume"
            assert values[3]["structuredContent"]["project"]["next_tool"] == "cinecore_studio_check"
            minute = values[-1]["structuredContent"]
            assert minute["minute"] == 30 and minute["local_only"] and len(minute["beats"]) == 6
            assert minute["before"] and not minute["after"]
            assert values[4]["structuredContent"]["revision"] == first["revision"]
            assert values[5]["isError"] and "outside" in values[5]["content"][0]["text"]
            assert values[6].get("structuredContent", {}).get("jobs") == sweep["jobs"], values[6]
            assert values[7]["isError"] == (profile == "plan")
            if profile == "studio":
                assert values[9]["structuredContent"]["status"] == "READY_FOR_PLAN", values[9]
                assert values[10]["isError"] and "outside" in values[10]["content"][0]["text"]
                assert not (host / "denied.json").exists()
                result = values[7]["structuredContent"]
                assert result["requests"] == 0 and result["pending_requests"] > 0
                assert result["video"]["web_status"] == "NO_REQUESTS"
            return len(names)

        counts = {mode:rpc(mode) for mode in ("plan","studio")}
        (root / "SKILL.md").write_text("user edit", encoding="utf-8")
        assert "Preserved" in invoke(portable, install, base, 1).stderr
        assert (root / "SKILL.md").read_text(encoding="utf-8") == "user edit"
        print(json.dumps({"standalone": True, "minutes": 30, "beats": 180, "chapters": len(chapters),
                          "first_page_by_chapter": [c["video_query_count"] for c in chapters],
                          "pages_to_first_query_per_beat": 1, "catalog_jobs":sweep["jobs"],
                          "leads":sweep["video"]["unique_candidates"], "network":0,
                          "selected_video_ms": 0, "gate":first["status"], "mcp_tools": counts}))


if __name__ == "__main__":
    run(sys.argv[1])

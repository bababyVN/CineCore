"""Portable CLI + MCP metadata tests. Deliberately stop before any decoder or production calls."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HOME = Path(__file__).resolve().parents[1]


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")


def run(binary):
    binary = Path(binary).resolve(strict=True)
    env = {**os.environ, "CINECORE_BIN": str(binary), "CINECORE_PYTHON": sys.executable,
           "CINECORE_MCP_MODE": "plan", "CINECORE_ALLOW_CLOUD_AI": "0", "PYTHONUTF8": "1"}
    with tempfile.TemporaryDirectory(prefix="CineCore dữ liệu ") as tmp:
        folder = Path(tmp)
        # The fixture only contains JSON files and fictitious paths.
        project = folder / "Hồ sơ biên tập"
        project.mkdir()
        for file in ("studio.json", "blueprint.json", "vault.json", "catalog.jsonl"):
            shutil.copyfile(HOME / "examples/studio" / file, project / file)

        def cli(*argv, expected=0, error=None):
            p = subprocess.run([binary, *map(str, argv)], cwd=folder, env=env, text=True,
                               encoding="utf-8", capture_output=True, timeout=30)
            assert p.returncode == expected, (argv, p.returncode, p.stderr, p.stdout[:600])
            if error:
                assert error.lower() in p.stderr.lower(), (argv, p.stderr)
            return json.loads(p.stdout) if p.stdout.strip() else None

        def mcp(*calls):
            lines = "".join(json.dumps({"jsonrpc": "2.0", "method": method, "id": i, "params": data}) + "\n"
                            for i, (method, data) in enumerate(calls))
            proc = subprocess.run(["node", HOME / "mcp/cinecore-mcp.mjs"], cwd=folder, input=lines,
                                  env=env, encoding="utf-8", capture_output=True, timeout=45, check=True)
            results = {v["id"]: v["result"] for v in map(json.loads, proc.stdout.splitlines())}
            return [results[i] for i in range(len(calls))]

        def call(name, **kwargs):
            return "tools/call", {"name": "cinecore_" + name, "arguments": kwargs}

        assert cli("doctor")["metadata"]
        assert len(cli("studio-genres")) == 10
        args = ["--project-dir", project]
        a = cli("studio-plan", *args, "--strict")
        assert a["status"] == "PASS" and a["total"] == 3
        first = Path(a["folder"])
        assert (first / "START.md").exists() and read(first / "queue.json") == []
        chapter_plan = read(first / "chapter-plan.json")
        source_budget = read(first / "source-budget.json")
        assert chapter_plan["chapters"] and source_budget["total_query_jobs"] >= source_budget["planned_jobs"]
        guide = cli("studio-guide")
        assert guide["planning_is_offline"] and guide["video_is_primary"]
        routed = folder / "adaptive-routing.json"
        route_result = cli(
            "studio-route", "--report", first / "report.json", "--out", routed,
            "--escalation-mode", "xhigh",
        )
        assert routed.exists() and route_result is None
        routing = read(routed)
        assert routing["total_beats"] == 3
        assert routing["estimated_context_tokens"] <= routing["estimated_all_high_tokens"]
        direct_route = cli(
            "studio-route", "--report", first / "report.json", "--escalation-mode", "max",
        )
        assert direct_route["schema"] == 2 and direct_route["total_beats"] == 3
        solved = first / "solved.json"
        fresh = cli("studio-check", *args, "--solved", solved)
        assert fresh["revision"] == a["revision"]
        assert cli("studio-check", *args, "--beat", 14)["beat"]["selected"]["source_in_us"] == 48580000
        b = cli("studio-plan", *args)
        assert b["folder"] != a["folder"] and a["revision"] == b["revision"]
        cli("studio-plan", *args, "--out-dir", first, expected=1, error="fresh plan")
        bad = read(solved)
        bad["nodes"][0]["best_in_offset_ms"] += 1
        saved = folder / "modified.json"
        save(saved, bad)
        blocked = cli("studio-check", *args, "--solved", saved, expected=1)
        assert "stale_or_modified_timeline" in blocked["global_issues"][0]
        out = folder / "should-never-exist"
        cli("studio-export", *args, "--solved", saved, "--out-dir", out, expected=1, error="blocked")
        # All source paths are fictitious. An absent digest must close the gate before any media probes.
        cli("studio-export", *args, "--solved", solved, "--out-dir", out, expected=1, error="SHA-256")
        assert not out.exists()
        db = folder / "nguồn.sqlite"
        assert cli("studio-index", "--input", project / "catalog.jsonl", "--catalog", db)["total"] == 5
        result = folder / "hits.json"
        lookup = cli("studio-discover", "--catalog", db, "--plan", first / "research.json", "--out", result)
        assert lookup["unique_urls"] == 2 and lookup["requests"] == 0
        assert all(item["candidates"] for item in read(result)["results"])
        params = {"project_dir": str(project)}
        init, tools, summary, beat, bad_type, extra, disabled, online = mcp(
            ("initialize", {"protocolVersion": "2025-06-18"}), ("tools/list", {}),
            call("studio_check", **params, solved=str(solved)), call("studio_check", **params, beat=6),
            call("studio_check", **params, beat=True), call("studio_plan", **params, unknown=1),
            call("studio_export", **params), call("studio_discover", online=True, plan="x", out="y"))
        assert init["serverInfo"]["version"] == "0.10.0"
        names = {t["name"] for t in tools["tools"]}
        assert not names.intersection({"cinecore_produce", "cinecore_studio_export", "cinecore_hunt"})
        assert summary["structuredContent"] == fresh and not summary["isError"]
        assert beat["structuredContent"]["beat"]["beat"] == 6
        assert all(item["isError"] for item in [bad_type, extra, disabled, online])
        current = read(project / "studio.json")
        current["sources"]["story"]["rights"]["status"] = "unknown"
        save(project / "studio.json", current)
        held = cli("studio-plan", *args, "--strict", expected=1)
        assert held["blocked"] == 2 and read(Path(held["folder"]) / "beats/81.json")["graphic"]
        stale = cli("studio-check", *args, "--solved", solved, expected=1)
        assert stale["status"] == "BLOCK" and stale["revision"] != a["revision"]
        blocked, = mcp(call("studio_check", **params))
        assert blocked["isError"] and blocked["structuredContent"]["status"] == "BLOCK"
        newer = folder / "SRT linh hoạt"
        srt = folder / "lời.srt"
        srt.write_text("1\n00:00:00,000 --> 00:00:03,000\nTôi thấy một chiếc chìa khóa.\n", encoding="utf-8")
        starter = ["studio-init", "--project-dir", newer, "--genre", "history", "--intent", "Tư liệu", "--srt", srt]
        assert cli(*starter)["beats"] >= 1
        cli(*starter, expected=1, error="preserved")
        assert cli("studio-check", "--project-dir", newer, expected=1)["blocked"] >= 1
        print(f"Studio CLI and {len(names)} planning tools passed. Unicode paths, stable revisions, gates and offline discovery verified.")


if __name__ == "__main__":
    run(sys.argv[1])

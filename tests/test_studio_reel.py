"""Portable install check. Run directly with a packaged executable or via pytest."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def check_installed_runtime(exe, checkout):
    with tempfile.TemporaryDirectory() as folder:
        script = Path(folder) / "script.txt"
        script.write_text("Mẹ luôn để thừa một chiếc bát.", encoding="utf8")
        queries = Path(folder) / "approved.json"
        queries.write_text(json.dumps([dict(beat=i, kind="video", text=f"Harbor worker {i}",
                                       start_ms=i*4000, end_ms=(i+1)*4000) for i in range(300)]))
        requests = [
            {"method": "initialize"},
            {"method": "tools/call", "params": {"name": "cinecore_doctor", "arguments": {}}},
            {"method": "tools/call", "params": {"name": "cinecore_factory_intake", "arguments":
                {"input": str(script), "out": str(Path(folder) / "factory.json")}}},
            {"method": "tools/call", "params": {"name": "cinecore_studio_discover", "arguments":
                {"plan": str(queries), "out": str(Path(folder) / "sweep.json"),
                 "online": True, "sweep": True, "max_requests": 0}}},
        ]
        stdin = "".join(json.dumps(dict(req, id=i, jsonrpc="2.0")) + "\n" for i, req in enumerate(requests))
        env = {k: v for k, v in os.environ.items() if k not in ("CINECORE_PYTHON", "HF_HOME")}
        result = subprocess.run([exe, "studio-mcp", "--workspace", folder], cwd=folder,
                                input=stdin, capture_output=True, encoding="utf8", env=env, timeout=90)
        assert result.returncode == 0, result.stderr
        init, doctor, intake, sweep = [json.loads(line)["result"] for line in result.stdout.splitlines()]
        assert all(word in init["instructions"] for word in ("scene_key", "studio_find", "minutes_needing_search"))
        report = sweep["structuredContent"]
        assert report["requests"] == 0 and report["initial_request_budget"] == 480
        assert report["default_request_budget"] == 2000 and report["sweep"]
        assert report["video"]["minutes_needing_search_count"] == 20
        assert not doctor["isError"] and not intake["isError"], (doctor, intake)
        status = doctor["structuredContent"]
        assert status["studio"]["installed_skill"] and status["runtime"]["vision"]
        assert status["runtime"]["yt_dlp"] and status["runtime"]["frame_search"]
        assert Path(status["runtime"]["executable"]).absolute() == Path(sys.executable).absolute()
        assert Path(status["model_cache"]) == checkout / ".local/models/huggingface"
        assert intake["structuredContent"]["status"] == "READY_FOR_PLAN"


def check_frame_search(exe):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "media").mkdir()
        clip, plan, out = root / "media/fixture.mp4", root / "queries.json", root / "matches"
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                        "testsrc2=s=320x180:r=24:d=3", "-c:v", "libx264", clip], check=True, timeout=30)
        digest = hashlib.sha256(clip.read_bytes()).hexdigest()
        (root / "receipt.json").write_text(json.dumps(dict(schema=1, sources=[dict(sha256=digest, beats=[1, 2])])))
        plan.write_text(json.dumps([dict(beat=1, kind="video", text="a colorful TV test pattern"),
                                    dict(beat=2, kind="video", text="another pattern", source_sha256=[]),
                                    dict(beat=300, kind="video", text="a colorful TV test pattern",
                                         start_ms=1196000, end_ms=1200000, source_sha256=[digest])]))
        run = subprocess.run([exe, "studio-find", "--input", clip.parent, "--plan", plan, "--out-dir", out,
                              "--mode", "low"], cwd=root, capture_output=True, encoding="utf8", timeout=240)
        assert run.returncode == 0, run.stderr[-1000:]
        result = json.loads((out / "matches.json").read_text(encoding="utf8"))
        assert result["status"] == "REVIEW" and result["frames"] == 3 and result["verified_trims"] == 0
        assert result["matches"]["1"] and (out / "review-001.jpg").is_file()
        assert result["missing_beats"] == [2, 300] and not result["matches"]["300"]
        assert result["retry"][-1]["action"] == "ACQUIRE" and result["retry"][-1]["minute"] == 20
        assert (out / "context-001.jpg").is_file()
        print("PASS offline frame search", result["device"])


def check_search(exe):
    """Exercise the packaged project path with synthetic media and an offline public catalog."""
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        def cli(*args, blocked=False):
            run = subprocess.run([exe, *args], cwd=root, capture_output=True, encoding="utf8", timeout=120)
            assert (run.returncode != 0) == blocked, run.stderr[-1500:] or run.stdout[-500:]
            return json.loads(run.stdout)

        def write(name, data):
            (root / name).write_text(json.dumps(data), encoding="utf8")

        media = root / "media"
        media.mkdir()
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                        "testsrc2=s=320x240:r=1/4:d=6000", "-vf", "scale=640:480", "-c:v", "libx264",
                        "-preset", "ultrafast", "-g", "1", "-f", "segment", "-segment_time", "300",
                        "-reset_timestamps", "1", media / "%02d.mp4"], check=True, timeout=60)
        catalog = [dict(kind="video", url=f"https://example.org/{i:02d}", publisher=f"Unit {i}",
                        title="Harbor " + " ".join(f"pier{(i+j)%20}" for j in range(5))) for i in range(20)]
        (root / "items.jsonl").write_text("".join(json.dumps(row)+"\n" for row in catalog))
        cli("studio-index", "--input", "items.jsonl", "--catalog", "test.db")
        nodes = [dict(id=i, start_ms=i*4000, end_ms=(i+1)*4000, narration="", is_hook=i == 0,
                      visual_cue=f"Harbor pier{i//15} movement{i}") for i in range(300)]
        write("blueprint.json", dict(project_name="test", video_title="test", nodes=nodes))
        jobs = [dict(beat=n["id"], start_ms=n["start_ms"], end_ms=n["end_ms"], kind="video",
                     text=n["visual_cue"], entities=[f"pier{n['id']//15}"]) for n in nodes]
        write("jobs.json", jobs)
        cli("studio-discover", "--plan", "jobs.json", "--catalog", "test.db", "--out", "leads.json")
        leads = json.loads((root / "leads.json").read_text(encoding="utf8"))
        write("picks.json", [dict(id=r["id"], origin=r["origin"], file=r["origin"][-2:]+".mp4",
                                  rights=dict(status="owned", reviewer="agent", basis="Synthetic fixture"))
                             for r in leads["video_queue"]])
        batch = cli("studio-acquire", "--local-dir", "media", "--discovery", "leads.json",
                    "--picks", "picks.json", "--out-dir", "batch")
        assert batch["registered_videos"] == 20 and not batch["downloaded"], batch
        receipt = json.loads((root / "batch/receipt.json").read_text(encoding="utf8"))
        brief = dict(schema=1, project_name="test", project_id="install", intent="Test coverage", mode="high",
                     genre="film_analysis", no_photos=True, max_queries=256, footage_batches=["batch"],
                     beats=[dict(beat=r["beat"], sentence="", proposition=r["text"], silence=True) for r in jobs],
                     observations=[])
        for row in receipt["sources"]:
            for i in row["beats"]:
                start = i % 75 * 4000
                brief["observations"].append(dict(beat=i, atom=row["id"]+"_full", source=row["id"],
                    proposition=jobs[i]["text"], scene_key=f"{row['id']} movement {i}", method="editor",
                    start_ms=start, end_ms=start+4000, picture="footage", confidence=1,
                    note=f"Movement {i} from unit {row['id']}"))
        write("studio.json", brief)
        cli("studio-plan", "--project-dir", root, "--out-dir", "preview")
        report = json.loads((root / "preview/report.json").read_text(encoding="utf8"))
        assert report["status"] == "REVIEW" and not report["blocked"], (report["global_issues"], report["decisions"][0])
        brief["minute_reviews"] = {m["minute"]: dict(cut=m["cut"], anchor_beat=m["beats"][0],
            turn=f"Test turn {m['minute']}", sound="quiet", bridge="match", by="agent") for m in report["minutes"]}
        write("studio.json", brief)

        def check(blocked=False):
            return cli("studio-check", "--project-dir", root, blocked=blocked)
        assert check()["status"] == "PASS"
        hook = [w for w in brief["observations"] if w["beat"] == 0]
        assert report["decisions"][0]["comparison"]["required"] == len(hook) == 5
        best = report["decisions"][0]["selected"]["atom"]
        others = [w for w in hook if w["atom"] != best]
        notes = [w["note"] for w in others]
        for w in others:
            w["note"] = "same copied observation"
        write("studio.json", brief)
        assert check(True)["minutes_needing_search"] == [1]
        brief["feedback"] = []
        for i, w in enumerate(others):
            w.update(note=notes[i], proposition=f"Different movement {i}")
            brief["feedback"].append(dict(project_id="install", beat=0, sentence="", atom=w["atom"],
                decision="reject", by="agent", reason=f"Preview shows movement {i} after the action"))
        write("studio.json", brief)
        decision = cli("studio-check", "--project-dir", root, "--beat", "0")["beat"]
        assert decision["selected"]["atom"] == best and decision["comparison"]["declined"] == 4
        for w in others:
            w["proposition"] = jobs[0]["text"]
        brief["feedback"].clear()
        write("studio.json", brief)
        # Leave the attractive timeline, 1,500 observations and all reviews in place.
        # Remove only the actual searches. No host can pass by pinning these pictures.
        for row in receipt["sources"]:
            row["search"] = [h for h in row["search"] if h["beat"] < 285]
        write("batch/receipt.json", receipt)
        late = check(True)
        assert late["status"] == "BLOCK" and late["minutes_needing_search"] == [20], late
        assert late["focus_minute"] == 20
        focus = cli("studio-check", "--project-dir", root, "--minute", "20", blocked=True)
        assert focus["minute_status"] == "BLOCK" and focus["local_only"]
        assert [b["beat"] for b in focus["beats"]] == list(range(285, 300))
        assert all(b["inspected"] == 0 and b["required"] >= 3 for b in focus["beats"])
        for row in receipt["sources"]:
            row["search"] = [h for h in row["search"] if h["beat"] < 15]
        write("batch/receipt.json", receipt)
        first = check(True)
        assert first["blocked"] == 285 and first["minutes_needing_search"] == list(range(2, 21)), first
        print("PASS 20 minutes, 300 beats, real local lookup and acquisition. Missing last or all later minutes blocked.")


def check_voice(exe):
    import wave
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        script = root / "take.txt"
        script.write_text("Where did you look first?\n\nLook again.", encoding="utf8")
        run = subprocess.run([exe, "studio-voice", "--input", script, "--out-dir", root/"read"],
                             cwd=root, capture_output=True, encoding="utf8", timeout=120)
        assert run.returncode == 0, run.stderr[-1000:]
        result = json.loads(run.stdout)
        assert result["status"] == "REVIEW" and result["phrases"] == 2
        assert Path(result["srt"]).read_text(encoding="utf8").count("-->") == 2
        with wave.open(result["wav"]) as audio:
            assert audio.getframerate() == 24000 and audio.getnframes() > 24000
            assert abs(audio.getnframes() / 24 - result["duration_ms"]) <= .5
        print("PASS stock English narration and measured phrase times")


def check_reel(command):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        path = root / "plan.json"
        plan = {"schema": 1, "fps": 24, "frames": 48, "assets": {}, "sound": None,
                "cuts": [{"at": 0, "asset": "a.mp4", "in_us": 0, "why": "opening"},
                         {"at": 24, "asset": "b.mp4", "in_us": 2_000_000, "why": "response"}]}
        for name, crf in (("a.mp4", "16"), ("b.mp4", "24")):
            src = root / name
            subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                            "testsrc2=s=320x180:r=24:d=4", "-c:v", "libx264", "-crf", crf, src],
                           check=True, timeout=30)
            plan["assets"][name] = {"sha256": hashlib.sha256(src.read_bytes()).hexdigest(),
                                    "review": True, "source": "local fixture"}

        def render(name, error=None):
            out = root / name
            path.write_text(json.dumps(plan), encoding="utf8")
            run = subprocess.run([*command, "--plan", path, "--out-dir", out, "--mode", "low", "--cache"],
                                 cwd=root, capture_output=True, encoding="utf8", timeout=90,
                                 env={**os.environ, "CINECORE_PROJECT_ROOT": str(root)})
            if error:
                assert run.returncode and error in run.stderr and not out.exists(), run.stderr or run.stdout
                return
            assert run.returncode == 0, run.stderr
            report = json.loads(run.stdout)
            assert report["status"] == "WORKPRINT" and report["frames"] == 48 and report["sound_mode"] == "none"
            assert report["color_space"] == "bt709"
            receipt = json.loads((out / "decisions.json").read_text(encoding="utf8"))["review"]
            assert receipt["cuts"] == 2 and receipt["source_reuse_policy"]["visual_samples"] == 48

        render("valid")
        frozen = root / "frozen.mp4"
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                        "color=black:s=320x180:r=24:d=3", "-c:v", "libx264", frozen],
                       check=True, timeout=30)
        plan["assets"]["frozen.mp4"] = dict(sha256=hashlib.sha256(frozen.read_bytes()).hexdigest(),
                                            review=True, source="static fixture in a video container")
        plan["cuts"][0]["asset"] = "frozen.mp4"
        render("slides", "Minute 1")
        plan["cuts"][0]["asset"] = "a.mp4"
        plan["assets"]["a.mp4"]["picture_from_us"] = 1_000_000
        render("boundary", "in_us")
        plan["assets"]["a.mp4"]["picture_from_us"] = 0
        plan["cuts"][0]["scene_id"] = "turn away"
        plan["cuts"][1]["scene_key"] = " Turn  Away "
        render("action", "scene is reused")
        plan["cuts"][1]["scene_key"] = "answer"
        plan["frames"] = 72
        plan["cuts"].append({"at": 48, "asset": "b.mp4", "in_us": 83_333, "why": "re-encoded replay"})
        render("replay", "visual replay")


def test_studio_reel():
    check_reel([sys.executable, str(Path(__file__).resolve().parents[1] / "workers/studio_reel.py")])


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[2] == "--search":
        check_search(sys.argv[1])
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[2] == "--voice":
        check_voice(sys.argv[1])
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[2] == "--find":
        check_frame_search(sys.argv[1])
        sys.exit(0)
    if len(sys.argv) == 3:
        check_installed_runtime(sys.argv[1], Path(sys.argv[2]))
    if len(sys.argv) > 1:
        check_reel([sys.argv[1], "studio-reel"])
    else:
        test_studio_reel()
    print("PASS studio-reel frame count, boundary, unique actions and re-encoded replay")

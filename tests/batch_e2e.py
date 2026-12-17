"""Export real V5 and T3 layers, inspect preview pixels and check disabled renders.
Run from the checkout root with Python, ffmpeg, ffprobe and Chromium available.
"""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import cv2
import numpy as np

from golden_e2e import check_draft, golden, load, run, save


def frame_at(path, sec):
    cap = cv2.VideoCapture(str(path))
    try:
        cap.set(cv2.CAP_PROP_POS_MSEC, sec * 1000)
        ok, frame = cap.read()
        assert ok
        return frame
    finally:
        cap.release()


def check(cli, out):
    os.environ["CINECORE_FAST_GFX"] = "1"
    os.environ["CINECORE_PYTHON"] = sys.executable
    os.environ["CINECORE_SFX_MANIFEST"] = str(out / "no-recordings.json")
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ.pop("CINECORE_PROXY_ONLY", None)
    golden(cli, out)
    project = out / "top15_docu"
    common = [
        cli,
        "export",
        "--solved",
        project / "solved.json",
        "--vault",
        project / "vault.json",
        "--out-dir",
        out / "GFX #1",
        "--drafts-root",
        out / "drafts",
        "--register-in-capcut",
        "--captions",
        "--draft-name",
        "Scenes",
    ]
    scenes = [
        dict(
            beat_id=1,
            start_ms=0,
            duration_ms=1500,
            template="titlecard_reveal",
            fps=12,
            data={"title": "Hải đăng", "kicker": "01 / TEST"},
        ),
        dict(
            beat_id=2,
            start_ms=4000,
            duration_ms=4000,
            template="caption_skin",
            fps=12,
            data={},
            transparent=True,
            word_events=[
                {"word": "Tấm", "start_ms": 0, "end_ms": 1500},
                {"word": "ảnh", "start_ms": 1500, "end_ms": 2700},
                {"word": "cũ", "start_ms": 2700, "end_ms": 4000},
            ],
        ),
    ]
    batch = out / "batch.json"
    save(batch, scenes)
    args = [*common, "--gfx-batch", batch, "--max-render", "2"]
    # Invalid intervals must be rejected before a project is registered.
    for bad in (
        dict(beat_id=1, start_ms=1000),
        dict(beat_id=99),
        dict(duration_ms=500),
    ):
        save(batch, [scenes[0], {**scenes[1], **bad}])
        failed = subprocess.run(list(map(str, args)), capture_output=True, timeout=45)
        assert failed.returncode and not (out / "drafts" / "Scenes").exists()
    save(batch, scenes[::-1])
    print(run(*args))
    draft = out / "drafts" / "Scenes"
    signature = check_draft(draft, 20_000_000)
    assert len(signature["V5_MotionGfxOverlay"]) == 2
    assert len(signature["T3_KineticCallouts"]) == 4
    rendered = load(out / "GFX #1" / "rendered_gfx_plan.json")
    paths = [Path(x["rendered_path"]) for x in rendered["html_overlays"]]
    assert [p.suffix for p in paths] == [".mp4", ".webm"]
    assert all(p.stat().st_size > 4096 for p in paths)
    stamps = [p.stat().st_mtime_ns for p in paths]
    print(run(*args))
    assert [p.stat().st_mtime_ns for p in paths] == stamps
    assert len(list((out / "drafts").glob("Scenes*"))) == 2
    preview = out / "review.mp4"
    proxy = out / "proxy.mp4"
    check_args = [
        cli,
        "draft-preview",
        "--draft",
        draft,
        "--height",
        "360",
        # Bars use a different color matrix from testsrc2. Crossing the
        # boundary at 12s previously lost 48 frames on a 30 fps output.
        "--fps",
        "30",
    ]
    info = json.loads(run(*check_args, "--out", preview))
    assert info["overlay_tracks"]["V5"] == 2 and info["text_segments"] == 4
    run(*check_args, "--out", proxy, "--proxy")
    for output in (preview, proxy):
        stamps = sorted(
            float(p["pts_time"])
            for p in json.loads(
                run(
                    "ffprobe",
                    "-v",
                    "error",
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "packet=pts_time",
                    "-of",
                    "json",
                    output,
                )
            )["packets"]
        )
        assert (
            len(stamps) == 600
            and np.max(np.abs(np.array(stamps) - np.arange(600) / 30)) < 1e-4
        )
    assert np.mean(cv2.absdiff(frame_at(preview, 1), frame_at(proxy, 1))) > 40
    # The opaque title is gone. A karaoke glyph changes against a still image.
    f, g = frame_at(preview, 4.8), frame_at(preview, 7.2)
    assert f.shape == (360, 640, 3)
    assert np.mean(cv2.absdiff(f[258:340], g[258:340])) > 1
    assert np.mean(cv2.absdiff(f[:120], frame_at(proxy, 4.8)[:120])) < 30
    assert (
        np.mean(cv2.absdiff(frame_at(preview, 9)[300:345], frame_at(proxy, 9)[300:345]))
        > 1
    )
    print(
        run(
            *common[:-1],
            "NoRenders",
            "--studio-visuals",
            "--auto-gfx",
            "--max-render",
            "0",
        )
    )
    disabled = check_draft(out / "drafts" / "NoRenders", 20_000_000)
    assert not disabled["V5_MotionGfxOverlay"]
    assert not list((out / "GFX #1").rglob("parallax*.mp4"))
    print(
        "PASS V5 / T3, alpha, render limits, cache, draft name collision, composite and proxy previews"
    )


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    if len(sys.argv) > 2:
        check(binary, Path(sys.argv[2]).resolve())
    else:
        with tempfile.TemporaryDirectory(prefix="cinecore-batch-") as tmp:
            check(binary, Path(tmp))

"""Headless GFX integration test. No downloads, user photos, or API keys."""
from pathlib import Path
import json
import os
import subprocess
import sys
import cv2
import numpy as np
from golden_e2e import run, save, ROOT


def test(cli, out):
    out.mkdir(exist_ok=True, parents=True)
    cutout = out / "sample.png"
    film = out / "motion.mp4"
    run("ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
        "color=c=0x20334d:s=640x360:d=1:r=12", "-vf",
        "drawbox=x=232:y=75:w=176:h=210:color=0xf6be52:t=fill,drawbox=x=242:y=88:w=156:h=102:color=0xab4427:t=fill",
        "-c:v", "libx264", film)
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    print(run(sys.executable, "workers/sam2_track.py", "--mode", "track", "--video", film,
              "--start-ms", 0, "--duration-ms", 900, "--fps", 8, "--target", "poster",
              "--out-json", out/"mask.json", "--cutout", cutout))
    rgba = cv2.imread(str(cutout), cv2.IMREAD_UNCHANGED)
    assert rgba.shape[2] == 4 and rgba[:, :, 3].min() == 0 and rgba[:, :, 3].max() > 200
    words = [{"word": "Hồ", "start_ms": 0, "end_ms": 300}, {"word": "sơ", "start_ms": 300, "end_ms": 540},
             {"word": "1997", "start_ms": 540, "end_ms": 1000}]
    save(out/"words.json", words)
    samples = {
        "Titlecard_Reveal": dict(kicker="CINECORE   /   01", title="Dấu mốc 1997", subtitle="Những mảnh ghép đầu tiên"),
        "Split_Diptych": dict(title="Hai thời điểm", left_photo_path=str(cutout), right_photo_path=str(cutout),
                              year_start=1997, year_end=2026),
        "Evidence_Highlight": dict(headline="Hồ sơ 1997", highlight="1997", outlet="CINECORE", badge="SAMPLE"),
        "2D_Cutout_Collage": dict(title="HỒ SƠ", caption="MẪU / 01", cutout_path=str(cutout)),
        "Map_Flight_Route": dict(title="Đường bay", stops=[dict(label="Hà Nội", x=.2, y=.35), dict(label="Đà Nẵng", x=.62, y=.68)]),
        "Archival_Frame": dict(photo_path=str(cutout), title="Một thời đã qua", date="1997", stamp="CLASSIFIED"),
        "Caption_Skin": dict(energy_curve=[.3,.4,.1,.6,.8,.4,.1,.7,.8,.2]),
    }
    for name, data in samples.items():
        target = out / f"{name}.mp4"
        save(out / f"{name}.json", data)
        print(run(cli, "gfx", "--template", name, "--data", out/f"{name}.json", "--fps", 12,
                  "--duration", 1, "--out", target, "--word-events", out/"words.json"), flush=True)
        cap = cv2.VideoCapture(str(target))
        frames = []
        while True:
            ok, frame = cap.read()
            if not ok:
                break
            assert frame.shape == (1080, 1920, 3)
            frames.append(cv2.resize(frame, (480, 270)))
        cap.release()
        assert len(frames) == 12 and frames[8].std() > 5
        assert np.mean(cv2.absdiff(frames[2],frames[9])) > .1, f"Static: {name}"
        if name == "Evidence_Highlight":
            yellow = lambda img: int(np.sum((img[:,:,2] > 185) & (img[:,:,1] > 135) & (img[:,:,0] < 125)))
            assert yellow(frames[-1]) > yellow(frames[5])+15, "Word marker did not advance"
    print("PASS 7 GFX renders and timed highlight")


if __name__ == "__main__":
    test(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())

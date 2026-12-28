import json
import subprocess
from pathlib import Path

from workers.audio_review_packet import build


def test_audio_review_packet_is_bounded_and_listenable(tmp_path: Path):
    source = tmp_path / "source.wav"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=48000", "-t", "3", str(source)], check=True)
    plan = tmp_path / "plan.json"
    plan.write_text(json.dumps({"beats": [{"start_s": 0, "end_s": 1.5, "text": "first"},
                                          {"start_s": 1.5, "end_s": 3, "text": "second"}]}), encoding="utf-8")
    out = tmp_path / "packet"
    report = build(source, out, plan, "low")
    assert len(report["clips"]) == 2
    assert all((out / c["file"]).is_file() for c in report["clips"])
    assert (out / "manifest.json").is_file() and (out / "review_prompt.vi.md").is_file()
    assert report["review_contract"]["listen_before_scoring"] is True

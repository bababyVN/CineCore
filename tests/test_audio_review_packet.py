import json
import subprocess
from pathlib import Path

from workers.audio_review_packet import _minute_windows, build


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


def test_long_audio_samples_each_minute_and_checks_joins():
    beats = [(i, i + 4, str(i), "action") for i in range(0, 1156, 4)]
    for mode, count in (("low", 20), ("medium", 39), ("high", 58)):
        windows = _minute_windows(1156.957, beats, mode)
        assert len(windows) == count
        assert all(0 <= a < b <= 1156.957 and b - a <= 12 for a, b, _, _ in windows)
        assert {int(a // 60) for a, _, label, _ in windows if label.startswith("minute")} == set(range(20))
        if mode != "low":
            assert all(any(a < t < b for a, b, _, _ in windows) for t in range(60, 1156, 60))

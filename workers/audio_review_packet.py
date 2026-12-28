"""Create compact audio clips and a prompt for an audio-capable review model.

Automated loudness checks cannot hear a stray voice, a dead transition or an
emotionally wrong pause. This packet makes those decisions cheap to review in
Claude, ChatGPT, Antigravity or any local multimodal tool without changing the
rendering engine or uploading media.
"""
from __future__ import annotations

import argparse
import json
import math
import subprocess
from pathlib import Path


def _probe(path: Path) -> float:
    out = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "format=duration",
                                   "-of", "default=noprint_wrappers=1:nokey=1", str(path)], text=True)
    return float(out.strip())


def _clip(source: Path, dest: Path, start: float, length: float) -> None:
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-ss", f"{start:.3f}",
                    "-i", str(source), "-t", f"{length:.3f}", "-vn", "-ac", "2", "-ar", "48000",
                    "-c:a", "pcm_s24le", str(dest)], check=True, timeout=180)


def _rms_db(path: Path) -> float:
    # astats keeps this worker dependency-free and fast enough for review clips.
    text = subprocess.run(["ffmpeg", "-nostdin", "-v", "info", "-i", str(path),
                           "-af", "astats=metadata=1:reset=1", "-f", "null", "-"],
                          check=True, stderr=subprocess.PIPE, text=True).stderr
    values = []
    for line in text.splitlines():
        if "RMS level dB:" in line:
            try:
                values.append(float(line.rsplit(":", 1)[1].strip()))
            except ValueError:
                pass
    return round(sum(values) / len(values), 2) if values else -120.0


def build(source: Path, out: Path, plan: Path | None = None, mode: str = "medium") -> dict:
    source = source.resolve(strict=True)
    if source.suffix.lower() not in {".wav", ".mp3", ".aac", ".m4a", ".mp4", ".mov", ".mkv", ".webm"}:
        raise ValueError("input must be a local audio or video file")
    if mode not in {"low", "medium", "high"}:
        raise ValueError("mode must be low, medium or high")
    duration = _probe(source)
    raw = json.loads(plan.read_text("utf-8-sig")) if plan else {}
    beats = raw.get("beats", []) if isinstance(raw, dict) else []
    windows = []
    for i, beat in enumerate(beats):
        try:
            start, end = float(beat["start_s"]), float(beat["end_s"])
        except (KeyError, TypeError, ValueError):
            continue
        if end > start:
            windows.append((max(0.0, start - 0.5), min(duration, end + 0.5),
                            f"beat_{i:03d}", str(beat.get("text", ""))))
    if not windows:
        count = {"low": 4, "medium": 8, "high": 16}[mode]
        step = duration / max(1, count)
        windows = [(i * step, min(duration, (i + 1) * step), f"segment_{i:03d}", "") for i in range(count)]
    limit = {"low": 8, "medium": 16, "high": 32}[mode]
    # Keep the packet bounded while retaining the first, last and editorial beats.
    if len(windows) > limit:
        picks = sorted({0, len(windows) - 1, *(round(i * (len(windows) - 1) / (limit - 1)) for i in range(limit))})
        windows = [windows[i] for i in picks[:limit]]
    out = out.resolve()
    if out.exists():
        raise ValueError("choose a fresh review packet directory")
    out.mkdir(parents=True)
    clips = []
    for index, (start, end, label, text) in enumerate(windows):
        length = min(12.0, max(0.25, end - start))
        path = out / f"{index:03d}-{label}.wav"
        _clip(source, path, start, length)
        clips.append({"index": index, "file": path.name, "start_s": round(start, 3),
                      "end_s": round(start + length, 3), "label": label, "beat_text": text,
                      "rms_dbfs": _rms_db(path)})
    manifest = {"schema": 1, "source": str(source), "duration_s": round(duration, 3),
                "mode": mode, "clips": clips,
                "review_contract": {"listen_before_scoring": True,
                    "score_0_to_5": ["voice intelligibility", "voice performance and identity",
                                     "breath and pause intent", "source sound relevance",
                                     "transition timing", "contrast and silence", "emotional truth"],
                    "hard_flags": ["unwanted voice", "voice identity drift", "masked line", "click/pop",
                                   "repeated phrase", "music fighting the image", "missing room tone"],
                    "return": "JSON with overall_score, hard_flags, keep_clips, replace_clips and timestamped fixes"}}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False), encoding="utf-8")
    prompt = """# Audio review packet\n\nNghe từng WAV trước khi chấm. Đừng suy ra chất lượng từ LUFS.\n\nVới mỗi clip, ghi timestamp và trả lời ngắn gọn. Ưu tiên tiếng cảnh, voice performance và khoảng lặng có lý do. Kiểm tra breath, emphasis, identity và các điểm đổi sound. Cờ hard_flags phải chặn PASS nếu có giọng ngoài ý muốn, voice identity drift, câu bị che, click/pop hoặc nhạc lặp vô nghĩa.\n\nTrả JSON theo schema trong `manifest.json` với điểm 0–5 cho bảy tiêu chí, clip cần giữ, clip cần thay và các sửa đổi có thể thực hiện.\n"""
    (out / "review_prompt.vi.md").write_text(prompt, encoding="utf-8")
    return manifest


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=Path, required=True)
    ap.add_argument("--plan", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--mode", choices=("low", "medium", "high"), default="medium")
    args = ap.parse_args()
    print(json.dumps(build(args.input, args.out, args.plan, args.mode), ensure_ascii=False))


if __name__ == "__main__":
    main()

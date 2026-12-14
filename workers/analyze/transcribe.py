from __future__ import annotations

from pathlib import Path
import gc
import importlib.util
import json
import subprocess
import sys
import tempfile
import torch

from .motion_physics import _read_wav_as_float32

def _fmt_srt_time(sec: float) -> str:
    ms_total = max(0, int(round(sec * 1000.0)))
    h = ms_total // 3_600_000
    m = (ms_total % 3_600_000) // 60_000
    s = (ms_total % 60_000) // 1000
    ms = ms_total % 1000
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"


def transcribe_audio_to_srt(audio_path: Path, out_srt: Path, words_out: Path | None = None) -> None:
    if not audio_path.is_file():
        raise FileNotFoundError(f"Audio file not found: {audio_path}")
    from faster_whisper import WhisperModel

    device = "cuda" if torch.cuda.is_available() else "cpu"
    compute_type = "float16" if device == "cuda" else "int8"
    w_model = WhisperModel("small", device=device, compute_type=compute_type)
    word_events: list[dict] = []
    with tempfile.TemporaryDirectory(prefix="cc_srt_") as tmpd:
        tmp_wav = Path(tmpd) / "voice_16k.wav"
        subprocess.run(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(audio_path), "-vn", "-ac", "1", "-ar", "16000", str(tmp_wav)],
            check=True,
        )
        audio_np = _read_wav_as_float32(tmp_wav)
        use_words = words_out is not None
        segments, _ = (
            w_model.transcribe(audio_np, beam_size=2, vad_filter=True, word_timestamps=use_words)
            if audio_np.size > 0
            else ([], None)
        )
        lines: list[str] = []
        idx = 1
        for seg in segments:
            txt = (seg.text or "").strip()
            if not txt:
                continue
            lines.append(f"{idx}\n{_fmt_srt_time(seg.start)} --> {_fmt_srt_time(seg.end)}\n{txt}\n")
            idx += 1
            if use_words and getattr(seg, "words", None):
                for w in seg.words:
                    wt = (getattr(w, "word", "") or "").strip()
                    if not wt:
                        continue
                    word_events.append({
                        "word": wt,
                        "start_ms": max(0, int(round(float(w.start) * 1000.0))),
                        "end_ms": max(0, int(round(float(w.end) * 1000.0))),
                    })

    out_srt.parent.mkdir(parents=True, exist_ok=True)
    out_srt.write_text("\n".join(lines), encoding="utf-8")
    if words_out is not None:
        words_out.parent.mkdir(parents=True, exist_ok=True)
        words_out.write_text(json.dumps(word_events, ensure_ascii=False, indent=2), encoding="utf-8")
    del w_model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()


def separate_stem_mode(input_path: Path, out_wav: Path, start_ms: int = 0, duration_ms: int = 0) -> None:
    """Isolate clean spoken dialogue stem for Quote clips (Demucs if installed, else deterministic FFmpeg DSP)."""
    if not input_path.is_file():
        raise FileNotFoundError(f"Media file not found for stem separation: {input_path}")
    out_wav.parent.mkdir(parents=True, exist_ok=True)

    trim_args: list[str] = []
    if start_ms > 0:
        trim_args.extend(["-ss", f"{start_ms / 1000.0:.3f}"])
    if duration_ms > 0:
        trim_args.extend(["-t", f"{duration_ms / 1000.0:.3f}"])

    if importlib.util.find_spec("demucs") is not None:
        with tempfile.TemporaryDirectory(prefix="cc_demucs_") as tmpd:
            tmp_src = Path(tmpd) / "slice.wav"
            subprocess.run(
                ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *trim_args, "-i", str(input_path), "-vn", "-ac", "2", "-ar", "44100", str(tmp_src)],
                check=True,
            )
            use_cuda = False
            if torch.cuda.is_available():
                try:
                    free_b, _ = torch.cuda.mem_get_info()
                    use_cuda = free_b >= 3_000_000_000
                except Exception:
                    use_cuda = False
            d_dev = "cuda" if use_cuda else "cpu"
            demux_out = Path(tmpd) / "out"
            subprocess.run(
                [sys.executable, "-m", "demucs", "--two-stems=vocals", "-d", d_dev, "-o", str(demux_out), str(tmp_src)],
                check=True,
            )
            vocals_files = list(demux_out.rglob("vocals.wav"))
            if vocals_files:
                subprocess.run(
                    ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(vocals_files[0]), "-ac", "2", "-ar", "48000", str(out_wav)],
                    check=True,
                )
                return

    # Deterministic FFmpeg vocal-isolation DSP chain
    subprocess.run(
        [
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
            *trim_args,
            "-i", str(input_path),
            "-vn",
            "-af", "highpass=f=110,lowpass=f=6800,afftdn=nf=-25,acompressor=threshold=-20dB:ratio=3:attack=5:release=80,loudnorm=I=-16:TP=-1.5:LRA=11",
            "-ac", "2", "-ar", "48000",
            str(out_wav),
        ],
        check=True,
    )

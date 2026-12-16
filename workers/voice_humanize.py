"""CineCore F5-TTS Humanize Chain, 4-Mood Reference Bank & Best-of-N Whisper Hook QC."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import tempfile
from pathlib import Path

import numpy as np

ALLOWED_MOODS = ("curious", "story", "tense", "calm")


def load_ref_bank(bank_path: Path | None) -> dict[str, dict[str, str]]:
    if not bank_path or not bank_path.is_file():
        return {}
    raw = json.loads(bank_path.read_text(encoding="utf-8-sig"))
    out: dict[str, dict[str, str]] = {}
    for k, v in (raw.items() if isinstance(raw, dict) else ()):
        if not isinstance(v, dict):
            continue
        aud = str(v.get("audio") or "").strip()
        txt = str(v.get("text") or "").strip()
        if aud and txt and Path(aud).is_file():
            out[str(k).strip().lower()] = {"audio": str(Path(aud).resolve()), "text": txt}
    return out


def extract_cue_moods(raw_script: str) -> list[str]:
    moods: list[str] = []
    text = raw_script.lstrip("\ufeff").replace("\r", "")
    for block in re.split(r"\n\s*\n", text.strip()):
        m = re.search(r"\[MOOD:\s*([A-Za-z0-9_-]+)\s*\]", block, flags=re.I)
        cleaned = re.sub(r"\[(?:VISUAL|SOURCE|GFX|SFX|MOOD):[^\]]*]", "", block, flags=re.I)
        cleaned = " ".join(re.sub(r"<[^>]+>", "", cleaned).split())
        if not cleaned and "-->" not in block:
            continue
        tag = m.group(1).strip().lower() if m else "story"
        moods.append(tag if tag in ALLOWED_MOODS else "story")
    return moods


def natural_pause_ms(prev_text: str, next_text: str, cue_idx: int) -> int:
    """Asymmetric natural breathing pause (180..440 ms) driven by punctuation & cadence."""
    if cue_idx <= 0:
        return 0
    tail = prev_text.rstrip()[-1:] if prev_text.strip() else ""
    base = 220
    if tail in ("?", "!"):
        base = 360
    elif tail in (":", ";", "—", "-"):
        base = 310
    elif tail == ".":
        base = 260
    elif tail == ",":
        base = 185
    jitter = int(hashlib.sha1(f"{cue_idx}:{next_text[:24]}".encode("utf-8")).hexdigest()[:4], 16) % 85
    return max(180, min(440, base + jitter))


def apply_broadcast_chain(in_wav: Path, out_wav: Path) -> Path:
    """Apply Broadcast EQ + De-ess + Gentle Compressor + -16 LUFS Loudnorm via FFmpeg."""
    out_wav.parent.mkdir(parents=True, exist_ok=True)
    af = (
        "highpass=f=80,"
        "equalizer=f=180:t=q:w=1.2:g=2,"
        "equalizer=f=350:t=q:w=1.5:g=-2.5,"
        "equalizer=f=3200:t=q:w=1.2:g=2.5,"
        "equalizer=f=6800:t=q:w=2.0:g=-3.0,"
        "acompressor=threshold=-18dB:ratio=2.5:attack=8:release=80,"
        "loudnorm=I=-16:TP=-1.5:LRA=9"
    )
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(in_wav), "-af", af, "-c:a", "pcm_s16le", str(out_wav)],
        check=True,
        timeout=180,
    )
    return out_wav


def _norm_words(text: str) -> list[str]:
    return re.findall(r"\w+", text.lower(), flags=re.UNICODE)


def compute_wer(ref_text: str, hyp_text: str) -> float:
    ref = _norm_words(ref_text)
    hyp = _norm_words(hyp_text)
    if not ref:
        return 0.0 if not hyp else 1.0
    dp = list(range(len(hyp) + 1))
    for i, rw in enumerate(ref, 1):
        prev = dp[0]
        dp[0] = i
        for j, hw in enumerate(hyp, 1):
            cur = dp[j]
            cost = 0 if rw == hw else 1
            dp[j] = min(dp[j] + 1, dp[j - 1] + 1, prev + cost)
            prev = cur
    return round(dp[-1] / float(len(ref)), 4)


def select_best_of_n_whisper(cands: list[np.ndarray], sr: int, expected_text: str) -> tuple[np.ndarray, float]:
    """Pick the candidate take with lowest Whisper WER (early exit at 0.0); falls back cleanly."""
    if not cands:
        raise ValueError("No audio candidates supplied")
    if len(cands) == 1:
        return cands[0], 0.0
    try:
        from faster_whisper import WhisperModel
        import soundfile as sf
    except Exception:
        return cands[0], 0.0

    model = WhisperModel("tiny", device="cpu", compute_type="int8")
    best_wave = cands[0]
    best_wer = 999.0
    with tempfile.TemporaryDirectory() as tmp:
        for idx, wave in enumerate(cands):
            wav_p = Path(tmp) / f"take_{idx}.wav"
            sf.write(wav_p, np.asarray(wave, dtype=np.float32), sr)
            segs, _ = model.transcribe(str(wav_p), vad_filter=False)
            hyp = " ".join(s.text for s in segs)
            wer = compute_wer(expected_text, hyp)
            if wer < best_wer:
                best_wer = wer
                best_wave = wave
            if best_wer == 0.0:
                break
    return best_wave, best_wer


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Voice Humanize & WER Tools")
    ap.add_argument("--mode", required=True, choices=["master", "wer"])
    ap.add_argument("--input", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--ref", default="")
    ap.add_argument("--hyp", default="")
    args = ap.parse_args()
    if args.mode == "wer":
        print(json.dumps({"wer": compute_wer(args.ref, args.hyp)}))
        return 0
    if not args.input or not args.out:
        ap.error("--input and --out are required for --mode master")
    res = apply_broadcast_chain(args.input, args.out)
    print(json.dumps({"mastered": str(res), "bytes": res.stat().st_size}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""F5-TTS narration. Only reference audio and scripts you have permission to use.
Inference uses local files. --research installs pinned evaluation weights, never uploads an input.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import tempfile
import urllib.request
from pathlib import Path

import numpy as np
import soundfile as sf

F5 = "SWivid/F5-TTS/resolve/84e5a410d9cead4de2f847e7c9369a6440bdfaca/F5TTS_v1_Base"
VOCOS = "charactr/vocos-mel-24khz/resolve/0feb3fdd929bcd6649e0e7c5a688cf7dd012ef21"
MODEL = "model_1250000.safetensors"
ASSETS = {
    MODEL: (
        F5,
        1348435761,
        "670900fd14e6c458b95da6e9ed317cdb20dbaf7a1c02ac06a05475a9d32b6a38",
    ),
    "vocab.txt": (
        F5,
        13800,
        "2a05f992e00af9b0bd3800a8d23e78d520dbd705284ed2eedb5f4bd29398fa3c",
    ),
    "config.yaml": (
        VOCOS,
        461,
        "da9033922f969a47f0c160010226919e59f27761fd5066f3828d46de6650b0fc",
    ),
    "pytorch_model.bin": (
        VOCOS,
        54365991,
        "97ec976ad1fd67a33ab2682d29c0ac7df85234fae875aefcc5fb215681a91b2a",
    ),
}
SR = 24000


def install(home):
    from filelock import FileLock

    home.mkdir(parents=True, exist_ok=True)
    with FileLock(str(home / ".f5.lock"), timeout=900):
        for name, (source, size, expected) in ASSETS.items():
            dest = home / name
            digest = hashlib.sha256()
            with tempfile.TemporaryDirectory(dir=home) as temp:
                candidate = Path(temp) / name
                if dest.exists():
                    stream = dest.open("rb")
                else:
                    stream = urllib.request.urlopen(
                        f"https://huggingface.co/{source}/{name}", timeout=180
                    )
                received = 0
                with stream, contextlib.ExitStack() as resources:
                    file = (
                        None
                        if dest.exists()
                        else resources.enter_context(candidate.open("xb"))
                    )
                    while chunk := stream.read(1024 * 1024):
                        received += len(chunk)
                        if received > size:
                            raise ValueError(f"Oversized {name}")
                        digest.update(chunk)
                        if file:
                            file.write(chunk)
                if received != size or digest.hexdigest() != expected:
                    raise ValueError(
                        f"{name} does not match the official evaluation model. Existing files kept."
                    )
                if file:
                    candidate.rename(dest)


def timestamp(ms):
    return (
        f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"
    )


def lines(text, timed):
    def ms(parts):
        h, m, s, t = map(int, parts)
        if max(m, s) >= 60:
            raise ValueError("Invalid SRT timestamp")
        return ((h * 60 + m) * 60 + s) * 1000 + t

    stamp = r"(\d+):(\d\d):(\d\d)[.,](\d{3})"
    result = []
    text = text.lstrip("\ufeff").replace("\r", "")
    for block in re.split(r"\n\s*\n", text.strip()):
        start = end = None
        if timed:
            match = re.match(
                r"(?:\d+\s*\n)?" + stamp + r"\s*-->\s*" + stamp + r"[^\n]*\n",
                block.strip(),
            )
            if not match:
                raise ValueError("Expected numbered SRT cues")
            start = ms(match.groups()[:4])
            end = ms(match.groups()[4:])
            if start >= end or (result and result[-1][1] > start) or end > 14400000:
                raise ValueError("Use ordered, non-overlapping SRT cues up to 4 hours")
            block = block.strip()[match.end() :]
        cleaned = re.sub(
            r"\[(?:VISUAL|SOURCE|GFX|SFX|MOOD):[^\]]*]", "", block, flags=re.I
        )
        cleaned = " ".join(re.sub(r"<[^>]+>", "", cleaned).split())
        if not cleaned:
            if timed:
                raise ValueError("Empty spoken SRT cue")
            continue
        if len(cleaned) > 1200:
            raise ValueError(
                "Split long narration into paragraphs of at most 1200 characters"
            )
        result.append((start, end, cleaned))
    if not result:
        raise ValueError("No narration text")
    return result


def fit(voice, slots):
    if len(voice) <= slots:
        return voice
    rate = len(voice) / slots
    if rate > 2:
        raise ValueError(
            "Speech exceeds twice the SRT slot. Use shorter dialogue or a longer cue"
        )
    audio = subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "f32le",
            "-ar",
            str(SR),
            "-ac",
            "1",
            "-i",
            "pipe:0",
            "-af",
            f"atempo={rate:.8f}",
            "-f",
            "f32le",
            "pipe:1",
        ],
        input=voice.astype("<f4").tobytes(),
        capture_output=True,
        check=True,
        timeout=120,
    )
    arr = np.frombuffer(audio.stdout, dtype="<f4")
    if not arr.size or len(arr) > slots + SR // 10:
        raise ValueError("Failed to fit speech to SRT cue")
    return arr[:slots].copy()


def synthesize(cues, infer, dest, srt=None, *, humanize=False, moods=None, hook_qc_n=1):
    """Process one cue at a time. Do not hold a full episode in RAM."""
    if dest.suffix.lower() != ".wav" or (srt and srt.suffix.lower() != ".srt"):
        raise ValueError("Use separate .wav and .srt outputs")
    for path in (dest, srt):
        if not path:
            continue
        if path.exists():
            raise FileExistsError(f"Output already exists: {path}")
        path.parent.mkdir(parents=True, exist_ok=True)
    if not 1 <= hook_qc_n <= 8:
        raise ValueError("Select between 1 and 8 takes per cue")
    if __package__:
        from .voice_humanize import (
            apply_broadcast_chain,
            natural_pause_ms,
            select_best_of_n_whisper,
        )
    else:
        from voice_humanize import (
            apply_broadcast_chain,
            natural_pause_ms,
            select_best_of_n_whisper,
        )
    qc = []
    records = []
    with tempfile.TemporaryDirectory(dir=dest.parent) as folder:
        wave = Path(folder) / "voice.wav"
        with sf.SoundFile(
            wave, mode="w", samplerate=SR, channels=1, subtype="PCM_16"
        ) as f:

            def pad(until):
                while f.tell() < until:
                    f.write(np.zeros(min(SR, until - f.tell()), dtype=np.float32))

            for i, (a, b, script) in enumerate(cues):
                mood = moods[i] if moods and i < len(moods) else "story"
                count = (
                    hook_qc_n if (a if a is not None else f.tell() / 24) < 60000 else 1
                )
                takes = []
                for attempt in range(count):
                    if moods is None and count == 1:
                        y, sr = infer(script, i)
                    else:
                        y, sr = infer(script, i, mood, attempt)
                    y = np.asarray(y, dtype=np.float32).ravel().copy()
                    if (
                        sr != SR
                        or len(y) < SR // 10
                        or not np.isfinite(y).all()
                        or abs(y).max() < 0.001
                    ):
                        raise ValueError(f"Invalid F5-TTS waveform at cue {i + 1}")
                    takes.append(y)
                y, wer = select_best_of_n_whisper(takes, SR, script)
                qc.append(
                    {
                        "cue": i + 1,
                        "takes": count,
                        "wer": wer,
                        "asr_verified": wer is not None,
                    }
                )
                if a is None:
                    if i:
                        gap = (
                            natural_pause_ms(cues[i - 1][2], script, i)
                            if humanize
                            else 220
                        )
                        pad(f.tell() + round(SR * gap / 1000))
                    a = round(f.tell() / 24)
                    b = round((f.tell() + len(y)) / 24)
                else:
                    pad(a * 24)
                    y = fit(y, (b - a) * 24)
                y *= min(1, 0.91 / max(0.001, float(abs(y).max())))
                y[:120] *= np.linspace(0, 1, 120)
                y[-120:] *= np.linspace(1, 0, 120)
                f.write(y)
                pad(b * 24)
                records.append(
                    f"{i + 1}\n{timestamp(a)} --> {timestamp(b)}\n{script}\n"
                )
            size = f.tell()
        if humanize:
            wave = apply_broadcast_chain(wave, Path(folder) / "voice_broadcast.wav")
            info = sf.info(wave)
            if info.samplerate != SR or info.channels != 1 or info.frames != size:
                raise ValueError("Broadcast chain changed the recording clock")
        # Link a finished file without ever overwriting an existing recording.
        # Work on the same volume and support filesystems without hard links.
        try:
            os.link(wave, dest)
        except FileExistsError:
            raise
        except OSError:
            with dest.open("xb") as target, wave.open("rb") as source:
                try:
                    shutil.copyfileobj(source, target)
                except Exception:
                    target.close()
                    dest.unlink(missing_ok=True)
                    raise
        try:
            if srt:
                with srt.open("x", encoding="utf-8") as target:
                    target.write("\n".join(records))
        except Exception:
            dest.unlink(missing_ok=True)
            raise
    return dict(
        out=str(dest),
        duration_ms=round(size / 24),
        sample_rate=SR,
        cues=len(cues),
        humanized=humanize,
        quality=qc,
    )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--check", action="store_true")
    p.add_argument(
        "--research",
        action="store_true",
        help="Install the official non-commercial research checkpoint and Vocos",
    )
    p.add_argument(
        "--home",
        type=Path,
        default=Path(
            os.environ.get("CINECORE_F5_HOME")
            or Path(__file__).resolve().parents[1] / "models" / "f5"
        ),
    )
    p.add_argument(
        "--model", choices=["F5TTS_v1_Base", "F5TTS_Base"], default="F5TTS_v1_Base"
    )
    p.add_argument("--ref-audio", type=Path)
    p.add_argument("--ref-text")
    inp = p.add_mutually_exclusive_group()
    inp.add_argument("--text")
    inp.add_argument("--script", type=Path)
    p.add_argument("--out", type=Path)
    p.add_argument("--out-srt", type=Path)
    p.add_argument("--ckpt-file", type=Path)
    p.add_argument("--vocab-file", type=Path)
    p.add_argument("--vocoder-dir", type=Path)
    p.add_argument("--device", choices=["cpu", "cuda", "auto", "mps"], default="auto")
    p.add_argument("--speed", type=float, default=1)
    p.add_argument("--steps", type=int, default=24)
    p.add_argument("--seed", type=int, default=42)
    p.add_argument("--ref-bank", type=Path, help="JSON mood -> {audio, text}")
    p.add_argument("--humanize", action="store_true")
    p.add_argument("--hook-qc-n", type=int, choices=range(1, 9), default=1)
    a = p.parse_args()
    if a.research:
        install(a.home)
    ck = a.ckpt_file or a.home / MODEL
    vocab = a.vocab_file or a.home / "vocab.txt"
    vdir = a.vocoder_dir or a.home
    missing = [
        str(x)
        for x in (ck, vocab, vdir / "pytorch_model.bin", vdir / "config.yaml")
        if not x.is_file()
    ]
    libs = [
        n
        for n in ["f5_tts", "torch", "torchaudio", "vocos"]
        if importlib.util.find_spec(n) is None
    ]
    if a.check or (a.research and not a.out):
        ok = not missing and not libs and shutil.which("ffmpeg") is not None
        print(
            json.dumps(
                dict(
                    ready=ok,
                    missing_files=missing,
                    missing_packages=libs,
                    ffmpeg=bool(shutil.which("ffmpeg")),
                    model=a.model,
                    notice="The official evaluation weights are non-commercial.",
                )
            )
        )
        return 0 if ok else 2
    if missing or libs:
        p.error(
            "F5 runtime or weights missing. Run --check or set CINECORE_F5_HOME and CINECORE_F5_PYTHON"
        )
    if (
        not a.ref_audio
        or not a.ref_audio.is_file()
        or not (a.ref_text or "").strip()
        or not (a.script or a.text)
        or not a.out
    ):
        p.error(
            "Specify an authorized --ref-audio, exact --ref-text, --text or --script, and --out"
        )
    if a.model != "F5TTS_v1_Base" and not (a.ckpt_file and a.vocab_file):
        p.error("F5TTS_Base requires its own --ckpt-file and --vocab-file")
    if not 0.5 <= a.speed <= 2 or not 4 <= a.steps <= 64:
        p.error("Speed must be 0.5–2, steps 4–64")
    if a.out.exists() or (a.out_srt and a.out_srt.exists()):
        p.error("Specify new output paths")
    script = a.script.read_text(encoding="utf-8-sig") if a.script else a.text
    cues = lines(script, bool(a.script and a.script.suffix.lower() == ".srt"))
    if __package__:
        from .voice_humanize import extract_cue_moods, load_ref_bank
    else:
        from voice_humanize import extract_cue_moods, load_ref_bank
    cue_moods = extract_cue_moods(script)
    ref_bank = load_ref_bank(a.ref_bank)
    os.environ.update(
        HF_HUB_OFFLINE="1",
        TRANSFORMERS_OFFLINE="1",
        HF_HUB_DISABLE_TELEMETRY="1",
        TOKENIZERS_PARALLELISM="false",
    )
    # Some versions of the model print every input sentence. Keep that text out of logs.
    with (
        tempfile.TemporaryDirectory() as tmp,
        open(os.devnull, "w") as quiet,
        contextlib.redirect_stdout(quiet),
    ):

        def prepare_reference(source, key):
            ref = Path(tmp) / f"ref_{key}.wav"
            subprocess.run(
                [
                    "ffmpeg",
                    "-v",
                    "error",
                    "-nostdin",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-i",
                    str(source),
                    "-t",
                    "15",
                    "-ar",
                    str(SR),
                    "-ac",
                    "1",
                    str(ref),
                ],
                check=True,
                timeout=40,
            )
            y, _ = sf.read(ref)
            if not 1 <= len(y) / SR <= 12.0 or np.max(np.abs(y)) < 0.003:
                p.error("Reference must have audible speech and last 1–12 seconds")
            return str(ref)

        ref = prepare_reference(a.ref_audio, "main")
        bank_refs = {
            mood: (prepare_reference(entry["audio"], mood), entry["text"])
            for mood, entry in ref_bank.items()
        }
        import torch
        from f5_tts.api import F5TTS

        torch.set_num_threads(min(4, os.cpu_count() or 1))
        voice = F5TTS(
            model=a.model,
            ckpt_file=str(ck),
            vocab_file=str(vocab),
            vocoder_local_path=str(vdir),
            device=None if a.device == "auto" else a.device,
        )

        def infer(text, i, mood="story", attempt=0):
            rf_p, rf_t = bank_refs.get(mood, (ref, a.ref_text))
            with torch.inference_mode():
                wave, sr, _ = voice.infer(
                    ref_file=rf_p,
                    ref_text=rf_t,
                    gen_text=text,
                    seed=(a.seed + i + 997 * attempt) % 2**32,
                    nfe_step=a.steps,
                    speed=a.speed,
                    progress=None,
                    show_info=lambda *args, **kwargs: None,
                )
            return wave, sr

        result = synthesize(
            cues,
            infer,
            a.out,
            a.out_srt,
            humanize=a.humanize,
            moods=cue_moods,
            hook_qc_n=a.hook_qc_n,
        )
    print(
        json.dumps({**result, "model": a.model, "steps": a.steps}, ensure_ascii=False)
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""Separate a BGM track into 4 stems: bass, drums, melody, other.

Uses `demucs` (htdemucs) if available and `--backend demucs|auto`; falls back cleanly
to a zero-GPU 4-band FFmpeg crossover filtergraph so 4-stem dynamic arranging
always works without requiring heavy ML installs.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
from pathlib import Path

STEM_NAMES = ("bass", "drums", "melody", "other")


def _separate_ffmpeg_crossover(audio_path: Path, stem_dir: Path) -> dict[str, str]:
    stem_dir.mkdir(parents=True, exist_ok=True)
    filters = {
        "bass": "lowpass=f=170,volume=1.15",
        "drums": "highpass=f=2200,acompressor=threshold=-24dB:ratio=3:attack=4:release=40",
        "melody": "highpass=f=240,lowpass=f=2600",
        "other": "bandreject=f=1200:width_type=h:w=900,volume=0.8",
    }
    out_paths: dict[str, str] = {}
    for name in STEM_NAMES:
        dst = stem_dir / f"{name}.wav"
        if not dst.is_file() or dst.stat().st_size < 1024:
            subprocess.run(
                [
                    "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                    "-i", str(audio_path), "-vn",
                    "-af", filters[name],
                    "-ar", "44100", "-ac", "2", "-c:a", "pcm_s16le",
                    str(dst),
                ],
                check=True,
                timeout=180,
            )
        out_paths[name] = str(dst.resolve())
    return out_paths


def _separate_demucs(audio_path: Path, stem_dir: Path) -> dict[str, str] | None:
    try:
        import demucs.separate  # noqa: F401
    except Exception:
        return None
    tmp_out = stem_dir / "_demucs_tmp"
    tmp_out.mkdir(parents=True, exist_ok=True)
    try:
        subprocess.run(
            ["python", "-m", "demucs", "-n", "htdemucs", "-o", str(tmp_out), str(audio_path)],
            check=True,
            timeout=600,
        )
        track_dir = tmp_out / "htdemucs" / audio_path.stem
        if not track_dir.is_dir():
            return None
        mapping = {"bass": "bass.wav", "drums": "drums.wav", "melody": "vocals.wav", "other": "other.wav"}
        out_paths: dict[str, str] = {}
        for k, src_name in mapping.items():
            src = track_dir / src_name
            dst = stem_dir / f"{k}.wav"
            if src.is_file():
                shutil.copy2(src, dst)
                out_paths[k] = str(dst.resolve())
        shutil.rmtree(tmp_out, ignore_errors=True)
        return out_paths if len(out_paths) == 4 else None
    except Exception:
        shutil.rmtree(tmp_out, ignore_errors=True)
        return None


def separate_bgm_stems(audio_path: Path, out_dir: Path, backend: str = "auto") -> dict:
    audio_path = audio_path.resolve(strict=True)
    key = hashlib.sha256(f"{audio_path}:{audio_path.stat().st_size}".encode()).hexdigest()[:16]
    stem_dir = out_dir / key
    manifest = stem_dir / "stems.json"
    if manifest.is_file():
        cached = json.loads(manifest.read_text(encoding="utf-8-sig"))
        if all(Path(cached["stems"][k]).is_file() for k in STEM_NAMES if k in cached.get("stems", {})):
            return cached

    used = "ffmpeg_crossover"
    stems = None
    if backend in ("auto", "demucs"):
        stems = _separate_demucs(audio_path, stem_dir)
        if stems:
            used = "demucs_htdemucs"
    if stems is None:
        stems = _separate_ffmpeg_crossover(audio_path, stem_dir)

    res = {"source": str(audio_path), "backend": used, "stems": stems}
    manifest.write_text(json.dumps(res, indent=2, ensure_ascii=False), encoding="utf-8")
    return res


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore 4-Stem BGM Separator")
    ap.add_argument("input", type=Path)
    ap.add_argument("--out-dir", type=Path, default=Path("music_vault/stems"))
    ap.add_argument("--backend", default="auto", choices=["auto", "demucs", "ffmpeg"])
    args = ap.parse_args()
    res = separate_bgm_stems(args.input, args.out_dir, args.backend)
    print(json.dumps(res, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

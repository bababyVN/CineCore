"""Populate CineCore music_vault/ with 4 mood categories (epic_tribute, investigative_dark,
documentary_warm, tension_rising) using local royalty-free BGM, optional Internet Archive
CC0/Public Domain MP3s, and multi-section FFmpeg dynamic cinema beds (with real low,
rolling, hard_stop, and climax phases) so MusicStructureMap & 4-stem arranging always shine.
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import urllib.parse
import urllib.request
from pathlib import Path

MOODS = ("epic_tribute", "investigative_dark", "documentary_warm", "tension_rising")
MOOD_FREQS = {
    "epic_tribute": (110, 165, 220, 330),
    "investigative_dark": (73, 110, 147, 155),
    "documentary_warm": (130, 196, 261, 329),
    "tension_rising": (98, 147, 196, 293),
}


def _synth_dynamic_cinema_track(out_wav: Path, mood: str, variant: int = 1) -> None:
    """Synthesize a 42s 4-phase dynamic score (low -> rolling -> hard_stop -> climax drop)."""
    f1, f2, f3, f4 = MOOD_FREQS[mood]
    shift = 1.0 if variant == 1 else 1.12
    f1, f2, f3, f4 = round(f1 * shift, 2), round(f2 * shift, 2), round(f3 * shift, 2), round(f4 * shift, 2)
    fg = (
        f"sine=f={f1}:d=14:r=44100[l1];"
        f"sine=f={f2}:d=14:r=44100[l2];"
        f"[l1][l2]amix=inputs=2:weights=1 0.5,lowpass=f=600,volume=0.22,afade=t=in:d=1.2[low];"
        f"sine=f={f1}:d=10:r=44100[r1];"
        f"sine=f={f3}:d=10:r=44100[r2];"
        f"[r1][r2]amix=inputs=2:weights=1 0.8,tremolo=f=4.5:d=0.65,volume=0.45[roll];"
        f"anullsrc=r=44100:cl=mono:d=1.6[stop];"
        f"sine=f={f1}:d=16:r=44100[c1];"
        f"sine=f={f2}:d=16:r=44100[c2];"
        f"sine=f={f4}:d=16:r=44100[c3];"
        f"[c1][c2][c3]amix=inputs=3:weights=1 0.8 0.7,tremolo=f=2.0:d=0.35,volume=0.90,afade=t=out:st=14:d=2[climax];"
        f"[low][roll][stop][climax]concat=n=4:v=0:a=1,aformat=channel_layouts=stereo[out]"
    )
    out_wav.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-filter_complex", fg, "-map", "[out]", "-ar", "44100", "-c:a", "pcm_s16le", str(out_wav)],
        check=True,
        timeout=60,
    )


def _fetch_ia_cc0_tracks(dest_dir: Path, mood: str, max_dl: int = 1) -> int:
    kw_map = {
        "epic_tribute": "orchestral instrumental epic",
        "investigative_dark": "dark ambient drone synth",
        "documentary_warm": "ambient acoustic instrumental",
        "tension_rising": "suspense electronic pulse",
    }
    q = urllib.parse.quote(f'mediatype:audio AND (licenseurl:*publicdomain* OR licenseurl:*zero*) AND ({kw_map[mood]})')
    url = f"https://archive.org/advancedsearch.php?q={q}&fl[]=identifier&rows=6&output=json"
    saved = 0
    try:
        req = urllib.request.Request(url, headers={"User-Agent": "CineCore-MusicSeed/10.0"})
        with urllib.request.urlopen(req, timeout=8) as r:
            docs = (json.loads(r.read().decode("utf-8", errors="replace")).get("response") or {}).get("docs") or []
        for doc in docs:
            if saved >= max_dl:
                break
            ident = str(doc.get("identifier") or "").strip()
            if not ident:
                continue
            meta_url = f"https://archive.org/metadata/{urllib.parse.quote(ident)}/files"
            with urllib.request.urlopen(urllib.request.Request(meta_url, headers={"User-Agent": "CineCore-MusicSeed/10.0"}), timeout=8) as mr:
                files = json.loads(mr.read().decode("utf-8", errors="replace")).get("result") or []
            mp3 = next((f for f in files if str(f.get("name", "")).lower().endswith(".mp3") and 200_000 <= int(f.get("size", 0) or 0) <= 9_000_000), None)
            if not mp3:
                continue
            dl_url = f"https://archive.org/download/{urllib.parse.quote(ident)}/{urllib.parse.quote(mp3['name'])}"
            out_mp3 = dest_dir / f"ia_{ident[:18]}.mp3"
            if out_mp3.is_file():
                saved += 1
                continue
            with urllib.request.urlopen(urllib.request.Request(dl_url, headers={"User-Agent": "CineCore-MusicSeed/10.0"}), timeout=20) as fr:
                data = fr.read(9_500_000)
            if len(data) >= 100_000:
                out_mp3.write_bytes(data)
                out_mp3.with_suffix(".music.json").write_text(json.dumps({"mood": mood, "license": "Public Domain / CC0", "credit": f"archive.org/details/{ident}"}), encoding="utf-8")
                saved += 1
    except Exception:
        pass
    return saved


def seed_music_vault(vault_dir: Path, fetch_online: bool = True) -> dict:
    vault_dir.mkdir(parents=True, exist_ok=True)
    local_seeds = [
        ("epic_tribute", Path("projects/nmb_v5_shared/bgm/ia_ef1528a16a.mp3")),
        ("documentary_warm", Path("projects/nmb_v5_shared/bgm/ambience_cinema_bed.wav")),
    ]
    for mood, src in local_seeds:
        if src.is_file():
            dst = vault_dir / mood / src.name
            dst.parent.mkdir(parents=True, exist_ok=True)
            if not dst.is_file():
                shutil.copy2(src, dst)

    summary = {}
    for mood in MOODS:
        mdir = vault_dir / mood
        mdir.mkdir(parents=True, exist_ok=True)
        existing = [p for p in mdir.iterdir() if p.is_file() and p.suffix.lower() in (".mp3", ".wav", ".flac", ".m4a", ".ogg")]
        if fetch_online and len(existing) < 2:
            _fetch_ia_cc0_tracks(mdir, mood, max_dl=1)
            existing = [p for p in mdir.iterdir() if p.is_file() and p.suffix.lower() in (".mp3", ".wav", ".flac", ".m4a", ".ogg")]
        variant = 1
        while len(existing) < 2:
            synth_p = mdir / f"{mood}_dynamic_bed_{variant:02d}.wav"
            if not synth_p.is_file():
                _synth_dynamic_cinema_track(synth_p, mood, variant)
                synth_p.with_suffix(".music.json").write_text(
                    json.dumps({"mood": mood, "license": "CC0 Procedural Studio Bed", "credit": "CineCore MusicVault"}),
                    encoding="utf-8",
                )
            existing = [p for p in mdir.iterdir() if p.is_file() and p.suffix.lower() in (".mp3", ".wav", ".flac", ".m4a", ".ogg")]
            variant += 1
        summary[mood] = len(existing)
    return summary


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Multi-Mood Music Vault Seeder")
    ap.add_argument("--out-dir", type=Path, default=Path("music_vault"))
    ap.add_argument("--offline", action="store_true")
    args = ap.parse_args()
    summary = seed_music_vault(args.out_dir, fetch_online=not args.offline)
    print(json.dumps({"music_vault": str(args.out_dir), "mood_counts": summary}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

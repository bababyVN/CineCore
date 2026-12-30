"""Build one deterministic local index for video, audio and image sources.

The extractor is intentionally metadata-first. It does not send media to a
model or a remote service. Hashes, stream facts and optional sidecar labels
give the agent a small evidence table to reason over before it spends context
on a candidate. Decoders are only invoked for files whose fingerprint changed.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tempfile
from pathlib import Path
from typing import Any

VIDEO = {".mkv", ".mp4", ".mov", ".webm", ".avi", ".m4v", ".ts", ".ogv", ".mpg", ".mpeg"}
AUDIO = {".wav", ".flac", ".m4a", ".mp3", ".ogg", ".aac", ".opus"}
IMAGE = {".jpg", ".jpeg", ".png", ".webp", ".tif", ".tiff"}
SKIP_PARTS = {".git", ".cinecore", "stems", "__pycache__"}
RESERVED_FIELDS = {"path", "kind", "fingerprint", "sha256", "bytes", "probe"}


def kind(path: Path) -> str | None:
    suffix = path.suffix.casefold()
    if suffix in VIDEO:
        return "video"
    if suffix in AUDIO:
        return "audio"
    if suffix in IMAGE:
        return "image"
    return None


def sha256(path: Path, chunk_size: int = 1024 * 1024) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(chunk_size):
            digest.update(chunk)
    return digest.hexdigest()


def _probe(path: Path, ffprobe: str = "ffprobe") -> dict[str, Any]:
    command = [
        ffprobe, "-v", "error", "-protocol_whitelist", "file,pipe", "-show_entries",
        "format=duration,bit_rate:stream=codec_type,codec_name,width,height,channels,sample_rate,avg_frame_rate,nb_frames:stream_disposition=attached_pic",
        "-of", "json", str(path),
    ]
    try:
        raw = subprocess.run(command, check=True, capture_output=True, text=True, timeout=30).stdout
        value = json.loads(raw)
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError) as exc:
        raise ValueError(f"ffprobe failed for {path.name}: {exc}") from exc
    streams = value.get("streams", [])
    return {
        "duration_ms": round(float(value.get("format", {}).get("duration", 0) or 0) * 1000),
        "bit_rate": int(float(value.get("format", {}).get("bit_rate", 0) or 0)),
        "streams": streams,
    }


def video_stream(probe):
    """Require a timed stream. Cover art, single frames and audio-only MP4s are not clips."""
    if probe.get("duration_ms", 0) <= 0:
        return None
    return next((s for s in probe.get("streams", []) if s.get("codec_type") == "video"
                 and not s.get("disposition", {}).get("attached_pic")
                 and str(s.get("nb_frames")) not in {"0", "1"}), None)


def _image_probe(path: Path) -> dict[str, Any]:
    """Read image dimensions locally so low-resolution stills can be rejected."""
    try:
        from PIL import Image

        with Image.open(path) as image:
            return {"width": image.width, "height": image.height, "mode": image.mode}
    except (ImportError, OSError, ValueError) as exc:
        raise ValueError(f"image probe failed for {path.name}: {exc}") from exc


def _sidecar(path: Path) -> dict[str, Any]:
    sidecar = path.with_suffix(".media.json")
    if not sidecar.is_file():
        return {}
    try:
        value = json.loads(sidecar.read_text(encoding="utf-8-sig"))
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"invalid sidecar {sidecar}: {exc}") from exc
    if not isinstance(value, dict):
        raise TypeError(f"sidecar must be an object: {sidecar}")
    reserved = RESERVED_FIELDS.intersection(value)
    if reserved:
        names = ", ".join(sorted(reserved))
        raise ValueError(f"sidecar cannot override canonical fields: {names}")
    return value


def _write(path: Path, value: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, delete=False) as stream:
        json.dump(value, stream, ensure_ascii=False, indent=2, sort_keys=True, allow_nan=False)
        stream.write("\n")
        temporary = Path(stream.name)
    temporary.replace(path)


def extract(root: Path, output: Path, *, ffprobe: str = "ffprobe", inspected=None) -> dict[str, Any]:
    root = root.resolve(strict=True)
    if not root.is_dir():
        raise ValueError("media root must be a directory")
    output = output.resolve()
    old = json.loads(output.read_text(encoding="utf-8-sig")) if output.is_file() else {}
    # A matching filename/mtime from a different media folder is not a cache hit.
    if old.get("root") != str(root) or old.get("probe_version") != 2:
        old = {}
    cache = {item.get("path"): item for item in old.get("assets", []) if isinstance(item, dict)}
    assets: list[dict[str, Any]] = []
    errors: list[dict[str, str]] = []
    reused = 0
    # Acquisition already probed and hashed accepted clips. Do not reopen a
    # whole library, including rejected files, to index a few reviewed picks.
    for path in sorted(root.rglob("*") if inspected is None else inspected):
        if (not path.is_file() or path.is_symlink() or not path.resolve().is_relative_to(root)
                or any(part in SKIP_PARTS for part in path.relative_to(root).parts)):
            continue
        media_kind = kind(path)
        if media_kind is None or path.resolve() == output:
            continue
        relative = path.relative_to(root).as_posix()
        try:
            stat = path.stat()
            sidecar_path = path.with_suffix(".media.json")
            if sidecar_path.is_symlink():
                raise ValueError("Refusing linked media sidecar")
            sidecar_stat = sidecar_path.stat() if sidecar_path.is_file() else None
            fingerprint = [
                stat.st_size,
                stat.st_mtime_ns,
                sidecar_stat.st_size if sidecar_stat else 0,
                sidecar_stat.st_mtime_ns if sidecar_stat else 0,
            ]
            previous = cache.get(relative)
            if previous and previous.get("fingerprint") == fingerprint and previous.get("sha256"):
                item = previous
                reused += 1
            else:
                item = {
                    "path": relative,
                    "kind": media_kind,
                    "fingerprint": fingerprint,
                    "sha256": sha256(path) if inspected is None else inspected[path][0],
                    "bytes": stat.st_size,
                }
                item["probe"] = (inspected[path][1] if inspected is not None else
                                 _image_probe(path) if media_kind == "image" else _probe(path, ffprobe))
                item.update(_sidecar(path))
            item["path"] = relative
            item["kind"] = media_kind
            if media_kind == "video" and video_stream(item["probe"]) is None:
                raise ValueError("No usable timed video stream")
            assets.append(item)
        except (OSError, TypeError, ValueError) as exc:
            errors.append({"path": relative, "reason": str(exc)})
    assets.sort(key=lambda item: item["path"])
    counts = {k: sum(a["kind"] == k for a in assets) for k in ("video", "image", "audio")}
    clips = {a["sha256"]: a["probe"] for a in assets if a["kind"] == "video"}
    sizes = [min(st.get("width", 0), st.get("height", 0))
             for st in map(video_stream, clips.values())]
    result = {
        "schema": 1, "root": str(root), "probe_version": 2,
        "assets": assets, "errors": errors, "reused": reused,
        "inventory": {
            "counts": counts,
            "unique_videos": len(clips),
            "video_seconds": sum(probe["duration_ms"] for probe in clips.values()) / 1000,
            "video_low_resolution": sum(0 < size < 540 for size in sizes),
            "video_unknown_resolution": sizes.count(0),
            "video_ratio_by_asset_count": round(counts["video"] / max(1, counts["video"] + counts["image"]), 4),
            "needs_video_search": not clips,
        },
    }
    _write(output, result)
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description="Create a local CineCore video/audio/image evidence index")
    parser.add_argument("root", type=Path)
    parser.add_argument("--out", type=Path, default=None)
    parser.add_argument("--ffprobe", default="ffprobe")
    args = parser.parse_args()
    output = args.out or args.root / ".cinecore" / "media_index.json"
    result = extract(args.root, output, ffprobe=args.ffprobe)
    print(json.dumps({"index": str(output.resolve()), "assets": len(result["assets"]), "reused": result["reused"], "errors": len(result["errors"]), "inventory": result["inventory"]}, ensure_ascii=False))
    return 1 if result["errors"] else 0


if __name__ == "__main__":
    raise SystemExit(main())

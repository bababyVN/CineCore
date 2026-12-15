"""Install the official InsightFace evaluation model with integrity checks. No photos leave the machine."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

from filelock import FileLock

RELEASE = "https://github.com/deepinsight/insightface/releases/download/model-zoo/buffalo_l.zip"
SHA256 = "80ffe37d8a5940d59a7384c201a2a38d4741f2f3c51eef46ebb28218a7b0ca2f"
SIZE = 288621354
REQUIRED = ("det_10g.onnx", "w600k_r50.onnx")
RESEARCH_NOTICE = "Official buffalo_l weights are for non-commercial research. For production, supply licensed weights."


def model_home():
    return (
        Path(
            os.environ.get("CINECORE_FACE_HOME")
            or Path(__file__).resolve().parents[1] / "models" / "insightface"
        )
        .expanduser()
        .resolve()
    )


def valid_pack(path):
    if path.name == "buffalo_l":
        return all(
            (path / f).is_file() and (path / f).stat().st_size > 100_000
            for f in REQUIRED
        )
    return path.is_dir() and len(list(path.glob("*.onnx"))) >= 2


def hash_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as src:
        while block := src.read(1024 * 1024):
            digest.update(block)
    return digest.hexdigest()


def install_buffalo(home, *, archive=None):
    """Download only a pinned official archive. Never replace a user-managed pack."""
    parent = Path(home).resolve() / "models"
    parent.mkdir(parents=True, exist_ok=True)
    dest = parent / "buffalo_l"
    with FileLock(str(parent / ".buffalo_l.lock"), timeout=600):
        if valid_pack(dest):
            return dest
        if dest.exists():
            raise FileExistsError(
                f"Incomplete existing model directory. Set CINECORE_FACE_HOME to another location: {dest}"
            )
        with tempfile.TemporaryDirectory(dir=parent) as tmp:
            folder = Path(tmp)
            data = folder / "official.zip"
            source = (
                Path(archive).open("rb")
                if archive
                else urllib.request.urlopen(RELEASE, timeout=90)
            )
            digest = hashlib.sha256()
            size = 0
            with source, data.open("xb") as f:
                while block := source.read(1024 * 1024):
                    size += len(block)
                    if size > SIZE:
                        raise ValueError("Unexpected model archive size")
                    digest.update(block)
                    f.write(block)
            if size != SIZE or digest.hexdigest() != SHA256:
                raise ValueError("Model archive SHA-256 or size mismatch")
            staging = folder / "buffalo_l"
            staging.mkdir()
            with zipfile.ZipFile(data) as z:
                for filename in REQUIRED:
                    matches = [
                        i for i in z.infolist() if Path(i.filename).name == filename
                    ]
                    if len(matches) != 1 or matches[0].file_size > 250_000_000:
                        raise ValueError(f"Missing or unexpected model {filename}")
                    with (
                        z.open(matches[0]) as src,
                        (staging / filename).open("xb") as dst,
                    ):
                        shutil.copyfileobj(src, dst)
            if not valid_pack(staging):
                raise ValueError("Incomplete model pack")
            (staging / "provenance.json").write_text(
                json.dumps(
                    {
                        "url": RELEASE,
                        "zip_sha256": SHA256,
                        "notice": RESEARCH_NOTICE,
                        "sha256": {f: hash_file(staging / f) for f in REQUIRED},
                    },
                    indent=2,
                ),
                encoding="utf-8",
            )
            staging.rename(dest)
    return dest


def resolve_pack():
    root = model_home()
    name = os.environ.get("CINECORE_FACE_PACK") or "buffalo_l"
    if not name.replace("_", "").replace("-", "").isalnum():
        raise ValueError("Invalid model pack name")
    folder = root / "models" / name
    if (
        not valid_pack(folder)
        and name == "buffalo_l"
        and os.environ.get("CINECORE_FACE_DOWNLOAD") == "research"
    ):
        install_buffalo(root)
    if not valid_pack(folder):
        raise FileNotFoundError(
            f"No valid face pack at {folder}. Use cinecore face-model --research for evaluation or supply licensed ONNX files."
        )
    return root, name


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--home", type=Path, default=model_home())
    p.add_argument("--research", action="store_true", help=RESEARCH_NOTICE)
    p.add_argument(
        "--archive", type=Path, help="Optional offline official buffalo_l.zip"
    )
    args = p.parse_args()
    target = args.home.resolve() / "models" / "buffalo_l"
    if args.research:
        target = install_buffalo(args.home, archive=args.archive)
    elif args.archive:
        p.error("--archive requires --research")
    print(
        json.dumps(
            dict(ready=valid_pack(target), folder=str(target), notice=RESEARCH_NOTICE),
            ensure_ascii=False,
        )
    )


if __name__ == "__main__":
    main()

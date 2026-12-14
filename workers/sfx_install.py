"""Download only the 19 attributed MP3 recordings, with pinned SHA-256 checksums."""
from pathlib import Path
import hashlib
import json
from urllib.request import urlopen

BASE = "https://raw.githubusercontent.com/OpenMontageInc/OpenMontage/main/.agents/skills/hyperframes-media/assets/sfx/"
ROOT = Path(__file__).resolve().parents[1] / "assets" / "sfx"


def install():
    (ROOT / "recordings").mkdir(exist_ok=True)
    for item in json.loads((ROOT / "manifest.json").read_text(encoding="utf-8")):
        path = (ROOT / item["file"]).resolve()
        if path.parent != (ROOT / "recordings").resolve() or path.suffix != ".mp3":
            raise ValueError("Unexpected audio path")
        if path.exists():
            data = path.read_bytes()
        else:
            with urlopen(BASE + path.name, timeout=30) as response:
                data = response.read(2_000_000)
        if hashlib.sha256(data).hexdigest() != item["sha256"]:
            raise ValueError(f"Checksum mismatch for {path.name}")
        if not path.exists():
            path.write_bytes(data)
        print("OK", path.name)


if __name__ == "__main__":
    install()

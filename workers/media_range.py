"""Small, bounded DASH/fMP4 reader. No playlist expansion, credentials or full file fallback."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import re
import struct
import urllib.parse
import urllib.request

MAX_WINDOW_BYTES = 48 * 1024**2
HEADER_BYTES = 65536


@dataclass(frozen=True)
class Fragment:
    start: float
    end: float
    offset: int
    length: int


def parse_index(data: bytes, size: int) -> tuple[bytes, list[Fragment]]:
    """Find the initialization boxes and a flat ISO BMFF segment index."""
    ptr = 0
    have_moov = False
    while ptr + 8 <= len(data):
        length, tag = struct.unpack_from(">I4s", data, ptr)
        if not 8 <= length <= len(data) - ptr:
            break
        if tag == b"moov":
            have_moov = True
        if have_moov and tag == b"sidx" and length >= 32:
            version = data[ptr + 8]
            timescale = struct.unpack_from(">I", data, ptr + 16)[0]
            if not timescale or version not in (0, 1):
                raise ValueError("Unknown timescale or index version")
            pos = ptr + (36 if version else 28)
            if pos + 4 > ptr + length:
                raise ValueError("Short segment index")
            tick, skip = struct.unpack_from(">QQ" if version else ">II", data, ptr + 20)
            count = struct.unpack_from(">H", data, pos + 2)[0]
            if not count or pos + 4 + 12 * count > ptr + length:
                raise ValueError("Invalid index length")
            offset = ptr + length + skip
            fragments = []
            for ref_size, duration, _flags in struct.iter_unpack(
                ">III", data[pos + 4 : pos + 4 + 12 * count]
            ):
                if (
                    not 0 < ref_size < 1 << 31
                    or not duration
                    or offset + ref_size > size
                ):
                    raise ValueError("Unsupported or out-of-bounds reference")
                fragments.append(
                    Fragment(
                        tick / timescale,
                        (tick + duration) / timescale,
                        offset,
                        ref_size,
                    )
                )
                offset += ref_size
                tick += duration
            return data[:ptr], fragments
        ptr += length
    raise ValueError("No flat segment index in the first 64 KiB")


def fetch(url: str, start: int, end: int) -> tuple[bytes, int]:
    if not (0 <= start < end and end - start <= MAX_WINDOW_BYTES):
        raise ValueError("Range exceeds media budget")
    req = urllib.request.Request(
        url,
        headers={"Range": f"bytes={start}-{end - 1}", "Accept-Encoding": "identity"},
    )
    with urllib.request.urlopen(req, timeout=12) as r:
        match = re.fullmatch(
            r"bytes (\d+)-(\d+)/(\d+)", r.headers.get("Content-Range", "")
        )
        if r.status != 206 or not match:
            raise ValueError("Remote file does not advertise a partial response")
        first, last, size = map(int, match.groups())
        if first != start or last + 1 != end or end > size:
            raise ValueError("Unexpected range")
        body = r.read(end - start + 1)
        if len(body) != end - start:
            raise ValueError("Truncated partial response")
        return body, size


def fetch_window(url: str, start: float, end: float, dest: Path):
    if (
        urllib.parse.urlsplit(url).scheme not in ("https", "http")
        or not 0 < end - start <= 30.001
        or start < 0
    ):
        raise ValueError("Expected a 0–30s public video window")
    header, size = fetch(url, 0, HEADER_BYTES)
    init, fragments = parse_index(header, size)
    selected = [f for f in fragments if f.start < end and f.end > start]
    if not selected or selected[0].start > start + 0.1 or selected[-1].end < end - 0.1:
        raise ValueError("Missing selected media interval")
    first = selected[0].offset
    limit = selected[-1].offset + selected[-1].length
    # Reject the entire media even if padding, an extended header or a trailing
    # metadata box keeps the byte count just below the advertised file size.
    if (
        len(selected) == len(fragments)
        or len(header) + limit - first >= size
        or limit - first > MAX_WINDOW_BYTES
    ):
        raise ValueError("Not a bounded section")
    payload, total = fetch(url, first, limit)
    if size != total:
        raise ValueError("File changed while seeking")
    with dest.open("xb") as stream:
        stream.write(init)
        stream.write(payload)
    return dict(
        media_bytes=len(header) + len(payload),
        source_bytes=size,
        base_s=selected[0].start,
        end_s=selected[-1].end,
        transport="http-range-sidx",
    )


def main() -> int:
    import argparse
    import json

    ap = argparse.ArgumentParser(description="CineCore HTTP 206 Range moov/sidx fragment fetcher")
    ap.add_argument("--url", required=True)
    ap.add_argument("--start", type=float, required=True)
    ap.add_argument("--end", type=float, required=True)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    if args.out.exists():
        args.out.unlink()
    rep = fetch_window(args.url, args.start, args.end, args.out)
    print(json.dumps(rep, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""Find frames for approved visual cues in local video. Rankings are leads only."""
import argparse
from collections import defaultdict
from io import BytesIO
import json
import math
from pathlib import Path
import re
import subprocess
import tempfile
from zipfile import ZipFile, BadZipFile

if __package__:
    from . import media_extractor as media
    from .studio_research import _validated_groups
else:
    import media_extractor as media
    from studio_research import _validated_groups


MODEL = "google/siglip2-so400m-patch14-384"
HZ = {"low": 1, "medium": 2, "high": 4}


def sampled(path, hz, width, height, wanted=None):
    # The same sampling grid drives both inference and contact sheets.
    vf = f"setpts=PTS-STARTPTS,fps={hz}:round=near"
    if wanted is not None and len(wanted) <= 128:
        vf += ",select='" + "+".join(f"eq(n,{i})" for i in sorted(wanted)) + "'"
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-protocol_whitelist", "file",
           "-format_whitelist", "mov,matroska,webm,avi,mpeg,mpegts,ogg", "-i", str(path),
           "-map", "0:V:0", "-an", "-vf", vf + f",scale={width}:{height}:flags=area",
           "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo"]
    if wanted and len(wanted) <= 128:
        cmd += ["-frames:v", str(len(wanted))]
    cmd.append("-")
    size = width * height * 3
    with subprocess.Popen(cmd, stdout=subprocess.PIPE) as process:
        try:
            i = 0
            while block := process.stdout.read(size):
                if len(block) != size:
                    raise ValueError(f"Incomplete frame in {path.name}")
                if wanted is None or len(wanted) <= 128 or i in wanted:
                    yield block
                i += 1
            if process.wait(timeout=30):
                raise ValueError(f"Could not decode {path.name}")
        finally:
            if process.poll() is None:
                process.kill()


def shortlist(scores, hz, source, count):
    """Take local peaks separated in time. Keep alternative moments in a single film."""
    peaks = []
    for _ in range(count):
        i = int(scores.argmax())
        if scores[i] < -1:
            break
        peaks.append(dict(source=source, sample=i, seconds=(i + .5) / hz, score=round(float(scores[i]), 5)))
        scores[max(0, i-2*hz+1):i+2*hz] = -2
    return peaks


def choices(candidates, logit_scale, count):
    ranked = sorted(candidates, key=lambda r: -r["score"])
    result = []
    # Keep a weak alternative visible without counting it as another good lead.
    for hit in ranked:
        hit["weak"] = (ranked[0]["score"] - hit["score"]) * logit_scale > math.log(100)
    for weak in (False, True):
        for distinct in (True, False):
            for hit in ranked:
                if len(result) == count:
                    return result
                if hit["weak"] == weak and not any(
                    p["source"] == hit["source"] and (distinct or abs(p["seconds"] - hit["seconds"]) < 2)
                    for p in result
                ):
                    result.append(hit)
    return result


def sequence_score(scores, cue, hz, scale):
    """Match what changes around the central frame, in the requested order."""
    import numpy as np
    pos, neg, before, after = cue
    main = scores[pos]
    total = main * 2
    weight = 2
    for side, direction in ((before, -1), (after, 1)):
        if side is None:
            continue
        context = np.full_like(main, -2)
        for shift in range(1, min(len(main), round(1.5 * hz) + 1)):
            if direction < 0:
                np.maximum(context[shift:], scores[side, :-shift], out=context[shift:])
            else:
                np.maximum(context[:-shift], scores[side, shift:], out=context[:-shift])
        total += context
        weight += 1
    score = total / weight
    if neg is not None:
        score -= np.logaddexp(0, (scores[neg] - main) * scale) / scale
    return score


def preview_frames(source, indices, cache, hz):
    """Cache small previews only for shortlisted videos. Revisions reuse the same grid."""
    from PIL import Image
    target = cache / f"preview-{hz}-{source['sha256']}.zip"
    if target.is_symlink() or not target.resolve().is_relative_to(cache):
        raise ValueError("Unsafe preview cache path")
    if not target.is_file():
        with tempfile.TemporaryDirectory(dir=cache) as folder:
            tmp = Path(folder) / "frames.zip"
            with ZipFile(tmp, "w") as archive:
                for i, rgb in enumerate(sampled(Path(source["input"]), hz, 288, 162)):
                    frame = BytesIO()
                    Image.frombytes("RGB", (288, 162), rgb).save(frame, "JPEG", quality=90)
                    archive.writestr(str(i), frame.getvalue())
                if len(archive.filelist) != source["samples"]:
                    raise ValueError("Source changed during frame search")
            tmp.replace(target)
    with ZipFile(target) as archive:
        for i in indices:
            info = archive.getinfo(str(i))
            if info.file_size > 1 << 20:
                raise ValueError("Invalid preview frame size")
            yield i, BytesIO(archive.read(info))


def flag_shared_moments(ranked):
    """Warn about overlapping first choices. The render checks actual trims and reuploads."""
    buckets = defaultdict(list)
    issues = set()
    for beat, hits in ranked.items():
        if not hits:
            continue
        hit = hits[0]
        k = int(hit["seconds"] // 2)
        for i in (k-1, k, k+1):
            for previous, other in buckets[hit["source"], i]:
                if abs(other["seconds"] - hit["seconds"]) < 2:
                    other.setdefault("shares_moment_with", beat)
                    hit.setdefault("shares_moment_with", previous)
                    issues.update((previous, beat))
        buckets[hit["source"], k].append((beat, hit))
    return sorted(issues)


def batch_beats(receipt):
    """Use only digests and beat IDs. Never follow file paths in a receipt."""
    if receipt.is_symlink() or receipt.stat().st_size > 32 << 20:
        raise ValueError("Unsafe acquisition receipt")
    data = json.loads(receipt.read_text("utf-8-sig"))
    if not isinstance(data, dict) or data.get("schema") != 1 or not isinstance(data.get("sources"), list):
        raise ValueError("Invalid acquisition receipt")
    allowed = defaultdict(set)
    for row in data["sources"]:
        if (not isinstance(row, dict) or not isinstance(row.get("sha256"), str)
                or not re.fullmatch("[0-9a-f]{64}", row["sha256"])
                or not isinstance(row.get("beats"), list)
                or any(type(b) is not int or b < 0 for b in row["beats"])):
            raise ValueError("Invalid source digest or beats in acquisition receipt")
        allowed[row["sha256"]].update(row["beats"])
    # Unassigned personal footage can serve any beat, but a receipt still
    # limits the files. An empty receipt must never expose the entire folder.
    if data.get("mode") == "local":
        for row in data["sources"]:
            if row.get("candidate_id") is None and not row["beats"] and str(row.get("origin", "")).startswith("file:"):
                allowed[row["sha256"]] = None
    return dict(allowed)


def source_cues(beats, digest, scope):
    permitted = scope.get(digest, ()) if scope is not None else None
    return {beat: [cue for cue, allowed in rows if allowed is None or digest in allowed]
            for beat, rows in beats.items() if permitted is None or beat in permitted}


def find(source, plan, out, mode, candidate_offset=0, receipt=None):
    if type(candidate_offset) is not int or not 0 <= candidate_offset <= 1000:
        raise ValueError("candidate_offset must be between 0 and 1000")
    if out.exists() or plan.stat().st_size > 16 << 20:
        raise ValueError("Choose a fresh output folder and a query file up to 16 MiB")
    jobs = json.loads(plan.read_text("utf-8-sig"))
    if not isinstance(jobs, list) or not 1 <= len(jobs) <= 4096:
        raise ValueError("Expected 1 to 4096 video queries")
    _validated_groups(jobs, 0)
    fields = ("text", "avoid", "before", "after")
    for j in jobs:
        hashes = j.get("source_sha256", [])
        if (j["kind"] != "video" or any(not isinstance(j.get(k, ""), str)
                or len(j.get(k, "")) > 500 for k in fields)
                or not isinstance(hashes, list) or len(hashes) > 4096
                or any(not isinstance(h, str) or not re.fullmatch("[0-9a-f]{64}", h) for h in hashes)):
            raise ValueError("Use short visual cues and an optional list of source_sha256 digests")
    source = source.resolve(strict=True)
    explicit = batch_beats(receipt) if receipt else None
    paths = [source] if source.is_file() else sorted(source.rglob("*"))
    paths = [p for p in paths if p.suffix.lower() in media.VIDEO and p.is_file()
             and not p.is_symlink() and p.resolve().is_relative_to(source)
             and not media.SKIP_PARTS.intersection(p.relative_to(source).parts)
             and not any(t in p.name.lower() for t in (".tmp.", ".partial.", ".part."))]
    if not paths:
        raise ValueError("No local video to inspect")
    import numpy as np
    import torch
    from PIL import Image, ImageDraw
    from transformers import AutoModel, AutoProcessor

    hz = HZ[mode]
    device = "cuda" if torch.cuda.is_available() else "cpu"
    dtype = torch.float16 if device == "cuda" else torch.float32
    processor = AutoProcessor.from_pretrained(MODEL, local_files_only=True)
    model = AutoModel.from_pretrained(MODEL, local_files_only=True, torch_dtype=dtype).to(device).eval()

    def normalized(value):
        y = getattr(value, "pooler_output", value)
        return torch.nn.functional.normalize(y.float(), dim=-1).cpu().numpy()

    @torch.inference_mode()
    def embed(path, index):
        if not index.exists():
            rows, batch = [], []
            def flush():
                # SigLIP2 384 takes RGB scaled from [0, 255] to [-1, 1].
                pixels = np.stack(batch)
                blank = pixels[:, 48:-48:8, ::8, :].std(axis=(1, 2)).max(axis=1) < 3
                x = torch.from_numpy(pixels).to(device=device, dtype=dtype)
                x = x.permute(0, 3, 1, 2) / 127.5 - 1
                rows.append(normalized(model.get_image_features(pixel_values=x)))
                rows[-1][blank] = 0
                batch.clear()
            for rgb in sampled(path, hz, 384, 384):
                batch.append(np.frombuffer(rgb, np.uint8).reshape(384, 384, 3))
                if len(batch) == (8 if device == "cuda" else 2):
                    flush()
            if batch:
                flush()
            if not rows:
                raise ValueError(f"No timed frames in {path.name}")
            with tempfile.NamedTemporaryFile(dir=index.parent, delete=False) as f:
                np.save(f, np.vstack(rows).astype(np.float16), allow_pickle=False)
            Path(f.name).replace(index)
        if index.is_symlink() or not index.resolve().is_relative_to(index.parent):
            raise ValueError("Unsafe frame cache path")
        data = np.load(index, mmap_mode="r", allow_pickle=False)
        if data.dtype != np.float16 or data.ndim != 2 or data.shape[1] != text.shape[1]:
            raise ValueError(f"Invalid frame index {index.name}")
        return data

    cues = list(dict.fromkeys(j[k] for j in jobs for k in fields if j.get(k)))
    with torch.inference_mode():
        vectors = []
        for i in range(0, len(cues), 32):
            tok = processor(text=cues[i:i+32], padding="max_length", truncation=True, return_tensors="pt")
            vectors.append(normalized(model.get_text_features(**tok.to(device))))
        text = np.vstack(vectors)
    positions = {s: i for i, s in enumerate(cues)}
    beats = defaultdict(list)
    needed, times = {}, {}
    for j in jobs:
        b = j["beat"]
        needed[b] = max(needed.get(b, 0), j.get("min_comparisons", 3))
        times.setdefault(b, j.get("start_ms"))
        hashes = set(j["source_sha256"]) if "source_sha256" in j else None
        beats[b].append((tuple(positions.get(j.get(k)) for k in fields), hashes))
    scale = float(model.logit_scale.detach().exp())
    cache = out.parent.resolve() / ".cinecore"
    cache.mkdir(parents=True, exist_ok=True)
    if cache.is_symlink() or cache.resolve() != cache:
        raise ValueError("Unsafe frame cache directory")
    results = {beat: [] for beat in beats}
    sources, scopes, by_digest = [], {}, {}
    revision = getattr(model.config, "_commit_hash", None) or "siglip2-384"
    hits = frames = 0
    errors = []
    depth = candidate_offset + 6
    context = round(1.5 * hz) if any(j.get("before") or j.get("after") for j in jobs) else 0
    for path in paths:
        digest = media.sha256(path)
        if explicit is not None and digest not in explicit:
            continue
        if path.parent not in scopes:
            nearby = path.parent.parent / "receipt.json"
            scopes[path.parent] = batch_beats(nearby) if path.parent.name == "media" and nearby.exists() else None
        scope = scopes[path.parent]
        if scope is not None and digest not in scope:
            errors.append({"path": str(path), "reason": "Video missing or changed since acquisition"})
            continue
        # Multiple batches may deliberately find the same file for different beats.
        _, relevant = by_digest.setdefault(digest, (path, defaultdict(list)))
        for beat, rows in source_cues(beats, digest, scope).items():
            if rows and (explicit is None or explicit[digest] is None or beat in explicit[digest]):
                relevant[beat].extend(rows)
    for digest, (path, relevant) in by_digest.items():
        if not relevant:
            continue
        index = cache / f"frames-v2-{revision}-{hz}-{digest}.npy"
        cached = index.is_file()
        try:
            features = embed(path, index)
        except (OSError, ValueError) as exc:
            errors.append({"path": str(path), "reason": str(exc)[:200]})
            continue
        hits += int(cached)
        frames += len(features)
        number = len(sources) + 1
        sources.append(dict(id=number, input=str(path), sha256=digest, samples=len(features),
                            beats=sorted(relevant)))
        # Score all cues against the same samples. Bound the temporary matrix.
        # A production batch often concerns only a few of hundreds of beats.
        indexes = sorted({idx for rows in relevant.values() for cue in rows for idx in cue if idx is not None})
        subtext = text[indexes]
        mapping = {idx: i for i, idx in enumerate(indexes)}
        local = {b: [tuple(mapping.get(i) for i in cue) for cue in rows] for b, rows in relevant.items()}
        for start in range(0, len(features), 2048):
            left = max(0, start-context)
            block = features[left:start+2048+context].astype(np.float32)
            scores = subtext @ block.T
            blank = ~block.any(axis=1) | ~np.isfinite(block).all(axis=1)
            scores[:, blank] = -2
            for beat, rows in local.items():
                # Downrank a plausible wrong action if it explains the frame
                # better. The counterexample never becomes a search result.
                best = np.full(len(block), -2, dtype=np.float32)
                for cue in rows:
                    score = sequence_score(scores, cue, hz, scale)
                    np.maximum(best, score, out=best)
                best[blank] = -2
                for peak in shortlist(best[start-left:start-left+2048], hz, number, depth):
                    peak["sample"] += start
                    peak["seconds"] += start / hz
                    results[beat].append(peak)
    pools = {beat: choices(pool, scale, depth) for beat, pool in results.items()}
    more = [b for b, pool in pools.items() if len(pool) == depth]
    ranked = {b: pool[candidate_offset:candidate_offset+5] for b, pool in pools.items()}
    conflicts = flag_shared_moments(ranked)
    wanted = defaultdict(set)
    for pool in ranked.values():
        for hit in pool:
            n, i = hit["source"], hit["sample"]
            hit["context_samples"] = [max(0, i-hz), i, min(sources[n-1]["samples"]-1, i+hz)]
            wanted[n].update(hit["context_samples"])
    thumbs = {}
    for num, indices in wanted.items():
        try:
            for i, target in preview_frames(sources[num-1], indices, cache, hz):
                thumbs[num, i] = target
        except (OSError, BadZipFile, KeyError):
            # A read-only or full preview cache must not block inspection.
            path = Path(sources[num-1]["input"])
            for i, rgb in zip(sorted(indices), sampled(path, hz, 288, 162, indices), strict=True):
                target = BytesIO()
                Image.frombytes("RGB", (288, 162), rgb).save(target, "JPEG", quality=90)
                thumbs[num, i] = target
    out.mkdir(parents=True)
    order = list(dict.fromkeys(j["beat"] for j in sorted(jobs, key=lambda j: j.get("start_ms") or 0)))
    columns = max(1, max(map(len, ranked.values())))
    for i in range(0, len(order), 5):
        page = order[i:i+5]
        sheet = Image.new("RGB", (288 * columns, 186 * len(page)), "#15171b")
        context_sheet = Image.new("RGB", (288 * 3, 186 * len(page)), "#15171b")
        draw = ImageDraw.Draw(sheet)
        for y, beat in enumerate(page):
            if not ranked[beat]:
                draw.text((7, y*186+80), f"Beat {beat}   |   No usable samples", fill="white")
                continue
            actions = Image.new("RGB", (288 * 3, 186 * len(ranked[beat])), "#15171b")
            captions = ImageDraw.Draw(actions)
            for x, hit in enumerate(ranked[beat]):
                num = hit["source"]
                label = f"Beat {beat}   |   V{num}   {hit['seconds']:.3f}s"
                if hit["weak"]:
                    label += "   weak"
                if "shares_moment_with" in hit:
                    label += f"   check repeat #{hit['shares_moment_with']}"
                color = "#ffc379" if hit["weak"] or "shares_moment_with" in hit else "white"
                draw.text((x*288+7, y*186+166), label, fill=color)
                captions.text((7, x*186+166), label, fill=color)
                for col, idx in enumerate(hit["context_samples"]):
                    with Image.open(thumbs[num, idx]) as image:
                        actions.paste(image, (col*288, x*186))
                        if col == 1:
                            sheet.paste(image, (x*288, y*186))
            context_sheet.paste(actions.crop((0, 0, 288*3, 186)), (0, y*186))
            if len(ranked[beat]) > 1:
                actions.save(out / f"actions-{beat}.jpg", quality=90)
        sheet.save(out / f"review-{i//5+1:03}.jpg", quality=90)
        context_sheet.save(out / f"context-{i//5+1:03}.jpg", quality=90)
    distinct = {beat: len({r["source"] for r in pool[:depth-1] if not r["weak"]})
                for beat, pool in pools.items()}
    needs_more = [b for b in order if distinct[b] < needed[b]]
    missing = [b for b in order if not pools[b]]
    retry = []
    for beat in order:
        if beat not in needs_more and beat not in conflicts:
            continue
        start = times[beat]
        retry.append(dict(beat=beat, minute=start//60000+1 if start is not None else None,
                          action="ACQUIRE" if beat in missing else "REPLACE" if beat in conflicts else "COMPARE",
                          distinct_leads=distinct[beat], required=needed[beat]))
    summary = dict(status="REVIEW" if frames else "BLOCK", model=MODEL, device=device, mode=mode, samples_hz=hz,
                   video_files=len(sources), cache_hits=hits, frames=frames, beats=len(ranked),
                   candidate_offset=candidate_offset, next_candidate_offset=candidate_offset+5 if more and candidate_offset <= 995 else None,
                   shared_moment_beats=conflicts[:12], shared_moment_beats_count=len(conflicts),
                   beats_with_more_count=len(more), errors_count=len(errors), beats_needing_more_sources_count=len(needs_more),
                   beats_needing_more_sources=needs_more[:12],
                   missing_beats=missing[:12], missing_beats_count=len(missing),
                   retry=retry[:12], retry_count=len(retry),
                   sheets=(len(order)+4)//5, verified_trims=0, out_dir=str(out.resolve()),
                   next="Resolve matches.json retry. Compare actions-BEAT.jpg rows (one second before, center, after) for alternatives. Verify motion in inspect-clip. Refine cues, page or seek missing footage.")
    media._write(out / "matches.json", dict(summary, sources=sources, queries=jobs, matches=ranked,
                                           errors=errors, shared_moment_beats=conflicts, beats_with_more=more,
                                           missing_beats=missing, retry=retry, beats_needing_more_sources=needs_more))
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--receipt", type=Path, help="Restrict local copies to the reviewed acquisition's digests and beats")
    parser.add_argument("--plan", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--mode", choices=HZ, default="high")
    parser.add_argument("--candidate-offset", type=int, default=0)
    args = parser.parse_args()
    print(json.dumps(find(args.input, args.plan, args.out_dir, args.mode, args.candidate_offset, args.receipt), ensure_ascii=False))

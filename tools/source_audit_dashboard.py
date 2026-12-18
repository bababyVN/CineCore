#!/usr/bin/env python3
"""Build a local, metadata-only source funnel for a CineCore project.

This intentionally never opens a video with a vision/audio model. It reads
JSON manifests, checks local paths, and uses ffprobe for stream validity.
"""
from __future__ import annotations

import argparse
import json
import subprocess
from collections import Counter
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont


VIDEO_EXTS = {".mp4", ".mov", ".mkv", ".webm", ".m4v", ".avi"}
STILL_EXTS = {".jpg", ".jpeg", ".png", ".webp"}


def load_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def font(size: int, bold: bool = False):
    names = (
        ["C:/Windows/Fonts/arialbd.ttf", "C:/Windows/Fonts/segoeuib.ttf"]
        if bold
        else ["C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/segoeui.ttf"]
    )
    for name in names:
        p = Path(name)
        if p.exists():
            return ImageFont.truetype(str(p), size)
    return ImageFont.load_default()


def ffprobe_video(path: Path) -> tuple[bool, float, int, int]:
    try:
        result = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type,width,height",
                "-of",
                "json",
                str(path),
            ],
            capture_output=True,
            text=True,
            check=True,
        )
        data = json.loads(result.stdout)
        streams = [s for s in data.get("streams", []) if s.get("codec_type") == "video"]
        if not streams:
            return False, 0.0, 0, 0
        stream = streams[0]
        return (
            True,
            float(data.get("format", {}).get("duration") or 0.0),
            int(stream.get("width") or 0),
            int(stream.get("height") or 0),
        )
    except Exception:
        return False, 0.0, 0, 0


def rel_path(repo: Path, value: str) -> Path:
    path = Path(value.replace("\\", "/"))
    return path if path.is_absolute() else repo / path


def build(repo: Path, project: Path, output: Path) -> dict:
    hunt = load_json(project / "hunt.json")
    source_manifest = load_json(project / "sources.json")
    vault = load_json(project / "vault" / "vault.json")
    lock = load_json(project / "lock_smartzoom.json")
    solved = load_json(project / "solved_smartzoom.json")
    audit_path = project / "audit" / "audit_report.json"
    audit = load_json(audit_path) if audit_path.exists() else {}

    candidates = hunt.get("candidates", [])
    sources = source_manifest.get("sources", [])
    atoms = vault.get("atoms", [])
    chosen_ids = [node.get("chosen_atom_id") for node in solved.get("nodes", [])]
    chosen = {item for item in chosen_ids if item}

    candidate_kind = Counter(item.get("kind", "unknown") for item in candidates)
    source_ext = Counter(Path(item["path"].replace("\\", "/")).suffix.lower() for item in sources)
    atom_kind = Counter(item.get("kind", "unknown") for item in atoms)
    provider_counts = Counter(item.get("provider", "unknown") for item in candidates)

    atom_by_id = {item.get("atom_id"): item for item in atoms}
    paths_existing = 0
    video_probe_ok = 0
    video_durations = []
    for atom in atoms:
        path = rel_path(repo, atom.get("uri", ""))
        if path.exists():
            paths_existing += 1
        if atom.get("kind") == "video" and path.exists():
            valid, duration, width, height = ffprobe_video(path)
            if valid:
                video_probe_ok += 1
                video_durations.append(duration)

    selected_kind = Counter(atom_by_id[item].get("kind", "unknown") for item in chosen if item in atom_by_id)
    weak_beats = int(audit.get("beats_below_threshold", 0))
    total_beats = int(audit.get("total_beats", len(solved.get("nodes", []))))
    report = {
        "project": str(project),
        "providers": len(hunt.get("active_providers", [])),
        "candidate_metadata": len(candidates),
        "candidate_video": candidate_kind.get("video", 0),
        "candidate_stills": candidate_kind.get("photo", 0) + candidate_kind.get("image", 0),
        "materialized_sources": len(sources),
        "materialized_video_files": source_ext.get(".mp4", 0),
        "materialized_still_files": sum(source_ext.get(ext, 0) for ext in STILL_EXTS),
        "vault_atoms": len(atoms),
        "vault_video_atoms": atom_kind.get("video", 0),
        "vault_still_atoms": atom_kind.get("photo", 0) + atom_kind.get("image", 0),
        "local_paths_existing": paths_existing,
        "video_atoms_ffprobe_ok": video_probe_ok,
        "video_atom_duration_s": round(sum(video_durations), 2),
        "selected_beats": len(chosen_ids),
        "selected_unique_atoms": len(chosen),
        "selected_video_atoms": selected_kind.get("video", 0),
        "selected_still_atoms": selected_kind.get("photo", 0) + selected_kind.get("image", 0),
        "rejected_atoms": len(lock.get("reject_atoms", [])),
        "missing_beats": len(lock.get("missing_beats", [])),
        "audit_score": round(float(audit.get("overall_score", 0.0)), 2),
        "audit_threshold": float(audit.get("threshold", 0.0)),
        "audit_beats_below_threshold": weak_beats,
        "audit_total_beats": total_beats,
        "provider_counts": dict(provider_counts),
    }

    output.mkdir(parents=True, exist_ok=True)
    (output / "source_funnel.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    markdown = [
        "# CineCore source funnel",
        "",
        "This report is metadata-only. No video or audio was sent to a model.",
        "",
        "| Stage | Count | Meaning |",
        "|---|---:|---|",
        f"| Internet candidate metadata | {report['candidate_metadata']} | {report['candidate_video']} video + {report['candidate_stills']} still/image records |",
        f"| Materialized sources | {report['materialized_sources']} | {report['materialized_video_files']} local video files + {report['materialized_still_files']} still files |",
        f"| Vault atoms | {report['vault_atoms']} | {report['vault_video_atoms']} video atoms + {report['vault_still_atoms']} still atoms |",
        f"| Existing local paths | {report['local_paths_existing']}/{report['vault_atoms']} | Path check only |",
        f"| Video atoms passing ffprobe | {report['video_atoms_ffprobe_ok']}/{report['vault_video_atoms']} | Decodable video stream and duration |",
        f"| Selected timeline beats | {report['selected_beats']} | One chosen atom per solved beat |",
        f"| Unique selected atoms | {report['selected_unique_atoms']} | {report['selected_video_atoms']} video + {report['selected_still_atoms']} still/image |",
        f"| Explicitly rejected atoms | {report['rejected_atoms']} | Kept out of the lock |",
        f"| Missing beats | {report['missing_beats']} | Blocks final export when non-zero |",
        "",
        f"Editorial audit score: **{report['audit_score']}/{report['audit_threshold']} threshold**, {report['audit_beats_below_threshold']}/{report['audit_total_beats']} beats below threshold.",
        "",
        "## Provider counts",
    ]
    markdown.extend(f"- `{key}`: {value}" for key, value in sorted(provider_counts.items()))
    (output / "source_funnel.md").write_text("\n".join(markdown) + "\n", encoding="utf-8")

    # Draw a compact, readable dashboard. Text is deliberately the primary evidence.
    canvas = Image.new("RGB", (1800, 1280), "#0b1020")
    draw = ImageDraw.Draw(canvas)
    title = font(42, True)
    heading = font(27, True)
    body = font(24)
    small = font(19)
    draw.text((70, 45), "CineCore · Source Selection Audit", fill="#f7fafc", font=title)
    draw.text((70, 105), "Metadata + local ffprobe only · audio/video were not sent to a model", fill="#a7b5cc", font=small)

    stages = [
        ("INTERNET CANDIDATES", report["candidate_metadata"], f"{report['candidate_video']} video · {report['candidate_stills']} still"),
        ("MATERIALIZED", report["materialized_sources"], f"{report['materialized_video_files']} video files · {report['materialized_still_files']} still"),
        ("VAULT ATOMS", report["vault_atoms"], f"{report['vault_video_atoms']} video · {report['vault_still_atoms']} still"),
        ("TIMELINE PICKS", report["selected_beats"], f"{report['selected_video_atoms']} video · {report['selected_still_atoms']} still"),
    ]
    max_value = max(item[1] for item in stages)
    y = 185
    colors = ["#6574cd", "#3fbac2", "#45c486", "#f7b955"]
    for (label, value, detail), color in zip(stages, colors):
        draw.text((75, y), label, fill="#d7e0ee", font=heading)
        draw.rounded_rectangle((450, y + 2, 1450, y + 47), 12, fill="#1a2440")
        width = int(1000 * value / max_value)
        draw.rounded_rectangle((450, y + 2, 450 + max(width, 8), y + 47), 12, fill=color)
        draw.text((1480, y - 2), str(value), fill="#ffffff", font=heading)
        draw.text((450, y + 58), detail, fill="#9fb0c9", font=small)
        y += 125

    draw.text((75, y + 8), "QUALITY GATES", fill="#d7e0ee", font=heading)
    gates = [
        ("Local paths existing", f"{report['local_paths_existing']}/{report['vault_atoms']}"),
        ("Video atoms ffprobe", f"{report['video_atoms_ffprobe_ok']}/{report['vault_video_atoms']}"),
        ("Rejected atoms", str(report["rejected_atoms"])),
        ("Missing beats", str(report["missing_beats"])),
        ("Audit score", f"{report['audit_score']}/{report['audit_threshold']}"),
    ]
    gx, gy = 75, y + 65
    for i, (label, value) in enumerate(gates):
        x = gx + (i % 3) * 550
        yy = gy + (i // 3) * 95
        draw.rounded_rectangle((x, yy, x + 500, yy + 72), 12, fill="#131d35", outline="#293a60", width=2)
        draw.text((x + 18, yy + 10), label, fill="#9fb0c9", font=small)
        draw.text((x + 18, yy + 34), value, fill="#f7fafc", font=heading)

    py = 1030
    draw.text((75, py), "READ THIS CORRECTLY", fill="#ffcf74", font=heading)
    notes = [
        "Candidate metadata is not the same as observed, licensed footage.",
        "Vault atoms are derived shot fragments, so their count can exceed source files.",
        "Timeline picks are solved editorial choices, not a guarantee of artistic quality.",
        f"The existing audit is a warning signal. It reports {weak_beats} beats below its {report['audit_threshold']} threshold.",
    ]
    for i, line in enumerate(notes):
        draw.text((90, py + 48 + i * 38), f"• {line}", fill="#c6d1e2", font=body)
    canvas.save(output / "source_funnel.png", quality=95)

    # A second static diagnostic focuses on the reasons for low scores.
    issue_counts = Counter()
    for item in audit.get("weak_beats", []):
        for issue in item.get("issues", []):
            issue_counts[issue.split("(", 1)[0].strip()] += 1
    worst = sorted(audit.get("weak_beats", []), key=lambda item: float(item.get("overall_score", 99)))[:10]
    why = Image.new("RGB", (1800, 1280), "#0b1020")
    wd = ImageDraw.Draw(why)
    wd.text((70, 45), "Why CineCore scored low", fill="#f7fafc", font=title)
    wd.text((70, 105), "Static audit of the selected timeline · no model video/audio inspection", fill="#a7b5cc", font=small)
    wd.text((75, 175), "ISSUE FREQUENCY", fill="#d7e0ee", font=heading)
    max_issue = max(issue_counts.values(), default=1)
    issue_labels = {
        "flat_stretch_no_pattern_interrupt": "flat stretch without pattern interrupt",
        "low_siglip": "low visual-to-narration match",
        "stale_static_photo_hold": "static photo held too long",
        "long_static_photo_streak": "long streak of static photos",
        "stale_long_clip": "long clip held too long",
        "low_res": "low resolution",
        "heavy_letterbox": "heavy letterbox",
    }
    iy = 225
    for issue, count in issue_counts.most_common():
        label = issue_labels.get(issue, issue)
        wd.text((80, iy), label, fill="#cbd5e1", font=body)
        wd.rounded_rectangle((650, iy + 4, 1400, iy + 39), 10, fill="#1a2440")
        wd.rounded_rectangle((650, iy + 4, 650 + int(750 * count / max_issue), iy + 39), 10, fill="#ef6b73")
        wd.text((1450, iy - 2), str(count), fill="#ffffff", font=heading)
        iy += 62
    wy = 700
    wd.text((75, wy), "LOWEST-SCORING BEATS", fill="#d7e0ee", font=heading)
    wd.text((75, wy + 45), "Beat · score · time range · chosen atom · reason", fill="#9fb0c9", font=small)
    wy += 88
    for item in worst:
        beat = item.get("beat_id", "?")
        score = float(item.get("overall_score", 0.0))
        start = float(item.get("start_ms", 0)) / 1000
        end = float(item.get("end_ms", 0)) / 1000
        reasons = ", ".join(issue_labels.get(i.split("(", 1)[0].strip(), i.split("(", 1)[0].strip()) for i in item.get("issues", [])[:2])
        line = f"N{int(beat):02d} · {score:.2f}/10 · {start:.1f}–{end:.1f}s · {item.get('chosen_atom_id', '')}"
        wd.text((80, wy), line, fill="#f7fafc", font=body)
        wd.text((105, wy + 32), reasons, fill="#ffb4b8", font=small)
        wy += 68
    why.save(output / "why_score_low.png", quality=95)
    return report


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--project", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = build(args.repo.resolve(), args.project.resolve(), args.output.resolve())
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()

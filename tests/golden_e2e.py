"""Offline CapCut contract test. Requires a built CLI, ffmpeg and ffprobe."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TRACKS = "V1 V2 V3 V4 T1 T2 A1 A2 A3 A4 A5 V5 T3".split()


def run(*args):
    proc = subprocess.run(list(map(str, args)), cwd=ROOT, capture_output=True,
                          encoding="utf-8", errors="replace", timeout=180)
    if proc.returncode:
        raise RuntimeError(f"{args[:2]} ({proc.returncode})\n{proc.stdout}\n{proc.stderr}")
    return proc.stdout.strip()


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding="utf-8")


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def generate(media):
    media.mkdir(parents=True, exist_ok=True)
    srt = media / "script.srt"
    words = ["Ánh sáng đầu ngày", "Tấm ảnh cũ", "Hai mốc thời gian", "Chuyển động", "Kết thúc"]
    srt.write_text("\n\n".join(
        f"{i+1}\n00:00:{4*i:02},000 --> 00:00:{4*(i+1):02},000\n{w} [VISUAL: item {i}]"
        for i, w in enumerate(words)), encoding="utf-8")
    ff = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i"]
    for name, hz in [("voice", 330), ("score", 110)]:
        run(*ff, f"sine=frequency={hz}:duration=20:sample_rate=48000",
            "-af", "volume=0.2", media / f"{name}.wav")
    atoms = []
    for i, name in enumerate(["one.mp4", "archive.png", "portrait.png", "two.mp4", "end.png"]):
        p = media / name
        still = p.suffix == ".png"
        if still:
            color = {1: "18354a", 2: "de9f54", 4: "396358"}[i]
            run(*ff, f"color=0x{color}:s=1280x720", "-frames:v", "1", p)
        else:
            pattern = "testsrc2" if i == 0 else "smptebars"
            run(*ff, f"{pattern}=s=1280x720:r=30:d=6", "-c:v", "libx264",
                "-pix_fmt", "yuv420p", "-preset", "ultrafast", "-crf", "29", p)
        atoms.append(dict(atom_id=f"a{i}", source_id=f"src{i}", source_title=words[i],
                          uri=str(p), kind="photo" if still else "video", phase="then",
                          end_ms=6000, width=1280, height=720, action_caption=f"item {i}"))
    return atoms


def check_draft(draft, expected_us):
    data = load(draft / "draft_content.json")
    meta = load(draft / "draft_meta_info.json")
    assert data["duration"] == meta["tm_duration"] == expected_us
    assert data == load(draft / "Timelines" / data["id"] / "draft_content.json")
    assert meta["draft_id"] in {d["draft_id"] for d in load(draft.parent / "root_meta_info.json")["all_draft_store"]}
    tracks = data["tracks"]
    assert [t["name"].split("_")[0] for t in tracks] == TRACKS
    assert len({t["id"] for t in tracks}) == 13
    materials = {m["id"]: m for group in data["materials"].values() if isinstance(group, list)
                 for m in group if isinstance(m, dict) and "id" in m}
    for mat in materials.values():
        if mat.get("path"):
            assert Path(mat["path"]).is_file(), mat["path"]
    signature = {}
    for t in tracks:
        spans = []
        for seg in t["segments"]:
            assert seg["material_id"] in materials
            for ref in seg.get("extra_material_refs", []):
                assert ref in materials, ref
            timer = seg["target_timerange"]
            start, dur = timer["start"], timer["duration"]
            assert start >= 0 and dur > 0 and start + dur <= expected_us, (t["name"], timer)
            spans.append([start, dur])
        signature[t["name"]] = spans
    cursor = 0
    for start, dur in signature["V1_MainFootage"]:
        assert start == cursor, (start, cursor)
        cursor += dur
    assert cursor == expected_us
    assert signature["A1_Voiceover"] and signature["A2_BackgroundMusic"]
    return signature


def golden(cli, out, plugin="top15_docu"):
    media = out / "media"
    atoms = generate(media)
    project = out / plugin
    bp, vault, solved = [project / f"{x}.json" for x in ("blueprint", "vault", "solved")]
    run(cli, "init", "--project-dir", project, "--plugin", plugin, "--topic", "CineCore",
        "--title", "Kiểm thử 20 giây", "--srt", media / "script.srt", "--voice", media / "voice.wav",
        "--bgm", media / "score.wav")
    plan = load(bp)
    assert len(plan["nodes"]) == len(atoms)
    for n, a in zip(plan["nodes"], atoms):
        n["media_mode"] = "photo" if a["kind"] == "photo" else "film"
        n["required_scene_id"] = a["scene_id"] = a["atom_id"]
    save(bp, plan)
    save(vault, dict(topic="CineCore", model_id="offline", atoms=atoms))
    run(cli, "cut", "--blueprint", bp, "--vault", vault, "--out", solved, "--plugin", plugin)
    assert [n["chosen_atom_id"] for n in load(solved)["nodes"]] == [a["atom_id"] for a in atoms]
    print(run(cli, "validate", "--solved", solved, "--vault", vault, "--strict"))
    drafts = out / "drafts"
    name = "CineCore_" + plugin
    if (drafts / name).exists():
        raise FileExistsError("Use an empty output directory for each golden run")
    print(run(cli, "export", "--solved", solved, "--vault", vault, "--out-dir", project / "export",
              "--plugin", plugin, "--draft-name", name, "--drafts-root", drafts,
              "--register-in-capcut", "--max-render", "0"))
    signature = check_draft(drafts / name, 20_000_000)
    assert len(signature["V1_MainFootage"]) == 5
    save(project / "signature.json", signature)
    print(f"PASS 20s, 5 shots, 13 tracks, all references resolved ({plugin})")
    return signature


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", type=Path, required=True)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--plugin", default="top15_docu")
    args = ap.parse_args()
    if args.out:
        golden(args.cli.resolve(), args.out.resolve(), args.plugin)
    else:
        with tempfile.TemporaryDirectory(prefix="cinecore-") as temp:
            golden(args.cli.resolve(), Path(temp), args.plugin)

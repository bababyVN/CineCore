"""CineCore 7.0-beta Autonomous Watch-Listen-Patch Critic Worker.

Screens a 480p NVENC proxy preview video alongside solved.json & audit_report.json,
optionally using Gemini multimodal video+audio screening (via GEMINI_API_KEY, stdlib only),
with deterministic local critique-to-patch generation as fallback.
"""

from __future__ import annotations

import argparse
import base64
import re
import json
import os
import time
import urllib.error
import urllib.request
from pathlib import Path


def _extract_json_array(raw: str) -> list[dict] | None:
    txt = raw.strip()
    if "```" in txt:
        parts = txt.split("```")
        for part in parts:
            cleaned = part.strip()
            if cleaned.startswith("json"):
                cleaned = cleaned[4:].strip()
            if cleaned.startswith("[") or cleaned.startswith("{"):
                txt = cleaned
                break
    try:
        parsed = json.loads(txt)
        if isinstance(parsed, list):
            return parsed
        if isinstance(parsed, dict) and isinstance(parsed.get("patches"), list):
            return parsed["patches"]
    except Exception:
        pass
    s = txt.find("[")
    e = txt.rfind("]")
    if 0 <= s < e:
        try:
            parsed = json.loads(txt[s : e + 1])
            if isinstance(parsed, list):
                return parsed
        except Exception:
            return None
    return None


def _run_gemini_video_critic(
    video_path: Path,
    solved: dict,
    audit: dict,
    model: str,
    api_key: str,
) -> list[dict]:
    data = video_path.read_bytes()
    upload_url = f"https://generativelanguage.googleapis.com/upload/v1beta/files?key={api_key}"
    req = urllib.request.Request(
        upload_url,
        data=data,
        method="POST",
        headers={
            "X-Goog-Upload-Protocol": "raw",
            "Content-Type": "video/mp4",
        },
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        up_json = json.loads(resp.read().decode("utf-8"))
    file_obj = up_json.get("file", {})
    file_uri = file_obj.get("uri")
    file_name = file_obj.get("name")
    if not file_uri:
        raise RuntimeError("Gemini file upload missing uri")

    # Poll briefly until ACTIVE
    if file_name:
        for _ in range(15):
            st_req = urllib.request.Request(
                f"https://generativelanguage.googleapis.com/v1beta/{file_name}?key={api_key}"
            )
            with urllib.request.urlopen(st_req, timeout=30) as st_resp:
                state = json.loads(st_resp.read().decode("utf-8")).get("state", "ACTIVE")
            if state == "ACTIVE":
                break
            if state == "FAILED":
                raise RuntimeError("Gemini video file processing failed")
            time.sleep(1.5)

    beat_summary = [
        {
            "id": sn["node"]["id"],
            "start_ms": sn["node"]["start_ms"],
            "end_ms": sn["node"]["end_ms"],
            "tier": sn["node"].get("tier"),
            "narration": sn["node"].get("narration", "")[:120],
            "chosen_atom_id": sn.get("chosen_atom_id"),
            "alternates": [c["atom_id"] for c in sn.get("top_candidates", [])[1:4]],
        }
        for sn in solved.get("nodes", [])[:40]
    ]
    prompt = (
        "You are a Senior Creative Director screening this rough-cut proxy video with audio.\n"
        "Check: (1) Hook 15s impact & whether a breather pause after hook is needed; "
        "(2) Burned-in subtitles, corner streamer boxes, lip-flap on B-roll, or jarring visual mismatches; "
        "(3) Overly literal visuals where metaphor/contrast helps; (4) Audio/GFX timing alignment.\n"
        "Return ONLY a JSON array of patch ops using these schemas:\n"
        '- {"op":"insert_breather","after_beat":1,"duration_ms":1200,"reason":"..."}\n'
        '- {"op":"reject_and_reswap","beat":4,"atom_id":"old","reason":"..."}\n'
        '- {"op":"shift_gfx_cue","beat":5,"delta_ms":-300,"reason":"..."}\n'
        '- {"op":"refine_cut","beat":4,"delta_ms":-120,"reason":"..."}\n'
        '- {"op":"set_visual_strategy","beat":6,"strategy":"metaphor","visual_cue":"...","reason":"..."}\n\n'
        f"Audit summary: {json.dumps(audit.get('actionable_summary', []))}\n"
        f"Beats: {json.dumps(beat_summary)}"
    )

    gen_url = f"https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
    payload = json.dumps(
        {
            "contents": [
                {
                    "parts": [
                        {"fileData": {"mimeType": "video/mp4", "fileUri": file_uri}},
                        {"text": prompt},
                    ]
                }
            ],
            "generationConfig": {"temperature": 0.2},
        }
    ).encode("utf-8")
    g_req = urllib.request.Request(
        gen_url, data=payload, method="POST", headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(g_req, timeout=120) as g_resp:
        g_json = json.loads(g_resp.read().decode("utf-8"))
    parts = g_json["candidates"][0]["content"]["parts"]
    text = "".join(p.get("text", "") for p in parts)
    ops = _extract_json_array(text)
    if ops is None:
        raise RuntimeError("Gemini output did not parse into JSON patch array")
    return ops


def _run_openai_video_critic(
    selected: dict,
    windows: list[dict],
    audit: dict,
    model: str,
    api_key: str,
) -> list[dict]:
    beat_summary = [
        {
            "id": sn["node"]["id"],
            "start_ms": sn["node"]["start_ms"],
            "end_ms": sn["node"]["end_ms"],
            "tier": sn["node"].get("tier"),
            "narration": sn["node"].get("narration", "")[:120],
            "chosen_atom_id": sn.get("chosen_atom_id"),
            "alternates": [c["atom_id"] for c in sn.get("top_candidates", [])[1:4]],
        }
        for sn in selected.get("nodes", [])[:40]
    ]
    prompt = (
        "You are a Senior Creative Director screening contact sheets and audio rhythm X-rays.\n"
        "Check: (1) Hook 15s impact; (2) Burned-in subtitles, corner streamer boxes, lip-flap, "
        "or visual mismatches; (3) Overly literal visuals; (4) Cut/GFX timing alignment (±160ms refine_cut).\n"
        "Return ONLY a JSON array of patch ops:\n"
        '- {"op":"reject_and_reswap","beat":4,"atom_id":"old","replacement_atom_id":"alt","reason":"..."}\n'
        '- {"op":"shift_gfx_cue","beat":5,"delta_ms":-300,"reason":"..."}\n'
        '- {"op":"refine_cut","beat":4,"delta_ms":-120,"reason":"..."}\n'
        '- {"op":"set_visual_strategy","beat":6,"strategy":"metaphor","visual_cue":"...","reason":"..."}\n\n'
        f"Windows: {json.dumps(windows, ensure_ascii=False)}\n"
        f"Audit summary: {json.dumps(audit.get('actionable_summary', []), ensure_ascii=False)}\n"
        f"Beats: {json.dumps(beat_summary, ensure_ascii=False)}"
    )
    content: list[dict] = [{"type": "input_text", "text": prompt}]
    seen_imgs: set[Path] = set()
    for win in windows[:5]:
        manifest = Path(win["manifest"])
        if not manifest.is_file():
            continue
        media = json.loads(manifest.read_text(encoding="utf-8-sig"))
        for fname in media.get("images", [])[:3]:
            img_p = (manifest.parent / fname).resolve()
            if not img_p.is_file() or img_p in seen_imgs or len(seen_imgs) >= 10:
                continue
            seen_imgs.add(img_p)
            mime = "image/png" if img_p.suffix.lower() == ".png" else "image/jpeg"
            b64 = base64.b64encode(img_p.read_bytes()).decode("ascii")
            content.append({"type": "input_image", "image_url": f"data:{mime};base64,{b64}"})

    payload = json.dumps(
        {"model": model, "input": [{"role": "user", "content": content}], "temperature": 0.2}
    ).encode("utf-8")
    req = urllib.request.Request(
        "https://api.openai.com/v1/responses",
        data=payload,
        method="POST",
        headers={"Content-Type": "application/json", "Authorization": f"Bearer {api_key}"},
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        res_json = json.loads(resp.read().decode("utf-8"))
    text = res_json.get("output_text") or ""
    if not text:
        chunks = [
            c.get("text", "")
            for item in res_json.get("output", [])
            for c in item.get("content", [])
            if isinstance(c, dict)
        ]
        text = "".join(chunks)
    ops = _extract_json_array(text)
    if ops is None:
        raise RuntimeError("OpenAI critic output did not parse into JSON patch array")
    return ops


def _run_local_critic(solved: dict, audit: dict) -> list[dict]:
    patches: list[dict] = []
    nodes = solved.get("nodes", [])
    by_id = {sn["node"]["id"]: sn for sn in nodes}

    swap_issues = {
        "burned_in_subtitles",
        "streamer_pip_box",
        "lip_flap_on_broll",
        "content_id_continuous_clip",
        "dirty_rejected_atom",
    }
    for wb in audit.get("weak_beats", []):
        bid = wb.get("beat_id")
        issues = set(wb.get("issues", []))
        hit = issues & swap_issues
        if not hit:
            continue
        sn = by_id.get(bid)
        if not sn:
            continue
        cur_id = sn.get("chosen_atom_id")
        cands = sn.get("top_candidates", [])
        alt = next((c["atom_id"] for c in cands if c.get("atom_id") and c["atom_id"] != cur_id), None)
        if alt:
            patches.append(
                {
                    "op": "reject_and_reswap",
                    "beat": bid,
                    "atom_id": cur_id,
                    "replacement_atom_id": alt,
                    "reason": f"auto_swap ({', '.join(sorted(hit))})",
                }
            )

    # Insert one clean breather after the Hook beat (if none exists yet)
    has_any_pause = any(
        (sn["node"].get("pre_pause_ms", 0) > 0 or sn["node"].get("post_pause_ms", 0) > 0)
        for sn in nodes
    )
    if not has_any_pause and len(nodes) >= 3 and solved.get("timeline_mode") != "dialogue_montage":
        hook_sn = next((sn for sn in nodes if sn["node"].get("is_hook")), nodes[0])
        hn = hook_sn["node"]
        dur = int(hn.get("end_ms", 0)) - int(hn.get("start_ms", 0))
        if dur >= 2200:
            patches.append(
                {
                    "op": "insert_breather",
                    "after_beat": hn["id"],
                    "duration_ms": 1200,
                    "reason": "hook_breathing_room_before_narrative_turn",
                }
            )

    return patches


def review_windows(solved, duration):
    windows = [(0, min(duration, 30000), "hook")]
    ranked = []
    drop = (solved.get("music_structure") or {}).get("drop_ms")
    if isinstance(drop, int):
        ranked.append((-2., drop, "drop"))
    for sn in solved.get("nodes", []):
        n = sn["node"]
        top = next((c for c in sn.get("top_candidates", []) if c.get("atom_id") == sn.get("chosen_atom_id")), {})
        score = re.search(r"SigLIP=(-?\d+(?:\.\d+)?)", top.get("reason", ""))
        if not sn.get("chosen_atom_id") or sn.get("needs_refill") or (score and float(score[1]) < .12):
            ranked.append((float(score[1]) if score else -1., (n["start_ms"]+n["end_ms"])//2, f"beat {n['id']}"))
    for _, center, why in sorted(ranked):
        if not 0 <= center < duration or any(a <= center < b for a, b, _ in windows):
            continue
        start = max(0, min(duration-5000, center-2500))
        windows.append((start, min(duration, start+5000), why))
        if len(windows) == 5:
            break
    return windows


def targeted_review(video, solved, destination):
    if __package__:
        from .video_read import read_video, probe, summary
    else:
        from video_read import read_video, probe, summary
    duration, _ = probe(video)
    nodes = solved.get("nodes", [])
    index, keep = [], set()
    for a, b, why in review_windows(solved, duration):
        beats = [sn["node"] for sn in nodes if sn["node"]["start_ms"] < b and sn["node"]["end_ms"] > a]
        keep.update(n["id"] for n in beats)
        folder, report = read_video(video, destination, a, b, "overview" if why == "hook" else "zoom",
                                    fps=8, cuts=[n["start_ms"] for n in beats])
        index.append(dict(reason=why, manifest=str(folder/"review.json"), **summary(report)))
    destination.mkdir(parents=True, exist_ok=True)
    (destination/"windows.json").write_text(json.dumps(index, ensure_ascii=False, indent=2), encoding="utf-8")
    return {**solved, "nodes": [sn for sn in nodes if sn["node"]["id"] in keep]}, index


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Autonomous Watch-Listen-Patch Critic")
    ap.add_argument("--video", required=True)
    ap.add_argument("--solved", required=True)
    ap.add_argument("--audit", required=True)
    ap.add_argument("--out-patches", required=True)
    ap.add_argument(
        "--backend",
        default="auto",
        choices=["auto", "gemini", "openai", "local", "ollama"],
    )
    ap.add_argument("--targeted", action="store_true")
    ap.add_argument("--model")
    args = ap.parse_args()
    if args.backend == "ollama":
        args.targeted = True
        args.model = args.model or "qwen2.5vl:3b"
    elif args.backend == "openai":
        args.targeted = True
        args.model = args.model or "gpt-6.3-astra"
    elif not args.model:
        args.model = "gemini-2.5-flash"

    solved = json.loads(Path(args.solved).read_text(encoding="utf-8-sig"))
    audit = json.loads(Path(args.audit).read_text(encoding="utf-8-sig"))
    video_p = Path(args.video)

    api_key = os.environ.get("GEMINI_API_KEY", "").strip()
    openai_key = os.environ.get("OPENAI_API_KEY", "").strip()
    use_gemini = args.backend == "gemini" or (args.backend == "auto" and bool(api_key))
    use_openai_auto = args.backend == "auto" and not api_key and bool(openai_key) and not args.targeted
    if use_openai_auto:
        args.targeted = True
        if args.model == "gemini-2.5-flash":
            args.model = "gpt-6.3-astra"

    used_mode = "local"
    patches: list[dict] = []
    if args.targeted:
        selected, windows = targeted_review(video_p, solved, Path(args.out_patches).parent / "review")
        patches = _run_local_critic(selected, audit)
        used_mode = "targeted:local"
        if args.backend == "gemini":
            # A user explicitly selecting Gemini may submit the bounded, time-labelled reel only.
            if not api_key:
                raise ValueError("Missing GEMINI_API_KEY")
            from targeted_reel import build_reel
            reel = build_reel(video_p, windows, Path(args.out_patches).parent)
            patches = _run_gemini_video_critic(reel, selected, audit, args.model, api_key)
            used_mode = "targeted:gemini"
        elif args.backend == "openai" or use_openai_auto:
            if not openai_key:
                raise ValueError("Missing OPENAI_API_KEY")
            try:
                patches = _run_openai_video_critic(selected, windows, audit, args.model, openai_key)
                used_mode = f"targeted:openai:{args.model}"
            except Exception as exc:
                if args.backend == "openai":
                    raise
                print(f"WATCH_CRITIC WARN: OpenAI critic failed ({exc}), retaining local checks")
                used_mode = "targeted:local_fallback"
        elif args.backend == "ollama":
            try:
                if __package__:
                    from .local_critic import review
                else:
                    from local_critic import review
                patches, kind = review(selected, windows, args.model)
                used_mode = f"targeted:ollama:{kind}:{args.model}"
            except Exception as exc:
                print(f"WATCH_CRITIC WARN: Ollama unavailable ({exc}), retaining local checks")
                used_mode = "targeted:local_fallback"
    elif use_gemini and api_key and video_p.is_file():
        try:
            patches = _run_gemini_video_critic(video_p, solved, audit, args.model, api_key)
            used_mode = f"gemini:{args.model}"
        except Exception as exc:
            print(f"WATCH_CRITIC WARN: Gemini screening failed ({exc}), falling back to local")
            patches = _run_local_critic(solved, audit)
            used_mode = "local_fallback"
    else:
        patches = _run_local_critic(solved, audit)

    if args.targeted:
        if __package__:
            from .local_critic import valid_patches
        else:
            from local_critic import valid_patches
        patches = valid_patches(patches, selected)
    out_p = Path(args.out_patches)
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(patches, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"WATCH_CRITIC OK ({used_mode}) -> {out_p} | patches={len(patches)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

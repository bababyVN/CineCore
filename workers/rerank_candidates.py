"""Stage-2 Visual Reranker over Top-5 diverse candidate strips for weak/Hook/Hero beats."""
from __future__ import annotations

import argparse
import base64
import json
import os
import re
import urllib.request
from pathlib import Path
if __package__:
    from .editorial_metadata import chosen_similarity, visual_request
else:
    from editorial_metadata import chosen_similarity, visual_request
from PIL import Image, ImageDraw, ImageFont


def _load_font(size: int):
    for name in ("segoeui.ttf", "DejaVuSans.ttf", "arial.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default()


def _select_target_beats(solved: dict, siglip_floor: float) -> list[dict]:
    nodes = solved.get("nodes") or []
    selected: list[dict] = []
    for idx, sn in enumerate(nodes):
        n = sn.get("node") or {}
        if n.get("channel") == "gfx" or n.get("is_breather") or n.get("pinned_atom_id"):
            continue
        cands = sn.get("top_candidates") or []
        if not cands:
            continue
        chosen = sn.get("chosen_atom_id")
        if n.get("tier") == "quote" or n.get("direction"):
            continue
        sim = chosen_similarity(sn)
        is_target = bool(n.get("is_hook")) or n.get("tier") == "hero" or bool(sn.get("needs_refill")) or (chosen is None) or (sim is None or sim < siglip_floor)
        if not is_target:
            continue
        prev_narr = (nodes[idx - 1].get("node") or {}).get("narration", "") if idx > 0 else ""
        next_narr = (nodes[idx + 1].get("node") or {}).get("narration", "") if idx + 1 < len(nodes) else ""
        selected.append({
            "beat_id": n["id"],
            "tier": n.get("tier", "broll"),
            "is_hook": bool(n.get("is_hook")),
            "sim": sim,
            "narration": n.get("narration", ""),
            "visual_cue": visual_request(n),
            "prev_narration": prev_narr,
            "next_narration": next_narr,
            "candidates": cands[:5],
        })
    return selected


def render_rerank_batches(solved: dict, vault: dict, out_dir: Path, siglip_floor: float = 0.14, batch_size: int = 8, max_batches: int = 6) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    atom_map = {a["atom_id"]: a for a in (vault.get("atoms") or [])}
    targets = _select_target_beats(solved, siglip_floor)
    font_hdr = _load_font(16)
    font_sm = _load_font(13)

    batches = []
    tile_w, tile_h = 300, 168
    row_hdr_h = 46
    cap_h = 36
    row_h = row_hdr_h + tile_h + cap_h + 10
    sheet_w = 5 * (tile_w + 8) + 12

    for b_idx in range(0, min(len(targets), batch_size * max_batches), batch_size):
        chunk = targets[b_idx : b_idx + batch_size]
        sheet_h = len(chunk) * row_h + 12
        canvas = Image.new("RGB", (sheet_w, sheet_h), (14, 18, 28))
        draw = ImageDraw.Draw(canvas)

        batch_items = []
        for r_i, item in enumerate(chunk):
            y0 = 8 + r_i * row_h
            bid = item["beat_id"]
            tag = "HOOK" if item["is_hook"] else item["tier"].upper()
            cue = (item["visual_cue"] or item["narration"])[:110]
            measured = "unmeasured" if item["sim"] is None else f'{item["sim"]:.3f}'
            hdr = f"Beat #{bid} [{tag} | SigLIP={measured}] Voice: {item['narration'][:75]} | Cue: {cue}"
            draw.rectangle([6, y0, sheet_w - 6, y0 + row_hdr_h - 4], fill=(24, 34, 54))
            draw.text((12, y0 + 10), hdr[:155], fill=(248, 250, 252), font=font_hdr)

            cand_meta = []
            for c_i, c in enumerate(item["candidates"][:5]):
                aid = c["atom_id"]
                atom = atom_map.get(aid) or {}
                x0 = 10 + c_i * (tile_w + 8)
                y_img = y0 + row_hdr_h
                img_p = atom.get("filmstrip_path") or atom.get("thumb_path") or ""
                if img_p and Path(img_p).is_file():
                    try:
                        with Image.open(img_p) as im:
                            im_r = im.convert("RGB").resize((tile_w, tile_h), Image.Resampling.LANCZOS)
                            canvas.paste(im_r, (x0, y_img))
                    except Exception:
                        draw.rectangle([x0, y_img, x0 + tile_w, y_img + tile_h], fill=(40, 20, 20))
                else:
                    draw.rectangle([x0, y_img, x0 + tile_w, y_img + tile_h], fill=(32, 38, 52))
                draw.rectangle([x0 + 4, y_img + 4, x0 + 38, y_img + 28], fill=(245, 158, 11))
                draw.text((x0 + 11, y_img + 6), f"[{c_i + 1}]", fill=(9, 9, 11), font=font_hdr)
                ttl = (atom.get("source_title") or aid)[:30]
                tr = (atom.get("transcript") or atom.get("context_text") or "")[:34]
                draw.text((x0 + 4, y_img + tile_h + 3), f"{ttl}", fill=(226, 232, 240), font=font_sm)
                draw.text((x0 + 4, y_img + tile_h + 19), f"{tr}", fill=(148, 163, 184), font=font_sm)
                cand_meta.append({"slot": c_i + 1, "atom_id": aid, "title": atom.get("source_title", ""), "transcript": atom.get("transcript", "")})

            batch_items.append({**item, "candidates": cand_meta})

        sheet_p = out_dir / f"rerank_batch_{(b_idx // batch_size) + 1:02d}.jpg"
        canvas.save(sheet_p, quality=90)
        batches.append({"sheet_path": str(sheet_p), "beats": batch_items})

    manifest = {"target_count": len(targets), "batches": batches}
    (out_dir / "rerank_manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    return manifest


def _extract_json(text: str) -> dict:
    m = re.search(r"\{.*\}", text, re.S)
    return json.loads(m.group(0)) if m else {}


def _prompt_for_batch(batch: dict) -> str:
    lines = [
        "You are a film editor visually reranking Top-5 candidate shots per Beat from the attached strip image.",
        "Pick the single best slot 1..5 matching the narrative context/emotion and clean visuals, or 0 if ALL 5 are irrelevant/trash (MISSING).",
        'Return strict JSON: {"decisions": [{"beat_id": <int>, "pick": <0..5>, "reason": "<short>"}]}.',
    ]
    for b in batch["beats"]:
        cstr = "; ".join(f"[{c['slot']}] {c['title']} ({c['transcript'][:45]})" for c in b["candidates"])
        lines.append(f"Beat #{b['beat_id']}: prev='{b['prev_narration'][:45]}' | curr='{b['narration'][:70]}' | next='{b['next_narration'][:45]}' | cands: {cstr}")
    return "\n".join(lines)


def _call_backend(backend: str, model: str, sheet_path: Path, prompt: str) -> dict:
    img_b64 = base64.b64encode(sheet_path.read_bytes()).decode("ascii")
    if backend == "ollama":
        req = urllib.request.Request(
            "http://127.0.0.1:11434/api/chat",
            data=json.dumps({
                "model": model or "qwen2.5vl:3b",
                "stream": False,
                "messages": [{"role": "user", "content": prompt, "images": [img_b64]}],
            }).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=120) as r:
            body = json.loads(r.read().decode("utf-8"))
        return _extract_json(body.get("message", {}).get("content", ""))
    if backend == "gemini":
        key = os.environ.get("GEMINI_API_KEY", "").strip()
        if not key:
            raise ValueError("Missing GEMINI_API_KEY for --rerank gemini")
        mdl = model or "gemini-2.5-flash"
        req = urllib.request.Request(
            f"https://generativelanguage.googleapis.com/v1beta/models/{mdl}:generateContent?key={key}",
            data=json.dumps({
                "contents": [{"parts": [
                    {"text": prompt},
                    {"inline_data": {"mime_type": "image/jpeg", "data": img_b64}},
                ]}],
                "generationConfig": {"responseMimeType": "application/json"},
            }).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=90) as r:
            body = json.loads(r.read().decode("utf-8"))
        txt = body["candidates"][0]["content"]["parts"][0]["text"]
        return _extract_json(txt)
    if backend == "openai":
        key = os.environ.get("OPENAI_API_KEY", "").strip()
        if not key:
            raise ValueError("Missing OPENAI_API_KEY for --rerank openai")
        mdl = model or "gpt-6.3-astra"
        req = urllib.request.Request(
            "https://api.openai.com/v1/responses",
            data=json.dumps({
                "model": mdl,
                "input": [{
                    "role": "user",
                    "content": [
                        {"type": "input_text", "text": prompt},
                        {"type": "input_image", "image_url": f"data:image/jpeg;base64,{img_b64}"},
                    ],
                }],
            }).encode("utf-8"),
            headers={"Content-Type": "application/json", "Authorization": f"Bearer {key}"},
        )
        with urllib.request.urlopen(req, timeout=90) as r:
            body = json.loads(r.read().decode("utf-8"))
        txt = body.get("output_text") or json.dumps(body)
        return _extract_json(txt)
    return {}


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore Stage-2 Top-5 Visual Reranker")
    ap.add_argument("--solved", type=Path, required=True)
    ap.add_argument("--vault", type=Path, required=True)
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--out-lock", type=Path, required=True)
    ap.add_argument("--backend", default="none", choices=["none", "ollama", "gemini", "openai"])
    ap.add_argument("--model", default="")
    ap.add_argument("--siglip-floor", type=float, default=0.14)
    ap.add_argument("--batch-size", type=int, default=8)
    ap.add_argument("--max-batches", type=int, default=6)
    args = ap.parse_args()

    solved = json.loads(args.solved.read_text(encoding="utf-8-sig"))
    vault = json.loads(args.vault.read_text(encoding="utf-8-sig"))
    manifest = render_rerank_batches(solved, vault, args.out_dir, args.siglip_floor, args.batch_size, args.max_batches)

    picks: dict[str, str] = {}
    reject_atoms: list[str] = []
    missing_beats: list[int] = []

    if args.backend != "none" and manifest["batches"]:
        for batch in manifest["batches"]:
            try:
                res = _call_backend(args.backend, args.model, Path(batch["sheet_path"]), _prompt_for_batch(batch))
            except Exception as exc:
                print(f"RERANK WARN ({args.backend}): {exc}")
                continue
            by_id = {b["beat_id"]: b for b in batch["beats"]}
            for d in res.get("decisions") or []:
                bid = d.get("beat_id")
                pick = d.get("pick")
                if bid not in by_id or not isinstance(pick, int):
                    continue
                cands = by_id[bid]["candidates"]
                if pick == 0:
                    missing_beats.append(bid)
                    if cands:
                        reject_atoms.append(cands[0]["atom_id"])
                elif 1 <= pick <= len(cands):
                    picks[str(bid)] = cands[pick - 1]["atom_id"]

    lock_obj = {
        "backend": args.backend,
        "picks": picks,
        "reject_atoms": sorted(set(reject_atoms)),
        "missing_beats": sorted(set(missing_beats)),
    }
    args.out_lock.parent.mkdir(parents=True, exist_ok=True)
    args.out_lock.write_text(json.dumps(lock_obj, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"Rerank [{args.backend}]: targets={manifest['target_count']} | batches={len(manifest['batches'])} | picks={len(picks)} | missing={len(missing_beats)} -> {args.out_lock}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

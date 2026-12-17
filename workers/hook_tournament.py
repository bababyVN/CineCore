"""2-Pass Script Polisher (Writer -> Harsh Editor) & Pairwise A/B Hook Tournament.

- `--mode polish-script`: converts abstract See-Say narration into concrete `visual_subtext`
  while preserving recorded words, explicit visual direction and the audio clock.
- `--mode hook-tournament`: renders a side-by-side Hook A (Cold-Open Action/Quote) vs
  Hook B (Paradox/Metaphor) visual comparison sheet (`hook_ab_sheet.jpg`) and outputs
  `hook_winner.json`.
"""
from __future__ import annotations

if __package__:
    from .model_policy import remote_model
else:
    from model_policy import remote_model

import argparse
import base64
import copy
import json
import os
import re
import urllib.request
from pathlib import Path

ABSTRACT_SUBTEXT_MAP = {
    "pressure": "extreme close-up eyes under harsh spotlight, dark silhouettes",
    "áp lực": "extreme close-up nervous eyes in dim blue room lighting",
    "secret": "dimly lit archival dossier folder opening on metal desk",
    "bí mật": "classified archive file and radar monitor in dark control room",
    "success": "solitary figure standing behind glass window overlooking city lights",
    "thành công": "alone in empty backstage corridor after applause fades",
    "betrayal": "half-lit face turning away in slow shadows, tense silence",
    "phản bội": "two silhouettes separating across rainy street night",
    "mystery": "dark radar sweep line crossing empty ocean grid coordinates",
    "bí ẩn": "dark ocean waves under moonlight searchlight beam",
}


def _call_llm_json(backend: str, model: str, prompt: str, image_path: Path | None = None) -> dict | None:
    model = remote_model(backend, model)
    if backend == "openai":
        key = os.environ.get("OPENAI_API_KEY", "").strip()
        if not key:
            return None
        content: list[dict] = [{"type": "input_text", "text": prompt}]
        if image_path and image_path.is_file():
            b64 = base64.b64encode(image_path.read_bytes()).decode("ascii")
            content.append({"type": "input_image", "image_url": f"data:image/jpeg;base64,{b64}"})
        req = urllib.request.Request(
            "https://api.openai.com/v1/responses",
            data=json.dumps({"model": model, "input": [{"role": "user", "content": content}], "temperature": 0.2}).encode("utf-8"),
            headers={"Content-Type": "application/json", "Authorization": f"Bearer {key}"},
        )
        with urllib.request.urlopen(req, timeout=90) as r:
            body = json.loads(r.read().decode("utf-8"))
        txt = body.get("output_text") or ""
    elif backend == "gemini":
        key = os.environ.get("GEMINI_API_KEY", "").strip()
        if not key:
            return None
        parts: list[dict] = [{"text": prompt}]
        if image_path and image_path.is_file():
            b64 = base64.b64encode(image_path.read_bytes()).decode("ascii")
            parts.append({"inline_data": {"mime_type": "image/jpeg", "data": b64}})
        mdl = model
        req = urllib.request.Request(
            f"https://generativelanguage.googleapis.com/v1beta/models/{mdl}:generateContent?key={key}",
            data=json.dumps({"contents": [{"parts": parts}]}).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=90) as r:
            body = json.loads(r.read().decode("utf-8"))
        txt = "".join(p.get("text", "") for p in body["candidates"][0]["content"]["parts"])
    else:
        return None
    s, e = txt.find("{"), txt.rfind("}")
    if 0 <= s < e:
        return json.loads(txt[s : e + 1])
    return None


def polish_script(bp: dict, backend: str = "local", model: str = "") -> tuple[dict, list[str]]:
    polished = copy.deepcopy(bp)
    notes: list[str] = []
    nodes = polished.get("nodes") or []
    for idx, n in enumerate(nodes):
        narr = str(n.get("narration") or "")
        cue = str(n.get("visual_cue") or "")
        if n.get("start_ms", 0) < 25000 and idx == 0 and not n.get("is_hook"):
            n["is_hook"] = True
            notes.append(f"beat {n.get('id')}: marked is_hook=true")
        # A script pass cannot create silence in a recording. Only an explicit
        # timeline edit may insert a pause and move downstream events.
        # A keyword in factual narration is not permission to invent a scene.
        if (n.get("visual_strategy") == "metaphor" and not n.get("direction")
                and not n.get("required_characters") and not n.get("required_scene_id")
                and not str(n.get("visual_subtext") or "").strip()
                and (not cue.strip() or cue.strip() == narr.strip())
                and not n.get("pinned_atom_id") and n.get("tier") != "quote"
                and n.get("channel") != "gfx"):
            low = narr.lower()
            for kw, subtext in ABSTRACT_SUBTEXT_MAP.items():
                if re.search(r"(?<!\w)" + re.escape(kw) + r"(?!\w)", low):
                    n["visual_subtext"] = subtext
                    n["visual_strategy"] = "metaphor"
                    notes.append(f"beat {n.get('id')}: No See-Say subtext for {kw!r}")
                    break

    if backend in ("openai", "gemini") and nodes:
        sample = [{"id": n["id"], "narration": n.get("narration", "")[:140], "visual_cue": n.get("visual_cue", "")[:120]}
                  for n in nodes if n.get("visual_strategy") in ("metaphor", "ironic_contrast")
                  and not n.get("direction") and not n.get("required_characters") and not n.get("required_scene_id")
                  and not n.get("pinned_atom_id") and n.get("tier") != "quote" and n.get("channel") != "gfx"
                  and not n.get("visual_subtext")][:25]
        if not sample:
            return polished, notes
        prompt = (
            "Act as a harsh senior documentary editor (Pass 2).\n"
            "Rewrite abstract cues into concrete physical camera shots ('No See-Say'). Return JSON "
            '{"upgrades":[{"id":1,"visual_subtext":"concrete physical shot","strategy":"metaphor|ironic_contrast"}]}:\n'
            + json.dumps(sample, ensure_ascii=False)
        )
        try:
            res = _call_llm_json(backend, model, prompt)
            up_map = {int(u["id"]): u for u in (res or {}).get("upgrades", []) if isinstance(u, dict) and "id" in u}
            for n in nodes:
                u = up_map.get(int(n["id"]))
                if (u and any(row["id"] == n["id"] for row in sample)
                        and str(u.get("visual_subtext") or "").strip()
                        and not n.get("pinned_atom_id") and n.get("tier") != "quote"
                        and n.get("channel") != "gfx"
                        and not n.get("visual_subtext")
                        and (not n.get("visual_cue") or n["visual_cue"] == n.get("narration"))):
                    n["visual_subtext"] = str(u["visual_subtext"]).strip()
                    notes.append(f"beat {n['id']}: {backend} Harsh-Editor upgrade")
        except Exception as exc:
            notes.append(f"LLM polish fallback to local ({exc})")

    return polished, notes


def run_hook_tournament(bp: dict, vault: dict, out_dir: Path, backend: str = "local", model: str = "") -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    nodes = bp.get("nodes") or []
    atoms = [a for a in (vault.get("atoms") or []) if a.get("clean")]
    # Variant A: highest-motion / dynamic video shots; Variant B: highest visual salience/speech quote shots
    var_a = sorted(atoms, key=lambda a: (1 if a.get("kind") == "video" else 0, float(a.get("motion_energy", 0.0))), reverse=True)[:4]
    var_b = sorted(atoms, key=lambda a: (1 if a.get("scene_card") else 0, 1 if float(a.get("luma", 0.5)) < 0.58 else 0, float(a.get("motion_energy", 0.0)) * 0.5), reverse=True)[:4]

    from PIL import Image, ImageDraw, ImageFont
    canvas = Image.new("RGB", (1320, 460), (14, 18, 28))
    draw = ImageDraw.Draw(canvas)
    font = ImageFont.load_default()
    draw.text((20, 14), "VARIANT A (Action / Motion Cold Open)", fill=(248, 250, 252), font=font)
    draw.text((20, 238), "VARIANT B (Mystery / Subtext Framing)", fill=(250, 204, 21), font=font)
    for row_y, picks in ((42, var_a), (266, var_b)):
        for c_i, a in enumerate(picks):
            x = 20 + c_i * 322
            p = Path(a.get("thumb_path") or a.get("uri") or "")
            if p.is_file() and p.suffix.lower() in (".jpg", ".jpeg", ".png", ".webp"):
                try:
                    with Image.open(p) as im:
                        canvas.paste(im.convert("RGB").resize((306, 172)), (x, row_y))
                except Exception:
                    draw.rectangle([x, row_y, x + 306, row_y + 172], fill=(35, 42, 60))
            else:
                draw.rectangle([x, row_y, x + 306, row_y + 172], fill=(35, 42, 60))
    sheet_p = out_dir / "hook_ab_sheet.jpg"
    canvas.save(sheet_p, quality=90)

    score_a = sum(0.6 if a.get("kind") == "video" else 0.2 for a in var_a) + sum(float(a.get("motion_energy", 0.0)) for a in var_a)
    score_b = sum(0.45 if a.get("kind") == "video" else 0.25 for a in var_b) + sum(0.2 if a.get("scene_card") else 0.0 for a in var_b)
    winner = "A" if score_a >= score_b else "B"
    rationale = "Variant A maximizes 30s kinetic video hook continuity" if winner == "A" else "Variant B establishes stronger atmospheric subtext"

    if backend in ("openai", "gemini"):
        try:
            res = _call_llm_json(
                backend,
                model,
                'Compare VARIANT A (top) vs VARIANT B (bottom) for a 30s YouTube Hook. Return JSON {"winner":"A|B","rationale":"..."}',
                sheet_p,
            )
            if res and res.get("winner") in ("A", "B"):
                winner = res["winner"]
                rationale = str(res.get("rationale") or rationale)
        except Exception:
            pass

    chosen = var_a if winner == "A" else var_b
    res_obj = {
        "winner": winner,
        "rationale": rationale,
        "sheet_path": str(sheet_p),
        "hook_picks": {str(nodes[i]["id"]): chosen[i]["atom_id"] for i in range(min(len(nodes), len(chosen)))},
    }
    win_p = out_dir / "hook_winner.json"
    win_p.write_text(json.dumps(res_obj, indent=2, ensure_ascii=False), encoding="utf-8")
    return res_obj


def main() -> int:
    ap = argparse.ArgumentParser(description="CineCore 2-Pass Script Polisher & Hook A/B Tournament")
    ap.add_argument("--mode", required=True, choices=["polish-script", "hook-tournament"])
    ap.add_argument("--blueprint", type=Path, required=True)
    ap.add_argument("--vault", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--out-dir", type=Path)
    ap.add_argument("--backend", default="local", choices=["local", "ollama", "gemini", "openai"])
    ap.add_argument("--model", default="")
    args = ap.parse_args()
    args.model = remote_model(args.backend, args.model)

    bp = json.loads(args.blueprint.read_text(encoding="utf-8-sig"))
    if args.mode == "polish-script":
        polished, notes = polish_script(bp, args.backend, args.model)
        out_p = args.out or args.blueprint
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(json.dumps(polished, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"POLISH_SCRIPT OK ({args.backend}) | upgrades={len(notes)} -> {out_p}")
        return 0

    if not args.vault or not args.vault.is_file():
        raise FileNotFoundError("--vault is required for hook-tournament")
    vault = json.loads(args.vault.read_text(encoding="utf-8-sig"))
    out_dir = args.out_dir or (args.blueprint.parent / "hook_tournament")
    res = run_hook_tournament(bp, vault, out_dir, args.backend, args.model)
    print(f"HOOK_TOURNAMENT WINNER={res['winner']} | picks={len(res['hook_picks'])} -> {res['sheet_path']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

from __future__ import annotations

from PIL import Image
from pathlib import Path
from transformers import AutoModel, AutoProcessor
import json
import torch
import torch.nn.functional as F

from .topic_gate import _BTS_TITLE_HINTS, _calibrate_scores

_VIBE_PROBES = [
    ("tense_suspense", "a dark tense thriller scene filled with suspense, anxiety, fear, or danger"),
    ("sad_melancholic", "a sad emotional melancholic scene showing grief, loneliness, tears, or tragedy"),
    ("joyful_warm", "a warm joyful uplifting moment with smiles, friendship, celebration, or hope"),
    ("funny_absurd", "a funny humorous comedic situation with an amusing reaction or absurd contrast"),
    ("epic_dramatic", "an intense dramatic action scene with high stakes, confrontation, or massive scale"),
    ("calm_reflective", "a calm peaceful reflective scene with quiet nature, stillness, or contemplation"),
    ("shock_horror", "a shocking disturbing crime scene, arrest, chaos, or frightening investigation"),
    ("curious_mysterious", "an intriguing mysterious investigation uncovering hidden clues, shadows, or secrets"),
    ("informative_explainer", "factual documentary evidence, map, chart, campus, office, or real-world reportage"),
]


_PERFORMANCE_PROBES = [
    ("no_face", "a landscape, object, or distant scene without a clearly visible face"),
    ("group", "several different faces in a group"),
    ("still", "a close view of a single face with a still, relaxed mouth"),
    ("smile", "a close view of a single face with a slight smile, corners of the mouth raised"),
    ("downcast", "one person with lowered eyes and head bowed slightly"),
    ("brow", "a close view of a face with knitted eyebrows and tightened lips"),
    ("speaking", "a close view of a person speaking with their mouth open"),
]

_COMP_PROBES = [
    ("aerial_drone", "an aerial drone bird-eye wide view from high above buildings, roads, or landscapes"),
    ("wide_establishing", "a wide establishing cinematic shot showing an entire room, street, building, or environment"),
    ("medium_shot", "a medium shot framing one or two people from the waist up interacting in a scene"),
    ("portrait_closeup", "a tight close-up portrait focused sharply on a person's face and facial expression"),
    ("crowd_scene", "a crowded scene with many people gathered together, detained, working, or protesting"),
    ("over_the_shoulder", "an over-the-shoulder perspective or point-of-view looking toward a person or computer screen"),
    ("screen_graphic", "a graphic chart, smartphone screen close-up, map diagram, or news headline overlay"),
    ("minimal_clean", "a clean minimalist frame with strong empty negative space around a clear subject"),
]


_FOOTAGE_PROBES = [
    ("cinematic_film", "a cinematic narrative movie film frame with theatrical lighting and color grading"),
    ("documentary_real", "authentic real-world documentary footage, investigative journalism, or street reality"),
    ("interview_talking", "a person sitting in an interview or speaking directly to a camera microphone"),
    ("news_broadcast", "a television news broadcast segment, studio anchor desk, press conference, or lower-third banner"),
    ("archival_photo", "a still photograph, historical archive photo, aerial photo, or editorial still image"),
    ("behind_the_scenes", "behind the scenes film crew holding cameras, boom mics, clapperboards, or studio lighting gear on set"),
    ("text_heavy_slide", "a text-heavy presentation slide, title card, warning screen, or graphic poster with big text"),
    ("gameplay_or_cgi", "a video game screenshot, 3D CGI animation, or synthetic virtual interface"),
]


_LIGHTING_PROBES = [
    ("dramatic_lowkey", "dramatic low-key lighting with deep shadows and moody chiaroscuro contrast"),
    ("natural_daylight", "natural outdoor daylight or bright even ambient light"),
    ("neon_night", "nighttime scene illuminated by neon signs, screens, or city lights"),
    ("golden_warm", "warm golden indoor tungsten or sunset light"),
    ("overcast_cold", "cold overcast blue-grey lighting or sterile fluorescent room light"),
    ("studio_flat", "bright even studio or newsroom lighting"),
]


def _encode_probe_bank(model, processor, device: str, probes: list[tuple[str, str]]) -> tuple[list[str], torch.Tensor]:
    labels = [p[0] for p in probes]
    prompts = [p[1].lower() for p in probes]
    inp = processor(
        text=prompts,
        padding="max_length",
        max_length=64,
        truncation=True,
        return_tensors="pt",
    ).to(device)
    with torch.no_grad():
        feats = model.get_text_features(**inp)
        if hasattr(feats, "pooler_output"):
            feats = feats.pooler_output
        feats = F.normalize(feats.float(), p=2, dim=-1).cpu()
    return labels, feats


def _infer_intents(vibes: list[str], footage_type: str, motion: float, is_photo: bool) -> list[str]:
    intents: list[str] = []
    top_v = vibes[0] if vibes else ""
    vset = set(vibes)
    if top_v in ("curious_mysterious", "shock_horror") or "curious_mysterious" in vset:
        intents.append("hook_curiosity")
    if top_v in ("epic_dramatic", "tense_suspense") or motion >= 0.08:
        intents.append("dramatic_action")
    if top_v in ("sad_melancholic", "calm_reflective") or (is_photo and top_v != "funny_absurd"):
        intents.append("emotional_breathe")
    if "funny_absurd" in vset:
        intents.append("comedy_punchline")
    if "joyful_warm" in vset:
        intents.append("upbeat_fun")
    if footage_type in ("news_broadcast", "documentary_real", "interview_talking", "archival_photo") or "informative_explainer" in vset:
        intents.append("explainer_story")
    if not intents or "standard_broll" not in intents:
        intents.append("standard_broll")
    return intents[:3]


def run_5d_scene_card_probes(
    model,
    processor,
    device: str,
    emb_matrix: torch.Tensor,
    atoms: list[dict],
    target_indices: list[int],
    phys_by_idx: dict[int, dict],
) -> int:
    """Stamp zero-shot GPU 5D SceneCards (emotion, composition, footage_type, color/lighting, aesthetic) onto clean atoms."""
    if not target_indices or emb_matrix.numel() == 0:
        return 0

    v_lbl, v_mat = _encode_probe_bank(model, processor, device, _VIBE_PROBES)
    c_lbl, c_mat = _encode_probe_bank(model, processor, device, _COMP_PROBES)
    f_lbl, f_mat = _encode_probe_bank(model, processor, device, _FOOTAGE_PROBES)
    l_lbl, l_mat = _encode_probe_bank(model, processor, device, _LIGHTING_PROBES)

    perf_labels, perf_bank = _encode_probe_bank(model, processor, device, _PERFORMANCE_PROBES)
    # Reuse measured frame features and the existing local text bank.
    # A margin is a ranking hint, never a verified character action.
    for idx in target_indices:
        samples = atoms[idx].get("visual_samples") or []
        if len(samples) < 2 or any(len(s["vector"]) != v_mat.shape[1] for s in samples):
            continue
        rows = F.normalize(torch.tensor([s["vector"] for s in samples], dtype=torch.float32), dim=1)
        scores, ids = (rows @ v_mat.T).topk(2, dim=1)
        comp = (rows @ c_mat.T).argmax(dim=1)
        perf, kinds = (rows @ perf_bank.T).topk(2, dim=1)
        atoms[idx]["story_samples"] = [
            dict(at_ms=s["at_ms"], tone=v_lbl[int(ids[k, 0])],
                 expression=perf_labels[int(kinds[k, 0])] if (
                     c_lbl[int(comp[k])] in ("portrait_closeup", "medium_shot")
                     and perf[k, 0] >= 0.10 and perf[k, 0] - perf[k, 1] >= 0.012
                 ) else "uncertain",
                 margin=round(float(scores[k, 0]-scores[k, 1]), 5),
                 composition=c_lbl[int(comp[k])], similarity=round(float(scores[k, 0]), 5))
            for k, s in enumerate(samples)
        ]

    v_scores = _calibrate_scores(emb_matrix @ v_mat.T)
    c_scores = _calibrate_scores(emb_matrix @ c_mat.T)
    f_scores = emb_matrix @ f_mat.T
    l_scores = emb_matrix @ l_mat.T

    updated = 0
    for row_i, atom_idx in enumerate(target_indices):
        a = atoms[atom_idx]
        if not a.get("clean", True):
            continue
        existing = a.get("scene_card")
        if isinstance(existing, dict) and existing.get("vlm_verified_clean") and not existing.get("auto_inferred", True):
            continue

        vs = v_scores[row_i]
        top2_v = torch.topk(vs, k=min(2, len(v_lbl))).indices.tolist()
        vibes = [v_lbl[k] for k in top2_v]

        comp = c_lbl[int(torch.argmax(c_scores[row_i]).item())]
        is_photo = a.get("kind") == "photo"

        f_row = f_scores[row_i].clone()
        if is_photo:
            arch_i = f_lbl.index("archival_photo")
            f_row[arch_i] += 0.015
        else:
            bts_i = f_lbl.index("behind_the_scenes")
            ttl_low = str(a.get("source_title", "")).lower()
            if any(h in ttl_low for h in _BTS_TITLE_HINTS):
                f_row[bts_i] += 0.08
        footage_type = f_lbl[int(torch.argmax(f_row).item())]
        lighting_mood = l_lbl[int(torch.argmax(l_scores[row_i]).item())]

        phys = phys_by_idx.get(atom_idx, {})
        color_mood = phys.get("color_mood", "vibrant_bright")
        aesthetic_score = float(phys.get("aesthetic_score", 6.0))
        motion = float(a.get("motion_energy", 0.0) or 0.0)
        camera_movement = phys.get("camera_movement", "still_photo" if is_photo else "slow_cinematic")
        focal_balance = phys.get("focal_balance", "centered_subject")

        intents = _infer_intents(vibes, footage_type, motion, is_photo)
        title_short = " ".join(str(a.get("source_title", "")).split())[:64]
        lit_act = f"[{footage_type} | {comp} | {color_mood} | {vibes[0]}] {title_short}".strip()

        a["scene_card"] = {
            "literal_action": lit_act,
            "vibes": vibes,
            "camera_movement": camera_movement,
            "color_mood": color_mood,
            "aesthetic_score": aesthetic_score,
            "vlm_verified_clean": False,
            "best_for_intents": intents,
            "composition": comp,
            "footage_type": footage_type,
            "lighting_mood": lighting_mood,
            "focal_balance": focal_balance,
            "auto_inferred": True,
        }
        updated += 1
    return updated


def encode_texts(texts_path: Path, out_path: Path, model_id: str) -> None:
    texts: list[str] = json.loads(texts_path.read_text(encoding="utf-8"))
    if not texts:
        out_path.write_text("[]", encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    out_vecs: list[list[float]] = []
    with torch.no_grad():
        for i in range(0, len(texts), 24):
            batch_clean = [" ".join(str(t).strip().split())[:240].lower() for t in texts[i:i + 24]]
            batch_tpl = [
                t if t.startswith("a photo of ") else f"a photo of {t}"
                for t in batch_clean
            ]
            inp1 = processor(text=batch_clean, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
            inp2 = processor(text=batch_tpl, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
            f1 = model.get_text_features(**inp1)
            f2 = model.get_text_features(**inp2)
            if hasattr(f1, "pooler_output"):
                f1 = f1.pooler_output
            if hasattr(f2, "pooler_output"):
                f2 = f2.pooler_output
            f1 = F.normalize(f1.float(), p=2, dim=-1)
            f2 = F.normalize(f2.float(), p=2, dim=-1)
            feats = F.normalize(0.5 * f1 + 0.5 * f2, p=2, dim=-1).cpu().tolist()
            out_vecs.extend([[round(float(x), 6) for x in v] for v in feats])

    out_path.write_text(json.dumps(out_vecs), encoding="utf-8")


def encode_images(paths_json: Path, out_path: Path, model_id: str) -> None:
    paths: list[str] = json.loads(paths_json.read_text(encoding="utf-8"))
    if not paths:
        out_path.write_text("[]", encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    pils = [Image.open(p).convert("RGB") for p in paths]
    out_vecs: list[list[float]] = []
    with torch.no_grad():
        for i in range(0, len(pils), 16):
            batch = pils[i:i + 16]
            inputs = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            feats = F.normalize(feats.float(), p=2, dim=-1).cpu().tolist()
            out_vecs.extend([[round(float(x), 6) for x in v] for v in feats])

    out_path.write_text(json.dumps(out_vecs), encoding="utf-8")

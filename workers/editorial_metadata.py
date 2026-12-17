"""Read the same chosen take and cue in the offline planning workers."""
import math
import re


def chosen_similarity(row):
    chosen = row.get("chosen_atom_id")
    if not chosen:
        return None
    take = next((p for p in row.get("top_candidates") or [] if p.get("atom_id") == chosen), None)
    if take is None:
        return None
    window = take.get("window") or {}
    if window and int(window["offset_ms"]) != int(row.get("best_in_offset_ms", 0)):
        return None
    score = take.get("visual_similarity")
    if score is None:
        match = re.search(r"(?:^|\|)\s*SigLIP=(-?\d+(?:\.\d+)?)", take.get("reason") or "")
        if not match:
            return None
        score = float(match[1])
    return score if isinstance(score, (int, float)) and math.isfinite(score) else None


def visual_request(node):
    direction = node.get("direction") or {}
    subjects = list(direction.get("must_show") or [])
    event = (direction.get("sync") or {}).get("event")
    if event:
        subjects.append(event)
    cue = (node.get("visual_cue") or "").strip()
    narration = (node.get("narration") or "").strip()
    if subjects:
        if cue and cue != narration:
            subjects.append(cue)
        return ", ".join(subjects)
    if node.get("visual_strategy") in ("metaphor", "ironic_contrast") and node.get("visual_subtext"):
        return node["visual_subtext"].strip()
    return cue or narration


def auto_search_needed(row, floor):
    node = row["node"]
    if node.get("channel", "").lower() == "gfx" or node.get("pinned_atom_id") or node.get("is_breather"):
        return False
    if not row.get("chosen_atom_id") or row.get("needs_refill"):
        return True
    direction = node.get("direction") or {}
    if direction.get("must_show") or direction.get("sync") or node.get("tier") == "quote":
        return False
    score = chosen_similarity(row)
    return score is None or score < floor

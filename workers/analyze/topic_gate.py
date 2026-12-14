from __future__ import annotations

import torch
import torch.nn.functional as F


_BTS_TITLE_HINTS = (
    "making film", "making of", "behind the scenes", "bts",
    "hậu trường", "花絮", "拍摄现场", "メイキング", "메이킹", "detrás de cámaras", "tournage",
)


def _calibrate_scores(mat: torch.Tensor) -> torch.Tensor:
    """Mean-centered Z-score calibration across batch so emotions/compositions don't collapse onto 1-2 dominant prompts."""
    if mat.ndim != 2 or mat.shape[0] < 6:
        return mat
    col_mean = mat.mean(dim=0, keepdim=True)
    col_std = mat.std(dim=0, keepdim=True).clamp(min=0.012)
    z = (mat - col_mean) / col_std
    return 0.70 * z + 0.30 * (mat * 12.0)


def apply_semantic_topic_gate(
    model,
    processor,
    device: str,
    emb_matrix: torch.Tensor,
    atoms: list[dict],
    target_indices: list[int],
    topic: str,
    threshold: float = 0.068,
) -> int:
    """Filter off-topic auto-hunted web photos immediately at ingest using GPU SigLIP2 topic alignment."""
    topic_clean = (topic or "").strip()
    if not topic_clean or not target_indices or emb_matrix.numel() == 0:
        return 0
    topic_words = {
        "".join(ch for ch in w.lower() if ch.isalnum())
        for w in topic_clean.split()
    }
    topic_words = {w for w in topic_words if len(w) >= 3}

    topic_low = topic_clean.lower()
    t_prompts = [
        topic_low,
        f"a photo of {topic_low}",
        f"real documentary or cinematic scene about {topic_low}",
    ]
    ti = processor(text=t_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
    with torch.no_grad():
        tf = model.get_text_features(**ti)
        if hasattr(tf, "pooler_output"):
            tf = tf.pooler_output
        tf = F.normalize(tf.float(), p=2, dim=-1).cpu()

    sims = (emb_matrix @ tf.T).max(dim=1).values
    blocked = 0
    web_tags = {"wikimedia", "openverse", "web", "news", "duckduckgo", "ddg", "cc", "wikipedia"}
    for row_i, atom_idx in enumerate(target_indices):
        a = atoms[atom_idx]
        if a.get("kind") != "photo":
            continue
        tags_low = {str(t).lower() for t in (a.get("tags") or [])}
        if not (tags_low & web_tags):
            continue
        title_words = {
            "".join(ch for ch in w.lower() if ch.isalnum())
            for w in str(a.get("source_title", "")).split()
        }
        has_title_overlap = bool(topic_words & title_words)
        tsim = float(sims[row_i].item())
        if tsim < threshold and not has_title_overlap:
            a["clean"] = False
            tags = list(a.get("tags") or [])
            if "off_topic_gate" not in tags:
                tags.append("off_topic_gate")
            a["tags"] = tags
            blocked += 1
    if blocked:
        print(f"SigLIP2 Topic Gate blocked {blocked} off-topic web photo(s) for topic='{topic_clean}'.", flush=True)
    return blocked

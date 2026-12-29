"""Run a bounded audio self-review loop.

The loop is intentionally deterministic. It renders the current editorial
plan, measures the master and backing bed, applies only safe gain-policy
changes, then renders again. It never invents missing recordings or silently
approves an unresolved source.
"""
from __future__ import annotations

import argparse
import copy
import json
import shutil
import tempfile
from pathlib import Path

MODE_LIMITS = {"low": 1, "medium": 3, "high": 6}

def _candidate_rank(critic: dict) -> tuple[bool, float]:
    return bool(critic.get("pass")), float(critic.get("score", -1))

try:
    from .production_mix import mix
    from .sound_critic import critique
except ImportError:
    from production_mix import mix
    from sound_critic import critique


def _patch_plan(plan: dict, issues: list[str]) -> tuple[dict, list[str]]:
    """Apply bounded changes with measurable upside, once per direction."""
    updated = copy.deepcopy(plan)
    policy = updated.setdefault("mix_policy", {})
    changes: list[str] = []
    if "scene dialogue is not foregrounded in every measured scene window" in issues:
        old = float(policy.get("scene_dialogue_gain_db", 3))
        new = min(8.0, old + 2.0)
        if new > old:
            policy["scene_dialogue_gain_db"] = new
            policy["scene_voice_duck_db"] = min(20.0, float(policy.get("scene_voice_duck_db", 14)) + 2.0)
            changes.append(f"scene_dialogue_gain_db:{old:g}->{new:g}")
    if "bed has little macro-dynamic contrast" in issues:
        old = float(policy.get("music_duck_db", 4))
        new = min(12.0, old + 2.0)
        if new > old:
            policy["music_duck_db"] = new
            changes.append(f"music_duck_db:{old:g}->{new:g}")
    if "voice is masked by the backing bed in a measured speech window" in issues:
        old = float(policy.get("music_duck_db", 4))
        new = min(18.0, old + 2.0)
        if new > old:
            policy["music_duck_db"] = new
            changes.append(f"speech_mask_music_duck_db:{old:g}->{new:g}")
    return updated, changes


def run(plan_path: Path, out: Path, max_iterations: int | None = None, min_score: float = 96.0,
        mode: str = "medium") -> dict:
    mode = str(mode).strip().lower()
    if mode not in MODE_LIMITS:
        raise ValueError("mode must be low, medium or high")
    ceiling = MODE_LIMITS[mode]
    max_iterations = ceiling if max_iterations is None else max_iterations
    if not 1 <= max_iterations <= ceiling:
        raise ValueError(f"max_iterations must be between 1 and {ceiling} for {mode}")
    if min_score < 0 or min_score > 100:
        raise ValueError("min_score must be between 0 and 100")
    plan_path = plan_path.resolve(strict=True)
    data = json.loads(plan_path.read_text("utf-8-sig"))
    if data.get("schema") != 1:
        raise ValueError("expected editorial plan schema 1")
    gate = data.get("creative_gate")
    if isinstance(gate, dict) and gate.get("reference_audio"):
        reference = Path(gate["reference_audio"])
        if not reference.is_absolute():
            gate["reference_audio"] = str((plan_path.parent / reference).resolve())
    unresolved_assets = list(data.get("required_assets") or [])
    plan_review = str(data.get("review", {}).get("status", "READY_FOR_RENDER")).upper()
    out = out.resolve()
    if out.suffix.lower() != ".wav" or out == plan_path:
        raise ValueError("out must be a separate WAV")
    out.parent.mkdir(parents=True, exist_ok=True)
    history: list[dict] = []
    final_mix = None
    final_critic = None
    final_bed = None
    best = None
    with tempfile.TemporaryDirectory(dir=out.parent) as folder_name:
        folder = Path(folder_name)
        for index in range(1, max_iterations + 1):
            wav = folder / f"iteration-{index}.wav"
            report = mix(data, wav, plan_path.parent)
            bed = wav.with_name(wav.stem + ".bed.wav")
            measured = dict(data)
            measured["scene_windows"] = report.get("scene_windows", [])
            # Carry measured speech headroom into the critic. Dropping this
            # report here would make the protection metric decorative.
            measured["speech_windows"] = report.get("speech_windows", [])
            measured["bed_output"] = str(bed) if bed.is_file() else None
            measured["integrated_lufs"] = report.get("integrated_lufs")
            critic = critique(wav, measured, False, bed if bed.is_file() else None)
            if unresolved_assets or plan_review in {"REVIEW", "BLOCK"}:
                critic = copy.deepcopy(critic)
                critic["issues"] = list(critic.get("issues", []))
                critic["issues"].append("editorial plan has unresolved required assets")
                critic["checks"] = dict(critic.get("checks", {}), required_assets=False)
                critic["pass"] = False
            history.append({"iteration": index, "score": critic["score"],
                            "pass": critic["pass"], "issues": critic["issues"],
                            "changes": []})
            # A passing mix outranks a louder but failing mix. Only compare
            # scores after all hard critic gates have passed.
            rank = _candidate_rank(critic)
            best_rank = None if best is None else _candidate_rank(best["critic"])
            if best is None or rank > best_rank:
                best = {"mix": report, "critic": critic, "bed": bed if bed.is_file() else None,
                        "wav": wav, "plan": copy.deepcopy(data)}
            if critic["pass"] and critic["score"] >= min_score:
                history[-1]["accepted"] = True
                break
            next_data, changes = _patch_plan(data, critic["issues"])
            history[-1]["changes"] = changes
            if not changes:
                break
            data = next_data
        if best is None:
            raise RuntimeError("quality loop produced no render")
        final_mix, final_critic, final_bed, data = best["mix"], best["critic"], best["bed"], best["plan"]
        shutil.copyfile(best["wav"], out)
        if final_bed and final_bed.is_file():
            shutil.copyfile(final_bed, out.with_name(out.stem + ".bed.wav"))
    final_mix = dict(final_mix)
    final_mix["output"] = str(out)
    final_mix["bed_output"] = str(out.with_name(out.stem + ".bed.wav")) if final_bed else None
    result = {"schema": 1, "status": "PASS" if final_critic["pass"] and final_critic["score"] >= min_score else "REVIEW",
              "mode": mode, "iteration_ceiling": ceiling, "iterations": len(history), "min_score": min_score, "history": history,
              "final_mix": final_mix, "final_critic": final_critic,
              "output": str(out), "bed_output": str(out.with_name(out.stem + ".bed.wav")) if final_bed else None,
              "final_plan": data}
    report_path = out.with_name(out.stem + ".quality-loop.json")
    report_path.write_text(json.dumps(result, indent=2, ensure_ascii=False, allow_nan=False), encoding="utf-8")
    return result


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--plan", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--max-iterations", type=int)
    ap.add_argument("--min-score", type=float, default=96.0)
    ap.add_argument("--mode", choices=tuple(MODE_LIMITS), default="medium")
    args = ap.parse_args()
    result = run(args.plan, args.out, args.max_iterations, args.min_score, args.mode)
    print(json.dumps(result, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()

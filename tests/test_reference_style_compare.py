import pytest

from workers.reference_style_compare import compare_dna, extract_audio_dna


def dna(**overrides):
    value = {
        "cuts_per_min": 40,
        "hook_avg_shot_ms": 1200,
        "body_avg_shot_ms": 1800,
        "climax_avg_shot_ms": 900,
        "avg_luma": 0.45,
        "avg_saturation": 0.30,
        "warmth_score": 0.10,
        "silence_ratio": 0.12,
        "visual_repetition_ratio": 0.05,
        "shot_size_ratios": {"ws": 0.20, "ms": 0.30, "cu": 0.50},
    }
    value.update(overrides)
    return value


def test_identical_dna_passes_without_recommendations():
    result = compare_dna(dna(), dna(), mode="medium")
    assert result["status"] == "PASS"
    assert result["score"] == 100.0
    assert result["recommendations"] == []


def test_large_drift_returns_prioritized_review():
    candidate = dna(cuts_per_min=20, hook_avg_shot_ms=1900, warmth_score=0.30,
                    shot_size_ratios={"ws": 0.50, "ms": 0.30, "cu": 0.20})
    result = compare_dna(dna(), candidate, mode="high")
    assert result["status"] == "REVIEW"
    assert result["recommendations"]
    assert result["recommendations"][0]["priority"] in {"high", "medium"}
    assert result["iteration_ceiling"] == 6


def test_picture_lock_blocks_sound_iteration_that_weakens_picture_grammar():
    candidate = dna(cuts_per_min=30, climax_avg_shot_ms=250,
                    shot_size_ratios={"ws": 0.45, "ms": 0.35, "cu": 0.20})
    result = compare_dna(dna(), candidate, mode="high", picture_lock=True)
    assert result["status"] == "BLOCK"
    assert result["picture_lock"]["status"] == "BLOCK"
    assert any(item["metric"] == "picture_lock" for item in result["recommendations"])


def test_picture_lock_is_opt_in_for_independent_picture_recuts():
    candidate = dna(cuts_per_min=30, climax_avg_shot_ms=250,
                    shot_size_ratios={"ws": 0.45, "ms": 0.35, "cu": 0.20})
    result = compare_dna(dna(), candidate, mode="high")
    assert result["status"] == "REVIEW"
    assert result["picture_lock"]["status"] == "OFF"


def test_invalid_mode_is_rejected():
    with pytest.raises(ValueError):
        compare_dna(dna(), dna(), mode="ultra")


def test_any_actionable_recommendation_keeps_gate_in_review():
    candidate = dna(warmth_score=0.19)
    result = compare_dna(dna(), candidate, mode="low")
    assert result["recommendations"]
    assert result["status"] == "REVIEW"


def test_repeated_visual_motifs_are_actionable_drift():
    result = compare_dna(dna(), dna(visual_repetition_ratio=0.25), mode="medium")
    assert result["status"] == "REVIEW"
    assert any(r["metric"] == "visual_repetition_ratio" for r in result["recommendations"])


def test_audio_drift_is_a_release_gate():
    ref = dna(audio={"has_audio": True, "integrated_lufs": -16.0,
                     "true_peak_dbtp": -1.5, "lra_lu": 4.0, "duration_s": 60.0})
    candidate = dna(audio={"has_audio": True, "integrated_lufs": -12.0,
                           "true_peak_dbtp": 0.0, "lra_lu": 10.0, "duration_s": 60.0})
    result = compare_dna(ref, candidate, mode="medium")
    assert result["status"] == "REVIEW"
    metrics = {item["metric"] for item in result["recommendations"]}
    assert "audio.integrated_lufs" in metrics
    assert "audio.true_peak_dbtp" in metrics


def test_audio_dna_reads_release_metrics_from_a_local_clip(tmp_path):
    clip = tmp_path / "tone.mp4"
    import subprocess

    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-y",
        "-f", "lavfi", "-i", "color=c=black:s=160x90:r=24:d=1",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
        "-shortest", "-c:v", "libx264", "-c:a", "aac", str(clip),
    ], check=True)
    dna = extract_audio_dna(clip)
    assert dna["has_audio"] and dna["channels"] == 1
    assert dna["sample_rate"] > 0 and dna["duration_s"] > 0
    assert dna["integrated_lufs"] < 0


def test_local_drop_crosses_minute_boundary_and_eof(tmp_path):
    import subprocess
    from workers.style_dna import extract_style_dna
    from workers.reference_style_compare import run

    clip = tmp_path / "broken.mp4"
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=d=55:r=5:s=160x90", "-f", "lavfi", "-i", "sine=frequency=440:duration=55",
        "-vf", "tpad=stop_mode=clone:stop_duration=12", "-c:v", "libx264", "-c:a", "aac", str(clip)
    ], check=True)
    candidate = extract_style_dna(clip)
    windows = candidate["minute_windows"]
    assert len(windows) == 2 and windows[-1]["end_ms"] == 67000
    assert windows[0]["frozen_ms"] >= 5000 and windows[1]["frozen_ms"] == 7000
    assert sum(w["silent_ms"] for w in windows) == 12000
    ref = {**candidate, "silence_intervals_ms": [], "freeze_intervals_ms": []}
    for mode in ("low", "medium", "high"):
        result = compare_dna(ref, candidate, mode)
        assert result["status"] == "REVIEW" and result["score"] == 100.0
        assert result["minutes_to_review"] == [1, 2]
        assert result["next"]["start_ms"] == 55000 and result["next"]["end_ms"] == 67000
    other = tmp_path / "source.mp4"
    other.write_bytes(clip.read_bytes())
    with pytest.raises(ValueError, match="output"):
        run(other, clip, clip)
    assert other.read_bytes() == clip.read_bytes()


def test_local_loop_or_quiet_mix_cannot_hide_in_global_average():
    base = dict(start_ms=0, end_ms=60000, visual_samples=8, cuts=20,
                visual_repetition_ratio=0.0, median_short_term_lufs=-18)
    base["frame_hashes"] = ["c0ffeeabcafe0123"] * 8
    ref = dna(minute_windows=[base])
    assert compare_dna(ref, ref)["status"] == "PASS"
    repeated = dict(base, start_ms=60000, end_ms=120000, median_short_term_lufs=-31)
    result = compare_dna(ref, dna(minute_windows=[base, repeated]))
    assert result["minutes_to_review"] == [2]
    assert {r["metric"] for r in result["recommendations"]} == {"minute.loop", "minute.level"}

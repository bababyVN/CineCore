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

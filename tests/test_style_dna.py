import subprocess

from workers.style_dna import extract_style_dna


def test_style_dna_counts_scene_events_instead_of_frames(tmp_path):
    clip = tmp_path / "two-scenes.mp4"
    subprocess.run(
        [
            "ffmpeg", "-v", "error", "-y",
            "-f", "lavfi", "-i", "color=c=black:s=160x90:r=24:d=1",
            "-f", "lavfi", "-i", "color=c=white:s=160x90:r=24:d=1",
            "-filter_complex", "[0:v][1:v]concat=n=2:v=1:a=0,format=yuv420p",
            str(clip),
        ],
        check=True,
    )
    dna = extract_style_dna(clip)
    assert dna["detected_cuts_ms"] == [1000]
    assert dna["cuts_per_min"] == 30
    assert not dna["has_audio"] and dna["recommended_bgm_volume"] == 0
    assert dna["shot_p10_p50_p90_ms"] == [1000, 1000, 1000]

from pathlib import Path
import json, subprocess, sys
import pytest

ROOT = Path(__file__).resolve().parents[1]


def test_layer_plan_keeps_portable_paths_and_counts_dialogue(tmp_path):
    from workers.quality_loop import run
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                    "sine=d=2", tmp_path / "talk.wav"], check=True)
    plan = tmp_path / "plan.json"
    cues = [{"role": "scene_dialogue", "path": "talk.wav"},
            {"role": "room_tone", "path": "talk.wav", "gain_db": -24}]
    plan.write_text(json.dumps({"schema": 1, "duration_s": 2, "layers": cues}))
    result = run(plan, tmp_path / "mix.wav", mode="low")
    assert result["final_plan"]["layers"] == cues
    assert result["final_critic"]["scene_windows_foreground"] == 1
    assert result["final_critic"]["scene_dialogue_cues"] == 1
    assert result["final_critic"]["checks"]["stems"]


def test_quality_loop_policy_patch_is_bounded():
    import sys
    sys.path.insert(0, str(ROOT / "workers"))
    import quality_loop
    plan = {"schema": 1, "mix_policy": {"scene_dialogue_gain_db": 8, "scene_voice_duck_db": 20,
                                           "music_duck_db": 12}}
    updated, changes = quality_loop._patch_plan(
        plan, ["scene dialogue is not foregrounded in every measured scene window",
               "bed has little macro-dynamic contrast"])
    assert changes == [] and updated == plan
    updated, changes = quality_loop._patch_plan(
        {"schema": 1, "mix_policy": {"music_duck_db": 4}},
        ["voice is masked by the backing bed in a measured speech window"])
    assert updated["mix_policy"]["music_duck_db"] == 6
    assert changes == ["speech_mask_music_duck_db:4->6"]


def test_quality_loop_resource_modes_have_explicit_iteration_ceilings():
    import sys
    sys.path.insert(0, str(ROOT / "workers"))
    import quality_loop
    assert quality_loop.MODE_LIMITS == {"low": 1, "medium": 3, "high": 6}
    with pytest.raises(ValueError, match="between 1 and 1"):
        quality_loop.run(Path("missing-plan.json"), Path("out.wav"), 2, mode="low")


def test_quality_loop_rank_prefers_pass_over_higher_failing_score():
    import sys
    sys.path.insert(0, str(ROOT / "workers"))
    import quality_loop
    assert quality_loop._candidate_rank({"pass": True, "score": 96}) > quality_loop._candidate_rank({"pass": False, "score": 99.9})


def test_quality_loop_keeps_unresolved_editorial_assets_in_review(tmp_path):
    import sys
    sys.path.insert(0, str(ROOT / "workers"))
    import quality_loop
    voice = tmp_path / "voice.wav"
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                    "sine=frequency=220:sample_rate=48000", "-t", "2", str(voice)], check=True)
    plan = tmp_path / "plan.json"
    plan.write_text(json.dumps({"schema": 1, "duration_s": 2, "stems": {
        "voice": [{"path": str(voice), "role": "voice", "start_s": 0, "end_s": 2}],
        "music": [{"path": str(voice), "role": "music", "start_s": 0, "end_s": 2}]},
        "required_assets": [{"role": "sfx", "reason": "missing"}],
        "review": {"status": "REVIEW"}, "silence_windows": []}), encoding="utf-8")
    result = quality_loop.run(plan, tmp_path / "master.wav", mode="low", min_score=0)
    assert result["status"] == "REVIEW"
    assert not result["final_critic"]["checks"]["required_assets"]


def test_quality_loop_renders_and_records_history(tmp_path):
    voice, music = tmp_path / "voice.wav", tmp_path / "music.wav"
    for path, freq in ((voice, 220), (music, 330)):
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        f"sine=frequency={freq}:sample_rate=48000", "-t", "2", str(path)], check=True)
    plan = tmp_path / "plan.json"
    plan.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
        "voice": str(voice), "music": [str(music)], "ambience": [str(music)]},
        "beats": [{"start_s": 0, "end_s": 2, "text": "A quiet beginning", "mood": "curious"}]}))
    editorial = tmp_path / "editorial.json"
    subprocess.run([sys.executable, str(ROOT / "workers" / "sound_editorial.py"),
                    "--input", str(plan), "--out", str(editorial)], check=True)
    out = tmp_path / "master.wav"
    subprocess.run([sys.executable, str(ROOT / "workers" / "quality_loop.py"),
                    "--plan", str(editorial), "--out", str(out), "--min-score", "90"], check=True)
    report = json.loads((tmp_path / "master.quality-loop.json").read_text())
    assert out.is_file() and report["iterations"] == 1
    assert report["status"] == "PASS" and report["history"][0]["score"] >= 90
    assert report["final_critic"]["checks"]["speech_headroom"]
    assert report["final_critic"]["speech_windows_measured"] > 0
    assert report["final_critic"]["min_speech_headroom_db"] >= 3

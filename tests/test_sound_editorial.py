from pathlib import Path
import json, subprocess, sys, tempfile

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "workers" / "sound_editorial.py"

def test_sound_editorial():
    with tempfile.TemporaryDirectory() as d:
        p = Path(d)
        voice, music, room, sfx = [p / x for x in ("voice.wav", "music.wav", "room.wav", "hit.wav")]
        for out, freq in ((voice, 220), (music, 330), (room, 90), (sfx, 880)):
            subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                            f"sine=frequency={freq}:sample_rate=48000", "-t", "2", str(out)], check=True)
        source = p / "source.json"
        source.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
            "voice": str(voice), "music": [str(music)], "ambience": [str(room)], "sfx": {"impact": str(sfx)}},
            "beats": [{"start_s": 0, "end_s": 1, "text": "We begin", "mood": "tense"},
                      {"start_s": 1, "end_s": 2, "text": "But the truth arrives", "mood": "tense",
                      "tags": ["reveal", "action"], "event_s": 1.4, "sfx": "impact",
                       "source_audio": str(voice), "keep_source_audio": True, "source_in_s": 0.2}]}))
        out = p / "plan.json"
        subprocess.run([sys.executable, str(WORKER), "--input", str(source), "--out", str(out)], check=True)
        x = json.loads(out.read_text())
        assert x["review"]["status"] == "READY_FOR_RENDER"
        assert x["silence_windows"] and x["stems"]["sfx"]
        assert x["stems"]["diegetic"][0]["source_in_s"] == 0.2
        assert x["stems"]["music"][0]["pre_lap_s"] == 0
        # Music keeps one continuous source clock across beats. A cue change
        # changes gain and phrase, not the first sample of the same file.
        assert len(x["stems"]["music"]) == 1 and x["stems"]["music"][0]["end_s"] == 2
        texture_source = p / "texture.json"
        texture_source.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
            "voice": str(voice), "music": [str(music)], "ambience": [str(room)]},
            "beats": [{"start_s": 0, "end_s": 1, "text": "Observed engine texture",
                       "source_audio_candidate": str(voice), "source_texture": True,
                       "source_in_s": 0.1, "source_audio_gain_db": -18},
                      {"start_s": 1, "end_s": 2, "text": "No texture here"}]}))
        subprocess.run([sys.executable, str(WORKER), "--input", str(texture_source), "--out", str(out)], check=True)
        texture_plan = json.loads(out.read_text())
        assert texture_plan["stems"]["diegetic"][0]["source_audio_selection"] == "explicit_texture"
        assert texture_plan["stems"]["diegetic"][0]["gain_db"] == -18
        rendered = p / "master.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "production_mix.py"), "--plan", str(out), "--out", str(rendered)], check=True)
        report = json.loads(rendered.with_suffix(".json").read_text())
        assert report["pass"] and report["duration_s"] == 2.0
        # A bridged candidate becomes scene dialogue only after explicit
        # approval. The editorial planner must carry it without a rename.
        source.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
            "voice": str(voice), "music": [str(music)], "ambience": [str(room)]},
            "beats": [{"start_s": 0, "end_s": 2, "text": "Observed line",
                       "source_audio_candidate": str(voice), "keep_source_audio": True,
                       "diegetic_dialogue": True, "source_in_s": 0}]}))
        subprocess.run([sys.executable, str(WORKER), "--input", str(source), "--out", str(out)], check=True)
        bridged = json.loads(out.read_text())
        assert bridged["stems"]["scene_dialogue"][0]["path"] == str(voice)
        zero_mix = p / "zero.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "production_mix.py"), "--plan", str(out), "--out", str(zero_mix)], check=True)
        assert json.loads(zero_mix.with_suffix(".json").read_text())["source_offsets_s"] == [0.0]
        song_only = p / "song-only.json"
        song_only.write_text(json.dumps({"schema": 1, "duration_s": 2, "assets": {
            "music": [str(music)], "ambience": [str(room)]},
            "beats": [{"start_s": 0, "end_s": 1, "text": "Opening phrase", "mood": "warm", "dialogue": False},
                      {"start_s": 1, "end_s": 2, "text": "Closing phrase", "mood": "reflective", "dialogue": False}]}))
        song_plan = p / "song-only-plan.json"
        subprocess.run([sys.executable, str(WORKER), "--input", str(song_only), "--out", str(song_plan)], check=True)
        song = json.loads(song_plan.read_text())
        assert song["stems"]["voice"] == [] and song["review"]["status"] == "READY_FOR_RENDER"
        song_mix = p / "song-only.wav"
        subprocess.run([sys.executable, str(ROOT / "workers" / "production_mix.py"), "--plan", str(song_plan), "--out", str(song_mix)], check=True)
        assert json.loads(song_mix.with_suffix(".json").read_text())["pass"]
    print("PASS editorial sound planner layers, reveal silence and action SFX")

if __name__ == "__main__":
    test_sound_editorial()

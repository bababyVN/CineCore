"""CPU-only acceptance tests; no model downloads, keys or third-party video."""
import json
import subprocess
import unicodedata

import numpy as np
import pytest
from audio_fixture import audio_fixture
from PIL import Image

from workers import face_verify, media_extractor, music_index, video_read
from workers import source_hunter as hunter
from workers.source_windows import section, transcript_window
from workers.watch_critic import review_windows
from workers.web_extract import extract


def test_query_keeps_entities_and_accents():
    cue = unicodedata.normalize("NFD", "Đỗ Mỹ Linh phỏng vấn tại Hà Nội 2024")
    result = hunter._build_clean_query("Đỗ Mỹ Linh", cue, "", False)
    assert result == "Đỗ Mỹ Linh phỏng vấn tại Hà Nội 2024"
    custom = [{"q":"early portrait", "kind":"photo_celeb","era":"then"},
              {"q":"recent portrait", "kind":"photo_celeb","era":"now"},
              {"q":"red carpet interview", "kind":"video_interview"}]
    assert hunter._build_clean_query("", "", "", True, custom, "now") == "recent portrait"
    assert hunter._build_clean_query("", "", "", False, custom) == "red carpet interview"
    assert hunter._build_clean_query("X", "", "", False, ["Đà Nẵng"]) == "Đà Nẵng"


def test_media_extractor_reuses_local_evidence_and_keeps_sidecar_labels(tmp_path, monkeypatch):
    root = tmp_path / "media"
    root.mkdir()
    video = root / "scene.mp4"
    audio = root / "theme.wav"
    photo = root / "map.png"
    video.write_bytes(b"video-bytes")
    audio.write_bytes(b"audio-bytes")
    Image.new("RGB", (1280, 720), "black").save(photo)
    (root / "scene.media.json").write_text('{"role":"establishing","license":"owned"}', encoding="utf-8")
    monkeypatch.setattr(media_extractor, "_probe", lambda path, ffprobe="ffprobe": {
        "duration_ms": 1200, "bit_rate": 1000, "streams": [{"codec_type": "video"}]
    })
    out = root / ".cinecore" / "media_index.json"
    first = media_extractor.extract(root, out)
    assert len(first["assets"]) == 3
    scene = next(item for item in first["assets"] if item["path"] == "scene.mp4")
    assert scene["kind"] == "video" and scene["role"] == "establishing"
    assert next(item for item in first["assets"] if item["path"] == "map.png")["probe"]["width"] == 1280
    assert first["inventory"]["counts"] == {"video": 1, "image": 1, "audio": 1}
    assert first["inventory"]["video_seconds"] == 1.2
    assert first["inventory"]["video_ratio_by_asset_count"] == 0.5
    second = media_extractor.extract(root, out)
    assert second["reused"] == 3
    assert all("sha256" in item for item in second["assets"])


def test_media_extractor_rejects_sidecar_integrity_overrides(tmp_path):
    root = tmp_path / "media"
    root.mkdir()
    photo = root / "map.png"
    Image.new("RGB", (1280, 720), "black").save(photo)
    photo.with_suffix(".media.json").write_text('{"sha256":"fake"}', encoding="utf-8")
    result = media_extractor.extract(root, root / "index.json")
    assert not result["assets"]
    assert "canonical fields" in result["errors"][0]["reason"]


@pytest.mark.parametrize("ext,raw", [
    ("json3", json.dumps({"events":[{"tStartMs":805000, "segs":[{"utf8":"Hà Nội"}]}]})),
    ("vtt", "WEBVTT\n\n00:13:25.000 --> 00:13:29.000\n<b>Hà Nội</b>"),
])
def test_subtitles_before_stream(ext, raw):
    meta = {"subtitles":{"vi":[{"ext":ext,"data":raw}]}, "chapters":[{"start_time":10,"title":"Hà Nội"}]}
    window = transcript_window(meta, "Hà Nội", 1800)
    assert window == (790,820,"subtitles")
    assert section(1800, 819, 12, window) == (808, 12)
    del meta["subtitles"]
    assert transcript_window(meta, "Hà Nội", 1800) == (0,30,"chapters")
    assert transcript_window(meta, "Osaka", 1800) is None


def test_article_caption_and_no_navigation():
    article = extract("""<nav><img src="ad.jpg"></nav><article><p>Chuyến tàu</p>
                <figure><img src="/pier.jpg"/><figcaption>Ga tàu</figcaption></figure></article>""",
                      "https://example.org/news")
    assert len(article["images"]) == 1
    image = article["images"][0]
    assert image["hd_url"] == "https://example.org/pier.jpg"
    assert image["context_text"] == "Ga tàu Chuyến tàu"
    assert "Chuyến tàu" in article["markdown"]


def test_reference_vectors_and_era(monkeypatch, tmp_path):
    for era in ("then","now"):
        path = tmp_path/"đỗ_mỹ_linh"/era
        path.mkdir(parents=True)
        (path/"ref.png").touch()
    monkeypatch.setenv("CINECORE_REFERENCE_FACES", str(tmp_path))
    monkeypatch.setattr(face_verify, "embeddings",
                        lambda p: [[1,0,0]] if p.parent.name=="then" else [[0,1,0]] if p.parent.name=="now" else [[0,0,1]])
    assert face_verify.verify(tmp_path/"đỗ_mỹ_linh"/"then"/"ref.png","Đỗ Mỹ Linh","then")
    assert not face_verify.verify(tmp_path/"đỗ_mỹ_linh"/"now"/"ref.png","Đỗ Mỹ Linh","then")
    assert not face_verify.verify(tmp_path/"unrelated.jpg","Đỗ Mỹ Linh","then")
    assert not face_verify.verify(tmp_path/"unrelated.jpg","../","then")
    assert face_verify.similarity([], [[1,0]]) == -1.


def test_bad_and_low_similarity_return_empty(tmp_path, monkeypatch):
    p = tmp_path/"photo.png"
    Image.new("RGB",(640,480)).save(p)
    assert not hunter.quality_gate(p, {})
    Image.new("RGB",(1280,720)).save(p)
    assert hunter.quality_gate(p, {})
    assert not hunter.quality_gate(p, {"hd_url":"https://shutterstock.com/sample.jpg"})
    mock = object.__new__(hunter.SigLIPPreFilter)
    mock.score_pil_images = lambda *args: [.084]
    monkeypatch.setattr(hunter, "_download_file", lambda url, dest, **kwargs: dest.write_bytes(p.read_bytes()))
    candidates = [{"hd_url": "a", "thumb_url": "b", "title": "sample"}]
    assert mock.rank_candidates("cue",candidates,[]) == []
    mock.score_pil_images = lambda *args: [.125]
    assert mock.rank_candidates("cue",candidates,[])[0][0] == .125


def test_music_index_and_cache(tmp_path):
    folder = audio_fixture(tmp_path)
    out = folder / "music_vault.json"
    first = music_index.index(folder, out)
    assert first["tracks"] == 5 and not first["errors"]
    assert music_index.index(folder, out)["reused"] == 5
    picked = music_index.select(out,"tribute",12000)
    assert picked[0]["offset_ms"] == 0
    assert music_index.select(out,"other") == []
    for i, track in enumerate(json.loads(out.read_text(encoding="utf-8"))["tracks"]):
        assert track["phrases_ms"][0] == 0 and track["drop_ms"] == 10000+i*1000
        assert track["hard_stops"] == [{"start_ms": 9000+i*1000, "end_ms": 10000+i*1000}]
        assert track["energy_phases"][-1]["end_ms"] == 20000
        assert track["rolls"]
    with pytest.raises(ValueError):
        music_index.structure(np.zeros(16000))


def test_target_budget_and_order():
    nodes = [{"node": {"id": i, "start_ms": i*10000, "end_ms": i*10000+2000},
              "chosen_atom_id": "a", "top_candidates": [{"atom_id": "a", "reason": "SigLIP=0.091"}]} for i in range(12)]
    windows = review_windows({"nodes":nodes,"music_structure":{"drop_ms":75000}},120000)
    assert len(windows) == 5 and windows[0] == (0,30000,"hook")
    assert windows[1] == (72500,77500,"drop")
    assert sum(b-a for a,b,_ in windows) <= 50000


def test_video_review_and_frame_refinement(tmp_path):
    path = tmp_path / "edit.mp4"
    subprocess.run(["ffmpeg","-y","-v","error","-f","lavfi","-i",
        "color=black:s=320x180:r=30:d=3,drawbox=enable='gte(t,1.0)':c=white:t=fill",
        "-f","lavfi","-i",r"aevalsrc=if(gte(t\,1)\,0.35*sin(2*PI*100*t)\,0):s=16000:d=3",
        "-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac",str(path)],check=True)
    path.with_suffix(".srt").write_text("1\n00:00:00,300 --> 00:00:01,200\nĐợt 1\n", encoding="utf-8")
    out, overview=video_read.read_video(path,tmp_path)
    assert len(overview["images"])==2 and overview["audio"]["has_audio"]
    assert overview["transcript"] == [[300,"Đợt 1"]]
    assert abs(overview["audio"]["bass_attacks_ms"][0]-1000)<=100
    assert (out/"rhythm.png").is_file()
    for i in (0,0,200,400,600):
        _folder, zoom=video_read.read_video(path,tmp_path,i,i+1000,"zoom",10)
        assert len(zoom["frames_ms"]) == 10 and zoom["audio"]["step_ms"] == 50
    with pytest.raises(ValueError,match="Four distinct"):
        video_read.read_video(path,tmp_path,800,1800,"zoom",10)
    with pytest.raises(ValueError):
        video_read.read_video(path,tmp_path,0,6000,"zoom",10)
    exact=video_read.refine_cut(path,1110)
    assert abs(exact["cut_ms"]-1000)<=34,exact

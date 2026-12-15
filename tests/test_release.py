"""Local regression tests. No downloaded models, browser, editor or network."""

import hashlib
import io
import json
import struct
import zipfile
from types import SimpleNamespace

import numpy as np
import pytest
import soundfile as sf

from workers import face_verify, local_critic, media_range, model_setup, voice_f5


def say(_text, _i):
    samples = np.arange(6000) / voice_f5.SR
    return np.sin(2 * np.pi * 220 * samples), voice_f5.SR


def test_timed_voice_keeps_gaps_and_ignores_editor_notes(tmp_path):
    wav = tmp_path / "voice.wav"
    srt = tmp_path / "voice.srt"
    cues = voice_f5.lines(
        "\ufeff1\r\n00:00:00,100 --> 00:00:00,700\r\n<i>Nắng</i> [GFX: opener]\r\n\r\n"
        "2\n00:00:00.800 --> 00:00:01.100\nGió\n",
        True,
    )
    result = voice_f5.synthesize(cues, say, wav, srt)
    assert result["cues"] == 2 and result["duration_ms"] == 1100
    y, sr = sf.read(wav)
    assert sr == 24000 and len(y) == 26400
    assert not y[:2400].any() and not y[8400:19200].any()
    assert 0.5 < abs(y).max() < 0.92
    assert voice_f5.lines(srt.read_text(encoding="utf-8"), True) == [
        (100, 700, "Nắng"),
        (800, 1100, "Gió"),
    ]
    with pytest.raises(FileExistsError):
        voice_f5.synthesize(cues, say, wav, srt)


def test_voice_paragraph_gap_and_nonfinite_waveform(tmp_path):
    wav = tmp_path / "out.wav"
    srt = tmp_path / "out.srt"
    cues = voice_f5.lines("Bờ biển\n\n[VISUAL: map]\n\nTrở về", False)
    with pytest.raises(ValueError, match="waveform"):
        voice_f5.synthesize(cues, lambda *_: (np.full(6000, np.nan), 24000), wav, srt)
    assert not wav.exists() and not srt.exists()
    result = voice_f5.synthesize(cues, say, wav, srt)
    assert result["duration_ms"] == 720
    assert "00:00:00,470 --> 00:00:00,720" in srt.read_text(encoding="utf-8")


@pytest.mark.parametrize(
    "text",
    [
        "00:00:02,000 --> 00:00:01,000\nreversed",
        "00:00:00,000 --> 00:00:01,000\nfirst\n\n00:00:00,900 --> 00:00:01,500\nsecond",
        "00:00:00,000 --> 00:00:04,000\n[SOURCE: note]",
        "00:61:00,000 --> 00:61:04,000\ninvalid",
    ],
)
def test_voice_rejects_invalid_srt(text):
    with pytest.raises(ValueError):
        voice_f5.lines(text, True)


def test_voice_fitting_fails_before_writing(tmp_path):
    with pytest.raises(ValueError, match="twice"):
        voice_f5.synthesize([(0, 100, "too long")], say, tmp_path / "out.wav")
    assert not (tmp_path / "out.wav").exists()


def test_f5_weights_fail_before_publish_if_corrupt(tmp_path, monkeypatch):
    monkeypatch.setattr(voice_f5, "ASSETS", {"config.yaml": ("fake", 4, "0" * 64)})
    monkeypatch.setattr(
        voice_f5.urllib.request, "urlopen", lambda *a, **kw: io.BytesIO(b"oops")
    )
    with pytest.raises(ValueError):
        voice_f5.install(tmp_path)
    assert not (tmp_path / "config.yaml").exists()


def test_research_pack_integrity_and_no_overwrite(tmp_path, monkeypatch):
    archive = tmp_path / "fixture.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as z:
        for name in model_setup.REQUIRED:
            z.writestr("buffalo_l/" + name, b"a" * 105000)
        z.writestr("../bad", b"ignored")
    monkeypatch.setattr(model_setup, "SIZE", archive.stat().st_size)
    with pytest.raises(ValueError, match="SHA-256"):
        model_setup.install_buffalo(tmp_path, archive=archive)
    monkeypatch.setattr(
        model_setup, "SHA256", hashlib.sha256(archive.read_bytes()).hexdigest()
    )
    root = model_setup.install_buffalo(tmp_path, archive=archive)
    assert set(p.name for p in root.iterdir()) == set(model_setup.REQUIRED) | {
        "provenance.json"
    }
    assert model_setup.valid_pack(root)
    assert (
        json.loads((root / "provenance.json").read_text())["zip_sha256"]
        == model_setup.SHA256
    )
    target = root / model_setup.REQUIRED[0]
    target.write_bytes(b"b" * 105000)
    assert not model_setup.valid_pack(root)
    with pytest.raises(FileExistsError):
        model_setup.install_buffalo(tmp_path, archive=archive)
    assert target.read_bytes().startswith(b"b")


def test_face_model_no_implicit_download(tmp_path, monkeypatch):
    monkeypatch.setenv("CINECORE_FACE_HOME", str(tmp_path))
    monkeypatch.delenv("CINECORE_FACE_DOWNLOAD", raising=False)
    monkeypatch.delenv("CINECORE_FACE_PACK", raising=False)
    monkeypatch.setattr(
        model_setup, "install_buffalo", lambda *a: pytest.fail("unexpected download")
    )
    with pytest.raises(FileNotFoundError):
        model_setup.resolve_pack()
    monkeypatch.setenv("CINECORE_FACE_PACK", "../somewhere")
    with pytest.raises(ValueError):
        model_setup.resolve_pack()


def test_reference_gallery_detects_updates(tmp_path, monkeypatch):
    file = tmp_path / "reference.png"
    file.write_bytes(b"a")
    monkeypatch.setattr(face_verify, "embeddings", lambda p: [[p.stat().st_size]])
    assert face_verify.gallery(tmp_path) == [[1]]
    file.write_bytes(b"new")
    assert face_verify.gallery(tmp_path) == [[3]]
    file.unlink()
    assert not face_verify.gallery(tmp_path)


def index(version):
    # Two seconds per fragment, first presentation at 1s, 12 byte skip after sidx.
    init = struct.pack(">I4s", 8, b"moov")
    fields = "QQ" if version else "II"
    body = struct.pack(">B3xII" + fields + "HH", version, 1, 1000, 1000, 12, 0, 4)
    body += struct.pack(">III", 20000, 2000, 0) * 4
    return init + struct.pack(">I4s", 8 + len(body), b"sidx") + body


@pytest.mark.parametrize("version", [0, 1])
def test_sidx_fetch_uses_only_selected_fragments(tmp_path, monkeypatch, version):
    header = index(version)
    offset = len(header) + 12
    media = (
        header + b"x" * 12 + b"A" * 20000 + b"B" * 20000 + b"C" * 20000 + b"D" * 20000
    )
    calls = []

    def fake_fetch(url, start, end):
        calls.append((start, end))
        return media[start:end], len(media)

    monkeypatch.setattr(media_range, "HEADER_BYTES", len(header))
    monkeypatch.setattr(media_range, "fetch", fake_fetch)
    target = tmp_path / "cut.mp4"
    info = media_range.fetch_window("https://example.invalid/media", 3.0, 6.2, target)
    assert calls == [(0, len(header)), (offset + 20000, offset + 60000)]
    assert target.read_bytes() == header[:8] + b"B" * 20000 + b"C" * 20000
    assert info["base_s"] == 3 and info["end_s"] == 7
    with pytest.raises(ValueError, match="bounded"):
        media_range.fetch_window(
            "https://example.invalid/media", 1, 9, tmp_path / "all.mp4"
        )


def test_range_rejects_full_response_and_bad_index(monkeypatch):
    class Origin:
        status = 200
        headers = {}

        def __enter__(self):
            return self

        def __exit__(self, *args):
            pass

        def read(self, *args):
            pytest.fail("refused responses must never be read")

    monkeypatch.setattr(
        media_range.urllib.request, "urlopen", lambda *a, **kw: Origin()
    )
    with pytest.raises(ValueError, match="partial response"):
        media_range.fetch("https://example.invalid/media", 0, 128)
    with pytest.raises(ValueError):
        media_range.parse_index(index(0), 1000)
    with pytest.raises(ValueError):
        media_range.parse_index(index(1)[:-1], 10**9)


def test_local_critic_refuses_cloud_and_protects_locks():
    selected = {
        "nodes": [
            {"node": {"id": 1, "pinned_atom_id": "a"}},
            {"node": {"id": 2, "tier": "quote"}},
            {
                "node": {"id": 3},
                "chosen_atom_id": "a",
                "top_candidates": [{"atom_id": "a"}, {"atom_id": "b"}],
            },
            {"node": {"id": 4, "required_scene_id": "forty"}},
        ]
    }
    changes = [
        {"op": "shift_gfx_cue", "beat": b, "delta_ms": 100} for b in (1, 2, 4, 99, True)
    ]
    changes += [
        {"op": "shift_gfx_cue", "beat": 3, "delta_ms": 501},
        {
            "op": "reject_and_reswap",
            "beat": 3,
            "atom_id": "a",
            "replacement_atom_id": "unknown",
        },
        {"op": "reject_and_reswap", "beat": 3, "atom_id": "a"},
    ]
    accepted = local_critic.valid_patches(changes, selected)
    assert len(accepted) == 1 and accepted[0]["replacement_atom_id"] == "b"
    with pytest.raises(ValueError, match="local"):
        local_critic.review(selected, [], "remote:cloud", object())
    client = SimpleNamespace(
        list=lambda: SimpleNamespace(models=[SimpleNamespace(model="demo")]),
        show=lambda _: SimpleNamespace(remote_host="remote"),
    )
    with pytest.raises(ValueError, match="Remote"):
        local_critic.review(selected, [], "demo", client)

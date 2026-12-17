"""OmniVoice adapter metadata checks. Does not decode or synthesize audio."""
from workers import voice_omni


def test_local_preflight_hashes_authorized_reference(tmp_path):
    model = tmp_path / "model"
    model.mkdir()
    (model / "model.safetensors").write_bytes(b"weights")
    ref = tmp_path / "reference.wav"
    ref.write_bytes(b"authorized metadata fixture")
    report = voice_omni.inspect(model, ref, "Mẫu tham chiếu")
    assert report["local_only"] and report["fine_tune"] is False
    assert report["identity_before_emotion"]
    assert report["weights"][0]["sha256"] == voice_omni.sha256(model / "model.safetensors")

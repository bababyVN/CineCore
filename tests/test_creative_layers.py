import pytest

from workers.creative_layers import validate


def test_creative_layers_contract_passes_voice_and_timed_text():
    result = validate({
        "schema": 1,
        "duration_s": 4,
        "voice": {"clock": "words.jsonl"},
        "text_layers": [{
            "start_s": 0,
            "end_s": 3,
            "text": "Movies are starting",
            "kinetic": True,
            "word_events": [
                {"word": "Movies", "start_ms": 0, "end_ms": 500},
                {"word": "are", "start_ms": 500, "end_ms": 700},
            ],
            "safe_area": [.08, .08, .08, .08],
            "contrast_ratio": 7,
            "animated": True,
            "motion_reason": "reveal the hook phrase",
            "editorial_reason": "the phrase is the hook's claim",
        }],
    })
    assert result["status"] == "PASS"
    assert all(result["checks"].values())
    assert result["overlay_layers"] == 1 and result["full_frame_layers"] == 0
    assert result["graphics_layers"] == 1 and result["caption_layers"] == 0


def test_creative_layers_allows_no_text_when_the_beat_does_not_need_it():
    result = validate({"schema": 1, "duration_s": 2, "voice": {"clock": "words.jsonl"},
                       "text_layers": []})
    assert result["status"] == "PASS"
    assert result["text_layers"] == 0 and result["text_policy"] == "optional"


def test_creative_layers_blocks_kinetic_text_without_evidence():
    result = validate({"schema": 1, "duration_s": 2, "voice": {"clock": "words.jsonl"},
                       "text_layers": [{"start_s": 0, "end_s": 1, "text": "bad",
                                        "safe_area": [.01, .01, .01, .01], "contrast_ratio": 2,
                                        "kinetic": True, "animated": True}]})
    assert result["status"] == "REVIEW"
    assert any("contrast" in e for e in result["errors"])
    assert any("word_events" in e for e in result["errors"])


def test_creative_layers_rejects_full_frame_without_editorial_reason():
    result = validate({"schema": 1, "duration_s": 2, "voice": {"clock": "words.jsonl"},
                       "text_layers": [{"start_s": 0, "end_s": 1, "text": "title",
                                        "render_mode": "full_frame", "contrast_ratio": 7}]})
    assert result["status"] == "REVIEW"
    assert any("full_frame" in e for e in result["errors"])


def test_creative_layers_requires_explicit_caption_opt_in():
    base = {"schema": 1, "duration_s": 2, "voice": {"clock": "words.jsonl"},
            "text_layers": [{"start_s": 0, "end_s": 1, "text": "a phrase",
                             "track_kind": "captions", "editorial_reason": "requested accessibility"}]}
    result = validate(base)
    assert result["status"] == "REVIEW"
    assert any("captions_allowed" in e for e in result["errors"])
    base["captions_allowed"] = True
    result = validate(base)
    assert result["status"] == "PASS"
    assert result["caption_layers"] == 1


def test_creative_layers_rejects_string_caption_flag():
    with pytest.raises(ValueError, match="captions_allowed must be boolean"):
        validate({"schema": 1, "duration_s": 1, "voice": {"clock": "words.json"},
                  "captions_allowed": "false", "text_layers": []})

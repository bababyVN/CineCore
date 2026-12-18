from workers.adaptive_routing import route


def test_routing_spends_high_on_ambiguity_and_low_on_clean_beats():
    report = {
        "status": "PASS",
        "decisions": [
            {
                "beat": 1,
                "narration": "Câu mô tả rõ",
                "proposition": "đúng cảnh",
                "selected": {"confidence": 0.96, "emotion": 0.8, "framing": 0.9},
            },
            {
                "beat": 2,
                "narration": "Vì sao điều đó khiến nhân vật sợ hãi",
                "proposition": "hình chung chung",
                "selected": {"confidence": 0.60, "emotion": 0.1, "framing": 0.5},
                "review": ["emotion_visual_gap"],
            },
        ],
    }
    result = route(report, high_fraction=0.5, low_fraction=0.5)
    modes = {row["beat"]: row["recommended_mode"] for row in result["beats"]}
    assert modes == {1: "low", 2: "high"}
    assert result["estimated_context_tokens"] < result["estimated_all_high_tokens"]


def test_routing_never_downgrades_existing_issue():
    report = {
        "decisions": [
            {
                "beat": 1,
                "narration": "Câu đơn",
                "proposition": "đúng",
                "selected": {"confidence": 0.99, "emotion": 0.8, "framing": 0.9},
                "issues": ["rights_pending"],
            }
        ]
    }
    result = route(report, high_fraction=0.05, low_fraction=1.0)
    assert result["beats"][0]["recommended_mode"] == "high"

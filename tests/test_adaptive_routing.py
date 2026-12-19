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


def test_clean_project_does_not_spend_a_dummy_high_allocation():
    report = {"status": "PASS", "decisions": [
        {"beat": 1, "narration": "Rõ ràng", "proposition": "Rõ ràng",
         "selected": {"confidence": 0.98, "emotion": 0.8, "framing": 0.9}},
        {"beat": 2, "narration": "Tiếp tục", "proposition": "Tiếp tục",
         "selected": {"confidence": 0.97, "emotion": 0.8, "framing": 0.9}},
    ]}
    result = route(report, high_fraction=0.2, low_fraction=0.5)
    assert result["high_beats"] == 0
    assert result["estimated_token_savings_ratio"] > 0.8


def test_missing_take_is_critical_and_malformed_numbers_are_safe():
    result = route({"decisions": [{
        "beat": 3, "narration": "Vì sao nhân vật sợ hãi",
        "selected": {"confidence": "bad", "emotion": None, "framing": "nan"},
        "issues": ["missing_observed_window"],
    }]}, high_fraction=0.2, low_fraction=1.0)
    row = result["beats"][0]
    assert row["recommended_mode"] == "high"
    assert row["risk"] == "critical"


def test_token_estimate_is_total_project_cost_not_average_beat_cost():
    result = route({"decisions": [
        {"beat": 1, "narration": "Rõ", "proposition": "Rõ",
         "selected": {"confidence": 0.99, "emotion": 0.9, "framing": 0.9}},
        {"beat": 2, "narration": "Rõ", "proposition": "Rõ",
         "selected": {"confidence": 0.99, "emotion": 0.9, "framing": 0.9}},
    ]}, high_fraction=0.0, low_fraction=0.0)
    assert result["estimated_all_high_tokens"] == 48_000_000
    assert result["estimated_context_tokens"] == 12_000_000
    assert result["estimated_token_savings"] == 36_000_000


def test_critical_evidence_failures_are_not_hidden_by_a_tiny_high_cap():
    result = route({"decisions": [
        {"beat": i, "narration": "Vì sao nhân vật sợ hãi", "proposition": "",
         "issues": ["missing_observed_window"]}
        for i in range(1, 5)
    ]}, high_fraction=0.05, low_fraction=0.0)
    assert result["high_beats"] == 4
    assert all(row["recommended_mode"] == "high" for row in result["beats"])


def test_xhigh_escalation_keeps_max_for_critical_beats_only():
    result = route({"decisions": [
        {"beat": 1, "narration": "Vì sao nhân vật sợ hãi", "proposition": "",
         "issues": ["missing_observed_window"]},
        {"beat": 2, "narration": "Câu khó", "proposition": "hình chung chung",
         "selected": {"confidence": 0.60, "emotion": 0.1, "framing": 0.5}},
    ]}, high_fraction=1.0, low_fraction=0.0, escalation_mode="max")
    modes = {row["beat"]: row["recommended_mode"] for row in result["beats"]}
    assert modes[1] == "max"
    assert modes[2] == "xhigh"
    assert result["max_beats"] == 1
    assert result["xhigh_beats"] == 1

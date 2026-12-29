from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def test_beginner_install_is_full_capability_and_matches_english_intent():
    vi = (ROOT / 'docs/BEGINNER_INSTALL_PROMPT.vi.md').read_text(encoding='utf8')
    en = (ROOT / 'docs/BEGINNER_INSTALL_PROMPT.md').read_text(encoding='utf8')
    for text in (vi, en):
        assert 'vision-gpu,crawler,audio-pro,review,scale,stems,test' in text
        assert 'warm_models.py' in text
        assert 'Do not choose a lightweight' in text or 'Đừng chọn bản lõi gọn nhẹ' in text
        assert 'private uploads' in text or 'upload dữ liệu' in text
        assert 'only when needed' not in text and 'chỉ bổ sung khi cần' not in text
    for path in ('docs/START_HERE.vi.md', 'docs/START_HERE.md'):
        text = (ROOT / path).read_text(encoding='utf8')
        assert 'lõi gọn nhẹ' in text or 'lightweight core' in text
        assert 'GPU/CUDA' in text

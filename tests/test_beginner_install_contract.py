from pathlib import Path

from tools import install

ROOT = Path(__file__).resolve().parents[1]


def test_beginner_install_is_full_capability_and_matches_english_intent():
    vi = (ROOT / 'docs/BEGINNER_INSTALL_PROMPT.vi.md').read_text(encoding='utf8')
    en = (ROOT / 'docs/BEGINNER_INSTALL_PROMPT.md').read_text(encoding='utf8')
    for text in (vi, en):
        assert 'tools/install.py --full --client <HOST>' in text
        assert 'pip check' in text
        assert 'install-report.json' in text
        assert 'vision-gpu,crawler,audio-pro,review,scale,stems,test' in text
        assert 'warm_models.py' in text
        assert ('BEGINNER_INSTALL_PROMPT' in text and 'đầy đủ' in text) or 'complete installation flow' in text
        assert 'private uploads' in text or 'upload dữ liệu' in text
        assert 'only when needed' not in text and 'chỉ bổ sung khi cần' not in text
    for path in ('docs/START_HERE.vi.md', 'docs/START_HERE.md'):
        text = (ROOT / path).read_text(encoding='utf8')
        assert 'BEGINNER_INSTALL_PROMPT' in text and ('toàn bộ luồng cài' in text or 'complete installation flow' in text)
        assert 'GPU/CUDA' in text


def test_skill_routes_creative_review_to_the_strongest_available_brain():
    skill = (ROOT / 'skills/cinecore-studio/SKILL.md').read_text(encoding='utf8')
    interface = (ROOT / 'skills/cinecore-studio/agents/openai.yaml').read_text(encoding='utf8')
    assert 'strongest model available' in skill
    assert 'adversarial editor' in skill
    assert 'human_or_multimodal_review_required' in skill
    assert 'strongest available multimodal model' in interface


def test_full_installer_is_the_only_release_path_for_the_old_prompt():
    result = install._old_prompt_contract(ROOT)
    assert result['status'] == 'ready', result.get('errors')

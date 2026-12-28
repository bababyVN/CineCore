from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def test_agent_and_packaged_skill_keep_same_sound_contract():
    installed = (ROOT / ".agent/skills/cinecore-studio/SKILL.md").read_text(encoding="utf-8")
    packaged = (ROOT / "skills/cinecore-studio/SKILL.md").read_text(encoding="utf-8")
    assert installed == packaged
    assert "quality-loop" in installed
    assert "source_audio_candidate" in installed
    assert "scene_dialogue" in installed
    assert "creative" in installed
    assert "Treat sound as content" in installed
    assert "reference-compare" in installed
    assert "audio DNA" in installed
    assert "creative-layers" in installed
    assert "voice clock" in installed
    assert "Text is a timed editorial layer" in installed


def test_skill_operator_allows_creative_layers_command():
    source = (ROOT / "crates/cinecore-cli/src/commands/skill.rs").read_text(encoding="utf-8")
    assert '"creative-layers"' in source
    assert '"reference-compare"' in source
    assert '"reference"' in source and '"candidate"' in source and '"out_json"' in source
    compare = (ROOT / "crates/cinecore-cli/src/commands/reference_compare.rs").read_text(encoding="utf-8")
    assert "REFERENCE_STYLE_COMPARE" in compare and "STYLE_DNA" in compare

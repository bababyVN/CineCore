"""Editorial metadata contracts. No model, decoder or media input is used."""
import copy
import json
from pathlib import Path
import sys
import unittest
import unicodedata

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "workers"))
from align_voice import align, norm, reconcile_subtitles
from analyze.visual_samples import pack_samples, source_offset_ms, reaction_offsets
from editorial_metadata import auto_search_needed, chosen_similarity, visual_request
from hook_tournament import polish_script


def cue(number, start, end, text, **kw):
    return dict(id=number, start_ms=start, end_ms=end, narration=text, visual_cue=text, **kw)


def words(pairs):
    return [dict(word=word, start_ms=t, end_ms=t+120) for word, t in pairs]


class EditorialContracts(unittest.TestCase):
    def test_reaction_offsets_are_local_bounded_and_skip_gaps(self):
        self.assertEqual(reaction_offsets([0, 900, None, 2100, 2600], "CU"), [300, 600, 2350])
        self.assertEqual(reaction_offsets([0, 900], "WS"), [])
        self.assertEqual(len(reaction_offsets(list(range(0, 5000, 1000)), "MS")), 8)

    def test_direction_survives_polish(self):
        factual = "Năm 2026, chuyến bay trở về thành công."
        original = dict(nodes=[cue(1, 0, 1800, factual), cue(2, 1800, 3500, "Đó là bí mật.",
                             direction=dict(must_show=["passport"], sync=dict(event="handover")))])
        before = copy.deepcopy(original)
        result, _ = polish_script(original)
        self.assertEqual(original, before)
        self.assertEqual(visual_request(result["nodes"][0]), factual)
        self.assertEqual(visual_request(result["nodes"][1]), "passport, handover")
        self.assertTrue(all("visual_subtext" not in n for n in result["nodes"]))

    def test_figurative_subtext_requires_explicit_opt_in(self):
        node = cue(1, 0, 1800, "Áp lực.", visual_strategy="metaphor")
        plan, _ = polish_script(dict(nodes=[node]))
        n = plan["nodes"][0]
        self.assertIn("eyes", visual_request(n))
        n["visual_strategy"] = "literal"
        self.assertEqual(visual_request(n), "Áp lực.")

    def test_chosen_score_is_not_the_first_result(self):
        row = dict(node={}, chosen_atom_id="B", top_candidates=[
            dict(atom_id="A", reason="SigLIP=0.220"),
            dict(atom_id="B", reason="SigLIP=0.08", visual_similarity=0.076)])
        self.assertEqual(chosen_similarity(row), 0.076)
        self.assertTrue(auto_search_needed(row, 0.085))
        row["top_candidates"][1].update(window=dict(offset_ms=250))
        self.assertIsNone(chosen_similarity(row))
        row["node"].update(pinned_atom_id="B")
        self.assertFalse(auto_search_needed(row, 0.085))

    def test_preserves_absolute_word_time_on_both_sides_of_an_edit(self):
        script = dict(nodes=[cue(1, 0, 1400, "Họ đến."), cue(2, 1400, 3000, "Tôi đi.")])
        track = words([("Họ", 100), ("đến", 840), ("Tôi", 1150), ("đi", 1700)])
        after, report = align(script, track)
        self.assertEqual(len(report["adjusted"]), 1)
        self.assertEqual([n["start_ms"]+w["start_ms"] for n in after["nodes"] for w in n["words"]],
                         [w["start_ms"] for w in track])
        self.assertEqual(script["nodes"][1]["start_ms"], 1400)
        self.assertEqual(norm(unicodedata.normalize("NFD", "Đóng")), norm("ĐÓNG."))

    def test_lost_negation_does_not_generate_partial_captions(self):
        script = dict(nodes=[cue(1, 0, 2000, "Tôi không đồng ý.", direction=dict(role="detail"))])
        aligned, _ = align(script, words([("Tôi", 200), ("đồng", 900), ("ý", 1120)]))
        self.assertNotIn("words", aligned["nodes"][0])
        self.assertEqual(aligned["nodes"][0]["narration"], "Tôi không đồng ý.")

    def test_rolling_caption_is_deduplicated_only_for_one_reading(self):
        script = [cue(1, 0, 1200, "Họ thu hộ chiếu"), cue(2, 1200, 2500, "thu hộ chiếu rồi đi")]
        heard = words([("Họ", 150), ("thu", 860), ("hộ", 1050), ("chiếu", 1280), ("rồi", 1820), ("đi", 2160)])
        once = copy.deepcopy(script)
        edits, pending = reconcile_subtitles(once, heard)
        self.assertTrue(edits and not pending)
        self.assertEqual(" ".join(n["narration"] for n in once), "Họ thu hộ chiếu rồi đi")
        twice = copy.deepcopy(script)
        repeated = heard[:4]+words([("thu", 1430), ("hộ", 1580), ("chiếu", 1720)])+heard[4:]
        edits, pending = reconcile_subtitles(twice, repeated)
        self.assertTrue(pending and not edits)
        self.assertEqual(twice, script)

    def test_directed_boundaries_remain_locked_but_get_local_word_timings(self):
        script = dict(nodes=[cue(1, 0, 1400, "Họ đến."), cue(2, 1400, 3000, "Tôi đi.", direction=dict(role="action"))])
        aligned, report = align(script, words([("Họ", 100), ("đến", 840), ("Tôi", 1510), ("đi", 1700)]))
        self.assertFalse(report["adjusted"])
        self.assertEqual(aligned["nodes"][1]["words"][0]["start_ms"], 110)

    def test_metadata_compression_keeps_signed_directions_and_discards_uncertain_times(self):
        self.assertIsNone(source_offset_ms(0, 1900, 1000, 2000, 24))
        self.assertIsNone(source_offset_ms(2010, 1998, 1000, 2000, 24))
        self.assertEqual(source_offset_ms(1532, 1500, 1000, 2000, 24), 532)
        rows = [[0.5, -0.25], [1.0, 0.0], [0.0, 0.0], [-1.0, 1.0], [1.0, 1.0]]
        packed = pack_samples([100, 300, 500, 700, 700], rows)
        self.assertEqual([s["at_ms"] for s in packed], [100, 300, 700])
        self.assertEqual(packed[0]["vector"], [127, -64])
        self.assertEqual(json.loads(json.dumps(packed)), packed)
        self.assertEqual(pack_samples([100], rows), [])


if __name__ == "__main__":
    unittest.main()

"""Token adapter fixtures (run in the engine's uv environment, no weights needed)."""

import unittest
from unittest.mock import Mock, patch

from words import Words, byte_spans


class WordAdapterTests(unittest.TestCase):
    def test_cache_reuse_and_token_merge_fallback(self):
        words = Words.__new__(Words)
        words.tok = Mock()
        words.tok.encode.side_effect = {"head": [0, 1], "headok:": [0, 1, 2],
                                        "headmerge:": [0, 3], "headzero:": [0, 1]}.__getitem__
        words.lm = Mock()
        words.heads = {"head": ([0, 1], ["cached"])}
        with patch("words.make_prompt_cache", return_value=["fresh"]) as fresh:
            rest, cache = words._candidate_prompt("head", "ok:")
            self.assertEqual((rest, cache), ([2], ["cached"]))
            self.assertIsNot(cache, words.heads["head"][1])
            fresh.assert_not_called()
            self.assertEqual(words._candidate_prompt("head", "merge:"), ([0, 3], ["fresh"]))
            self.assertEqual(words._candidate_prompt("head", "zero:"), ([0, 1], ["fresh"]))
            self.assertEqual(fresh.call_count, 2)

    def test_utf8_and_special_token_offsets(self):
        self.assertEqual(byte_spans("«Über 🦊", [(0, 0), (0, 2), (2, 5), (6, 7)], [-99, -1, -2, -3]),
                         [(0, 4, -1), (4, 7, -2), (8, 12, -3)])


if __name__ == "__main__":
    unittest.main()

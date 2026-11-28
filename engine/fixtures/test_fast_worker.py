"""Run with the engine's locked Python environment; no weights required."""
import unittest

from fast_worker import RawBPEDetokenizer
from mlx_lm.tokenizer_utils import BPEStreamingDetokenizer


class TinyBPE:
    def __len__(self):
        return 5

    def convert_ids_to_tokens(self, ids):
        # Byte-level BPE maps ASCII space to Ġ. Include a space-only token
        # to exercise MLX's deferred flush as well as a merged space+word.
        return ["Ġplatform", "ing", ",", "Ġ", "on"]


class RawBoundaryTests(unittest.TestCase):
    def test_preserves_exact_boundaries(self):
        tokenizer = TinyBPE()
        for tokens, expected in [([0], " platform"), ([1], "ing"), ([2], ","),
                                 ([3, 4], " on"), ([3], " ")]:
            with self.subTest(tokens=tokens):
                decoder = RawBPEDetokenizer(tokenizer)
                for token in tokens:
                    decoder.add_token(token)
                decoder.finalize()
                self.assertEqual(decoder.text, expected)

    def test_reproduces_stock_trim(self):
        decoder = BPEStreamingDetokenizer(TinyBPE())
        decoder.add_token(0)
        decoder.finalize()
        self.assertEqual(decoder.text, "platform")


if __name__ == "__main__":
    unittest.main()

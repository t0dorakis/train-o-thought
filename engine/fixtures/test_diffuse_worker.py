"""Diffusion adapter fixtures (run in the engine's uv environment, no weights needed)."""

import os
import unittest
from unittest.mock import Mock

from diffuse_worker import Lines
from diffusion import FAMILIES, Diffuser


class DiffuseAdapterTests(unittest.TestCase):
    def test_states_group_settled_runs_and_masked_counts(self):
        d = Diffuser.__new__(Diffuser)
        d.fam = FAMILIES["dream"]
        d.tok = Mock()
        d.tok.decode.side_effect = lambda ids: "".join({1: " The", 2: " cat", 3: "."}[i] for i in ids)
        m, eos = d.fam.mask_id, d.fam.eos_ids[0]
        self.assertEqual(d.segments([m, m, 3], False), [2, "."])
        self.assertEqual(d.segments([1, m, eos, 3], True), ["The", 1, "."])
        self.assertEqual(d.segments([1, 2, 3], False), [" The cat."])

    def test_cancel_is_seen_between_steps_without_blocking(self):
        r, w = os.pipe()
        lines = Lines(r)
        self.assertIsNone(lines.next(wait=False))
        os.write(w, b'{"op":"rewrite"}\n{"op":"can')
        self.assertEqual(lines.next(), b'{"op":"rewrite"}')
        self.assertIsNone(lines.next(wait=False))
        os.write(w, b'cel"}\n')
        self.assertEqual(lines.next(wait=False), b'{"op":"cancel"}')
        os.close(w)
        self.assertIsNone(lines.next())
        os.close(r)


if __name__ == "__main__":
    unittest.main()

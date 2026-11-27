"""Synthetic checks only; does not read drafts, call Fable or start a model."""

from pathlib import Path
import tempfile
import unittest

from distil import candidates, variants
from replay import load_voice, prompt, quality, sample_cuts, score, shape, trigrams


class Distillation(unittest.TestCase):
    def test_spans_are_verbatim_and_unique(self):
        source = 'First sentence. Next, it’s verbatim!\n\nFirst sentence.'
        self.assertEqual(candidates([source]), ['First sentence.', 'Next, it’s verbatim!'])

    def test_ranked_budgets_are_nested(self):
        spans = [f'{i} ' + ('word ' * 24).strip() + '.' for i in range(83)]
        ranked = list(variants(spans, list(reversed(range(83))), lambda s: len(s.split())))
        self.assertEqual([r[1] for r in ranked], [250, 500, 1000, 2000])
        for previous, current in zip(ranked, ranked[1:]):
            self.assertTrue(current[2].startswith(previous[2] + '\n\n'))
        with self.assertRaisesRegex(ValueError, 'need more'):
            list(variants(spans, [1], lambda s: len(s.split())))


class Replay(unittest.TestCase):
    def test_no_duplicate_prefixes_or_inflated_cut_counts(self):
        text = ' '.join('word' + str(i) for i in range(35))
        with self.assertRaisesRegex(ValueError, 'need 200'):
            sample_cuts([('first', text), ('duplicate', text)], pilot=False)
        cuts = sample_cuts([('first', text), ('duplicate', text)], pilot=True)
        self.assertEqual(len(cuts), 28)
        self.assertTrue(all(before + after == text and before[-1].isdigit()
                            for _, _, before, after in cuts))
        big = [('large', ' '.join('word' + str(i) for i in range(300)))]
        self.assertEqual(len(sample_cuts(big, pilot=False)), 200)
        self.assertEqual(sample_cuts(big, pilot=False), sample_cuts(big, pilot=False))

    def test_prompt_and_shape(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            (path / 'one.md').write_text('  ' + 'é' * 12_002)
            (path / 'skip.pdf').write_text('ignore this')
            self.assertEqual(load_voice(path), 'é' * 12_000)
        self.assertEqual(prompt('sample', 'draft  \t'), 'sample\n\n* * *\n\ndraft')
        self.assertEqual(prompt('', 'prefix ' + 'x' * 5998 + ' y'), 'y')
        self.assertEqual(shape(' some words. More\nThird', 'Draft', False), ' some words.')
        self.assertEqual(shape(' some words par', 'Draft ', True), 'some words')
        self.assertEqual(shape(' a * * * b', 'Draft', False), ' a')

    def test_scores(self):
        voice_grams = set(trigrams('after the rain'))
        before = 'The road after the rain'
        after = ' after the rain falls'
        self.assertEqual(score(before, after, ' after the rain', voice_grams),
                         dict(exact=True, first=True, overlap=1, repeat=True, copy=True,
                              loop=False, empty=False))
        self.assertEqual(score(before, after, ' the rain returns', voice_grams)['overlap'], 2 / 3)
        self.assertTrue(score(before, after, ' one one one one', voice_grams)['loop'])
        empty = score(before, after, '', voice_grams)
        self.assertTrue(empty['empty'])
        self.assertFalse(empty['exact'])
        self.assertLess(quality(empty), quality(score(before, after, ' after', voice_grams)))


if __name__ == '__main__':
    unittest.main()

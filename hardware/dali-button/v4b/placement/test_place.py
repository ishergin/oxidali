import unittest

import place


class PadClearanceTest(unittest.TestCase):
    def test_round_pad_clearance_to_a_corner(self):
        parts, positions = place.load()
        positions['R42'] = (9.95, 22.72, 270, 'Top')
        pads, _ = place.layout(parts, positions)
        pair = [p for p in pads if (p['des'], p['n']) in {('C2', '2'), ('R42', '1')}]
        self.assertEqual(len(pair), 2)
        errors, gaps = place.check(pair, {})
        self.assertFalse(errors)
        self.assertAlmostEqual(next(iter(gaps.values()))[0], 1.7047, places=4)

    def test_aligned_receiver_strings(self):
        parts, positions = place.load()
        pads, _ = place.layout(parts, positions)
        for index in range(3):
            left = positions[f'R{41 + index}']
            right = positions[f'R{38 + index}']
            self.assertEqual(left[0], 9.95)
            self.assertEqual(right[0], 13.85)
            self.assertEqual(left[1:], right[1:])
            self.assertAlmostEqual(left[1], 26.35 - 2.975 * index)
        pair = [p for p in pads if (p['des'], p['n']) in {('C2', '2'), ('R42', '1')}]
        errors, gaps = place.check(pair, {})
        self.assertFalse(errors)
        self.assertAlmostEqual(next(iter(gaps.values()))[0], 1.9415, places=4)

    def test_square_and_round_edges(self):
        square = {'box': (0, 0, 2, 2)}
        other = {'box': (3, 3, 5, 5)}
        self.assertAlmostEqual(place.pad_gap(square, other), 2**0.5)
        self.assertAlmostEqual(place.pad_gap(square, dict(other, radius=1)), 8**0.5 - 1)
        self.assertAlmostEqual(place.pad_gap(dict(square, radius=1), dict(other, radius=1)), 18**0.5 - 2)
        self.assertEqual(place.pad_gap(square, dict(square, radius=1)), 0)


if __name__ == '__main__':
    unittest.main()

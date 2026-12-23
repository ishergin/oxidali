import unittest

from shapely import LineString, box

from plane import projection


class ReturnPlane(unittest.TestCase):
    def test_duplicate_trace_is_counted_once_per_layer(self):
        line = LineString([(0, 0), (2, 0)])
        fill = box(-1, -1, 1.5, 1)
        length, gap = projection([(1, line), (1, line), (2, line)], fill)
        self.assertEqual((length, gap), (4, 1))

    def test_cutout_is_counted(self):
        fill = box(0, 0, 3, 3).difference(box(1, 1, 2, 2))
        line = LineString([(0, 1.5), (3, 1.5)])
        self.assertEqual(projection([(16, line)], fill), (3, 1))

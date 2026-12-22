import unittest

from shapely import LineString, Point, box

from fabrication import check_drill_subset, check_joins, free_ends, verify_artwork


class CopperReview(unittest.TestCase):
    def test_a_corner_touch_is_not_a_full_width_connection(self):
        left = box(-1, -1, 0, 0)
        right = box(.5, .5, 1, 1)
        path = LineString([(-.2, .29), (.29, -.2), (.75, -.2), (.75, .75)]).buffer(.11)
        terminals = {"a": left.centroid, "b": right.centroid}
        with self.assertRaisesRegex(ValueError, "neck"):
            check_joins(left.union(path).union(right), terminals)

    def test_extra_track_is_rejected_even_if_net_remains_connected(self):
        line = LineString([(0, 0), (2, 0)]).buffer(.1)
        drawing = [("stroke", line, ("Track", 1))]
        expected = [("main", "GND", 1, line)]
        verify_artwork(drawing, expected, 1)
        drawing.append(("stroke", LineString([(1, 0), (1, 1)]).buffer(.1), ("Track", 2)))
        with self.assertRaisesRegex(ValueError, "artwork"):
            verify_artwork(drawing, expected, 1)

    def test_end_inside_midspan_is_not_a_stub(self):
        lines = [("main", "GND", 1, LineString([(0, 0), (2, 0)]).buffer(.1))]
        line = dict(netName="GND", layerId=1, startX=1 / .0254, startY=0, endX=1 / .0254, endY=30)
        self.assertEqual(list(free_ends({"tee": line}, lines)), [("tee", "GND", "end")])


if __name__ == "__main__":
    unittest.main()


class DrillLayers(unittest.TestCase):
    def test_shifted_drill_rejected_even_when_drill_count_matches(self):
        through = [Point(1, 1).buffer(.125), Point(2, 2).buffer(.45)]
        check_drill_subset(through, through[:1])
        with self.assertRaisesRegex(ValueError, "via drill"):
            check_drill_subset(through, [Point(1, 1.1).buffer(.125)])

    def test_same_location_but_wrong_drill_diameter_fails(self):
        with self.assertRaisesRegex(ValueError, "via drill"):
            check_drill_subset([Point(1, 1).buffer(.125)], [Point(1, 1).buffer(.15)])

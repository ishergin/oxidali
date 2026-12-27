import unittest

from shapely import LineString, Point, box

from copper import MM, pad_shape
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

    def test_long_oval_pad_has_round_ends_and_turns_with_its_part(self):
        pad = dict(centerX=0, centerY=0, padAngle=0,
                   defaultPad=dict(padType="OVAL", width=3 / MM, height=1 / MM))
        for turn, long_end, corner in ((0, (1.49, 0), (1.45, .45)), (90, (0, 1.49), (.45, 1.45))):
            shape = pad_shape(pad, dict(layerId=1, angle=turn, x=0, y=0))
            self.assertTrue(shape.contains(Point(long_end)))
            self.assertFalse(shape.contains(Point(corner)))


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

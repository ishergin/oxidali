import math
from pathlib import Path
import tempfile
import unittest

from shapely import Point

import gbr


class CopperExport(unittest.TestCase):
    def drawing(self, strokes):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "test.G1"
            path.write_text("%ADD10C,0.2*%\nG75*\nG54D10*\nG01X100000Y0D02*\n" + strokes)
            return gbr.union(path)

    def test_two_arcs_leave_a_clearance_instead_of_shorting_the_via(self):
        copper = self.drawing("G03X-100000Y0I-100000J0D01*\nG03X100000Y0I100000J0D01*")
        self.assertAlmostEqual(copper.distance(Point(0, 0)), .9, places=4)
        self.assertAlmostEqual(copper.area, .4 * math.pi, places=4)

    def test_flash_parameter_is_a_diameter(self):
        copper = self.drawing("%ADD11RoundRect,0.08X-1X-1X-1X1*%\nG54D11*\nX0Y0D03*")
        self.assertAlmostEqual(copper.bounds[2], 1.04)

    def test_clockwise_outline(self):
        copper = self.drawing("G02X0Y-100000I-100000J0D01*")
        self.assertTrue(copper.covers(Point(.7071, -.7071)))
        self.assertFalse(copper.covers(Point(.5, -.5)))

    def test_polarity_change_requires_another_reader(self):
        with self.assertRaises(ValueError):
            self.drawing("%LPC*%\nG01X0Y0D01*")


if __name__ == "__main__":
    unittest.main()

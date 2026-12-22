import unittest

import layout_return


class GroundPath(unittest.TestCase):
    def test_unchanged_probe_with_no_added_impedance(self):
        self.assertEqual(layout_return.network(0, 0), layout_return.FITTED)

    def test_tx_excludes_the_precharged_line_initial_condition(self):
        text = layout_return.body("tx_22.5_100n")
        self.assertIn("v(hvg)-v(src)", text)
        self.assertIn("return_v max par('abs(v(qd))') from=300u to=3.2m", text)

    def test_q2_drain_and_power_are_referred_to_the_local_return(self):
        net = layout_return.network(38, 15)
        self.assertNotIn("Vih 0 qd 0", net)
        self.assertIn("Rret 0 nr 38m", net)
        self.assertIn("Lret nr ng 15n", net)
        self.assertIn("Vih ng qd 0", net)
        deck = layout_return.body("mains_during_tx_low")
        self.assertNotIn("-v(src)", deck)
        self.assertIn("v(qd,src)*i(Vih)", deck)
        self.assertIn("v(uin,chg)", deck)


if __name__ == "__main__":
    unittest.main()

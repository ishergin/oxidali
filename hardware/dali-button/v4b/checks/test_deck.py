import copy
import json
import unittest
from unittest import mock

import deck

NET = json.loads((deck.HERE / "netlist.json").read_text())
VALUES = {"C2": "1u 35V", "C3": "1n", "C6": "1u", "C10": "1u", "R14": "47k", "R3": "470k", "R4": "200k", "R5": "300k",
          "R45": "100kΩ", "R46": "20kΩ", "F1": "33R", "D4": "BZT52C24", "D5": "BZT52C10", "D7": "BZT52C10", "D10": "BZT52C5V1",
          "D1": "SMAJ58CA", "RV1": "07D241K", "C17": "1n", "C18": "1u", "R7": "1k", "Q1": "2N7002", "Q2": "IPD60R",
          "Q3": "BC847B", "R2": "100R", "R10": "1k", "C35": "100nF", "C34": "1n"}
SWAPS = {"D2": "12", "D3": "12", "D4": "12", "D5": "12", "D6": "12", "D7": "12", "D8": "13", "D9": "13", "D10": "12",
         "U7": "34", "U6": "34", "C2": "12", "Q1": "13", "Q2": "13", "Q3": "12", "Q4": "13", "Q5": "13", "BR1": "34"}
CHECKED, SKIPPED = deck.inventory()


def changed(ref, **fields):
    net = copy.deepcopy(NET)
    net[ref].update(fields)
    return net


class Schematic(unittest.TestCase):
    def test_digital_interfaces_and_exposed_pads(self):
        for ref in sorted(SKIPPED):
            for pin, net in NET[ref]["pins"].items():
                with self.subTest(ref=ref, pin=pin):
                    pins = NET[ref]["pins"] | {pin: "TX" if net != "TX" else "RX"}
                    self.assertTrue(deck.differences(changed(ref, pins=pins)))

    def test_digital_population(self):
        for ref, value in (("C27", "10n"), ("R20", "100k"), ("R25", "47k"), ("C39", "12p"), ("C30", "20p")):
            with self.subTest(ref=ref):
                self.assertTrue(deck.differences(changed(ref, value=value)))

    def test_same_total_resistance_does_not_prove_the_divider(self):
        net = changed("R38", value="150k")
        net["R39"]["value"] = "50k"
        self.assertTrue(deck.differences(net))
        bridged = changed("R38", pins={"1": "DA_F", "2": "RXB1"})
        bridged["R39"]["pins"]["1"] = "RXB1"
        self.assertTrue(deck.differences(bridged))

    def test_drawn_board_matches(self):
        self.assertEqual(deck.differences(NET), [])
        self.assertEqual(CHECKED | SKIPPED, set(NET))
        self.assertFalse(CHECKED & SKIPPED)

    def test_wrong_values(self):
        for ref, value in VALUES.items():
            with self.subTest(ref=ref):
                self.assertTrue(deck.differences(changed(ref, value=value)))

    def test_every_compared_resistor_and_capacitor(self):
        for ref in sorted(r for r in CHECKED if r[0] in "RC" and r != "RV1"):
            with self.subTest(ref=ref):
                self.assertTrue(deck.differences(changed(ref, value="7.77k" if ref[0] == "R" else "7.77u")))

    def test_every_compared_part_number(self):
        for ref in deck.PARTS:
            with self.subTest(ref=ref):
                self.assertTrue(deck.differences(changed(ref, mpn="OTHER")))

    def test_swapped_pins(self):
        for ref, (a, b) in SWAPS.items():
            with self.subTest(ref=ref):
                pins = dict(NET[ref]["pins"])
                pins[a], pins[b] = pins[b], pins[a]
                self.assertTrue(deck.differences(changed(ref, pins=pins)))

    def test_every_compared_pin(self):
        for ref in sorted(CHECKED):
            for pin, net in NET[ref]["pins"].items():
                with self.subTest(ref=ref, pin=pin):
                    self.assertTrue(deck.differences(changed(ref, pins=NET[ref]["pins"] | {pin: "GND" if net != "GND" else "TX"})))

    def test_missing_and_unlisted_parts(self):
        for ref in NET:
            with self.subTest(ref=ref):
                self.assertTrue(deck.differences({k: v for k, v in NET.items() if k != ref}))
        self.assertTrue(deck.differences(NET | {"R99": NET["R9"]}))


class Decks(unittest.TestCase):
    def test_lumped_components_still_have_to_reach_their_terminals(self):
        for name in ("Rstr", "Rdet", "Cgs", "Cgd", "Dt1", "Dt2", "Cst"):
            with self.subTest(name=name):
                self.assertTrue(self.altered(name, ["uin", *deck.deck_elements()[name][1:]]))

    def altered(self, name, row):
        rows = deck.deck_elements() | {name: row}
        with mock.patch.object(deck, "deck_elements", return_value=rows):
            return deck.differences(NET)

    def test_reversed_diodes(self):
        for name in [row[0] for row in deck.DIODES.values()] + ["Dbr1", "Dbr2", "Dbr3", "Dbr4"]:
            a, k, *rest = deck.deck_elements()[name]
            with self.subTest(name=name):
                self.assertTrue(self.altered(name, [k, a, *rest]))

    def test_the_nominal_parameters_belong_to_the_fitted_parts(self):
        for key, value in (("rf", "33"), ("vz10", "24"), ("vz24", "10")):
            with self.subTest(key=key), mock.patch.object(deck, "base_params", return_value=deck.base_params() | {key: value}):
                self.assertTrue(deck.differences(NET))

    def test_wrong_models(self):
        for name in [row[0] for row in deck.DIODES.values()] + [row[0] for row in deck.TRANSISTORS]:
            row = [word if index < 2 or "=" in word else "other" for index, word in enumerate(deck.deck_elements()[name])]
            with self.subTest(name=name):
                self.assertTrue(self.altered(name, row))


if __name__ == "__main__":
    unittest.main()

import json
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
SIM = HERE.parent / "sim"
NODES = {"daf": "DA_F", "pb": "DA_B", "rect": "RECT", "brm": "BRM", "0": "GND", "hvg": "HVG", "hvb": "HVB", "src": "HVS",
         "b3": "LIMB", "b4": "DETB", "g": "GATE", "gx": "GX", "s1": "DRV", "store": "STORE", "n": "VIN_N", "ninp": "VIN_RX",
         "qd": "GND", "c3": "HVG", "c4": "HVG", "c5": "HVB", "qx": "RECT", "tx": "RECT"}
MAP = [("Rs", "R28", "series"), ("Rstr", "R29 R30 R31 D3", "series"), ("Cb", "C35", "series"), ("Dz", "D4", "series"),
       ("Rg", "R32", "series"), ("Rb3", "R33", "series"), ("Rdet", "R34 R35 R36 D5 D6", "series"), ("Rbe", "R37", "series"),
       ("Cbe", "C36", "series"), ("C1", "C1", "series"), ("R9", "R9", "series"), ("R8", "R8", "series"), ("Cc", "C37 C38", "parallel"),
       ("Dr", "D9", "series"), ("Rpd", "R44", "series"), ("Dzs", "D7", "series"), ("Ra", "R38 R39 R40", "series"),
       ("Rb", "R41 R42 R43", "series"), ("Dcl", "D8", "series"), ("R10", "R10", "series"), ("R11", "R11", "series"),
       ("C16", "C16", "series"), ("Cgd", "C14", "series"), ("Cgs", "C33", "series"), ("Dt1", "D1", "series")]
ENDS = {"Rstr": ("rect", "hvb"), "Rdet": ("rect", "b4"), "Dt1": ("rect", "0"), "Cgs": ("g", "0"), "Cgd": ("g", "rect")}
TRANSISTORS = [("Mh", "Q2", {"1": "hvg", "2": "qd", "3": "src"}), ("Qlim", "Q3", {"3": "c3", "1": "b3", "2": "brm"}),
               ("Qov", "Q4", {"3": "c4", "1": "b4", "2": "brm"}), ("Qhold", "Q5", {"3": "c5", "1": "b4", "2": "brm"}),
               ("Mtx", "Q1", {"3": "qx", "1": "g", "2": "0"})]
VALUES = {"Rs": "rs", "Rstr": "rstr", "Cb": "cb", "Rg": "rg", "Rdet": "rdet", "Rbe": "rbe", "Cbe": "cbe", "R8": "r8", "Cc": "cc",
          "Rpd": "rpd", "Ra": "rleg", "Rb": "rleg", "R11": "rn", "Cgd": "c14", "Cgs": "c33"}
FIXED = {"Rb3": 100.0, "C1": 2.2e-9, "R9": 100e3, "R10": 10e3, "C16": 22e-12}
SCALE = {"p": 1e-12, "n": 1e-9, "u": 1e-6, "m": 1e-3, "k": 1e3, "M": 1e6, "R": 1.0}


def number(text):
    text = str(text).split()[0].replace("meg", "M").rstrip("ΩFR") or "0"
    m = re.fullmatch(r"(\d+)([pnumkMR])(\d+)", str(text).split()[0])
    if m:
        return float(m.group(1) + "." + m.group(3)) * SCALE[m.group(2)]
    m = re.fullmatch(r"([\d.]+)([pnumkM]?)", text)
    return float(m.group(1)) * SCALE.get(m.group(2), 1.0)


def base_params():
    text = (SIM / "run.py").read_text()
    body = re.search(r"BASE = dict\((.*?)\)\n", text, re.S).group(1)
    return {k: v.strip('"') for k, v in re.findall(r"(\w+)=(\"[^\"]*\"|[\d.]+)", body)}


def deck_elements():
    out = {}
    for line in (SIM / "board.inc").read_text().splitlines():
        parts = line.split()
        if parts and not line.startswith("."):
            out[parts[0]] = parts[1:]
    return out


def chain_ends(parts, kind, net):
    if kind == "parallel":
        ends = {frozenset(net[p]["pins"].values()) for p in parts}
        return next(iter(ends)) if len(ends) == 1 else None
    count = {}
    for p in parts:
        for n in set(net[p]["pins"].values()):
            count[n] = count.get(n, 0) + 1
    return frozenset(n for n, c in count.items() if c == 1)


def total(parts, kind, net):
    vals = [number(net[p]["value"]) for p in parts if p[0] in "RC"]
    if kind == "parallel":
        return sum(vals)
    return sum(vals) if parts[0][0] == "R" else vals[0]


def main():
    net = json.loads((HERE / "netlist.json").read_text())
    base, deck, bad = base_params(), deck_elements(), []
    current = 10e-6 * (1 + number(net["R1"]["value"]) / number(net["R2"]["value"]))
    if abs(number(base["iset"]) - current) > 1e-8:
        bad.append("LT3092 current disagrees with R1/R2")
    for name, refs, kind in MAP:
        parts = refs.split()
        a, b = ENDS.get(name, tuple(deck[name][:2]))
        want = frozenset((NODES[a], NODES[b]))
        got = chain_ends(parts, kind, net)
        if got != want:
            bad.append("%s ends: deck %s, schematic %s" % (name, sorted(want), sorted(got or [])))
        ref = number(base[VALUES[name]]) if name in VALUES else FIXED.get(name)
        if ref is not None:
            val = total(parts, kind, net)
            if abs(val - ref) > 1e-3 * ref:
                bad.append("%s value: deck %g, schematic %g" % (name, ref, val))
    for name, ref, pins in TRANSISTORS:
        for pin, node in pins.items():
            if net[ref]["pins"][pin] != NODES[node]:
                bad.append("%s pin %s: deck %s, schematic %s" % (ref, pin, NODES[node], net[ref]["pins"][pin]))
    distinct = {net["BR1"]["pins"]["4"], net["Q2"]["pins"]["2"], net["BR1"]["pins"]["3"], net["BR1"]["pins"]["2"], net["BR1"]["pins"]["1"]}
    if distinct != {"BRM", "GND", "RECT", "DA_F", "DA_B"}:
        bad.append("BRM, GND, RECT, DA_F and DA_B are not five separate nets")
    for line in bad:
        print("FAIL", line)
    print("LT3092 %.5f mA" % (current * 1e3))
    print("%d mapped elements, %d transistors, %d differences" % (len(MAP), len(TRANSISTORS), len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

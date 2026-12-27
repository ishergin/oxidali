import json
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
SIM = HERE.parent / "sim"
sys.path.insert(0, str(SIM))
from release_h100 import MODEL_GROUPS

NODES = {"uin": "U1_IN", "lnode": "U1_IN", "chg": "CHARGE", "daf": "DA_F", "pb": "DA_B", "rect": "RECT", "brm": "BRM", "0": "GND", "hvg": "HVG", "hvb": "HVB", "src": "HVS",
         "b3": "LIMB", "b4": "DETB", "g": "GATE", "gx": "GX", "s1": "DRV", "store": "STORE", "n": "VIN_N", "ninp": "VIN_RX",
         "qd": "GND", "c3": "HVG", "c4": "HVG", "c5": "HVB", "qx": "RECT", "tx": "RECT", "hx": "HVX", "hy": "DETZ", "hz": "DETA",
         "rail": "3V3", "ref": "VREF", "adc": "ADC", "k1": "K1", "key1": "KEY1", "pa1": "TX", "run": "RUN", "uvs": "UVS", "vdrive": "VDRV"}
MAP = [("Ru", "R47", "series"), ("Dl", "D10", "series"),
       ("Rs", "R28", "series"), ("Rstr", "R29 R30 R31 D3", "series"), ("Cb", "C35", "series"), ("Dz", "D4", "series"),
       ("Rg", "R32", "series"), ("Rb3", "R33", "series"), ("Rdet", "R34 R35 R36 D5 D6", "series"), ("Rbe", "R37", "series"),
       ("Cbe", "C36", "series"), ("C1", "C1", "series"), ("R9", "R9", "series"), ("R8", "R8", "series"), ("Cc", "C37 C38", "parallel"),
       ("Dr", "D9", "series"), ("Rpd", "R44", "series"), ("Dzs", "D7", "series"), ("Ra", "R38 R39 R40", "series"),
       ("Rb", "R41 R42 R43", "series"), ("Dcl", "D8", "series"), ("R10", "R10", "series"), ("R11", "R11", "series"),
       ("C16", "C16", "series"), ("Cgd", "C14", "series"), ("Cgs", "C33", "series"), ("Dt1", "D1", "series")]
ENDS = {"Rstr": ("rect", "hvb"), "Rdet": ("rect", "b4"), "Dt1": ("rect", "0"), "Cgs": ("g", "0"), "Cgd": ("g", "rect")}
TERMINALS = {"Rstr": "rect hx", "Rdet": "rect hy", "Vit": "rect tx0", "Ltvs": "tx0 tx",
             "Dt1": "tx tm tvs", "Dt2": "0 tm tvs", "Cgs": "g 0", "Cgd": "g rect",
             "Cst": "store cesr", "Besr": "cesr 0", "Vih": "0 qd", "Viq": "rect qx",
             "Vic3": "hvg c3", "Vic4": "hvg c4", "Vic5": "hvb c5"}
DIVIDERS = ((29, "RECT HVB1 HVB2 HVX"), (34, "RECT DET1 DET2 DETZ"),
            (38, "DA_F RXA1 RXA2 VIN_N"), (41, "DA_B RXB1 RXB2 VIN_N"))
TRANSISTORS = [("Xq2", "Q2", {"1": "hvg", "2": "qd", "3": "src"}), ("Qlim", "Q3", {"3": "c3", "1": "b3", "2": "brm"}),
               ("Qov", "Q4", {"3": "c4", "1": "b4", "2": "brm"}), ("Qhold", "Q5", {"3": "c5", "1": "b4", "2": "brm"}),
               ("Xq1", "Q1", {"3": "qx", "1": "g", "2": "0"})]
VALUES = {"Rs": "rs", "Rstr": "rstr", "Cb": "cb", "Rg": "rg", "Rdet": "rdet", "Rbe": "rbe", "Cbe": "cbe", "R8": "r8", "Cc": "cc",
          "Rpd": "rpd", "Ra": "rleg", "Rb": "rleg", "R11": "rn", "Cgd": "c14", "Cgs": "c33"}
FIXED = {"Ru": 100.0, "Rb3": 100.0, "C1": 220e-12, "R9": 100e3, "R10": 10e3, "C16": 22e-12}
SUPERVISOR = {"Rsuphi": "R3", "Rsuplo": "R4", "Rhys": "R5", "Rpull": "R6"}
DELAY_OHM = 4e6
BULK = {"STORE": ("C2 C6 C10 C34", 120.1e-6), "VDRV": ("C11 C13", 10.1e-6),
        "3V3": ("C8 C9 C12 C15 C19 C20 C21 C22 C23 C24 C32", 55.7e-6)}
CONVERTER = {"C7": ("cboot", "BST SW"), "C41": ("cff", "3V3 FB")}
FEEDBACK = {"R45": ("rtop", "3V3 FB"), "R46": ("rbot", "FB GND")}
DIODES = {"D2": ("Dd2", "2", "1", "pmeg", "PMEG4010CEH,115"), "D3": ("Db", "2", "1", "d4148", "1N4148W"),
          "D4": ("Dz", "2", "1", "z10", "BZT52C10"), "D5": ("Dzd", "2", "1", "z24", "BZT52C24"),
          "D6": ("Ds", "2", "1", "d4148", "1N4148W"), "D7": ("Dzs", "2", "1", "z24", "BZT52C24"),
          "D8": ("Dcl", "12", "3", "bav170", "BAV170,215"), "D9": ("Dr", "12", "3", "bat54", "BAT54C,215"),
          "D10": ("Dl", "2", "1", "zcharge", "BZT52H-B24,115")}
MODELS = {"Q1": "ssm3k341r", "Q2": "ipd95r1k2p7", "Q3": "qlim", "Q4": "qlim", "Q5": "qlim"}
PARTS = {"BR1": "ABS10", "D1": "SMAJ28CA", "F1": "NFR25H0003308JR500", "RV1": "07D431K", "L1": "SWPA3015S6R8MT",
         "Q1": "SSM3K341R,LF", "Q2": "IPD95R1K2P7", "Q3": "MMBT2222ALT1G", "Q4": "MMBT2222ALT1G", "Q5": "MMBT2222ALT1G",
         "U1": "LT3092ITS8#TRMPBF", "U2": "MAX16052AUT+T", "U4": "AP63200WU-7", "U5": "TPS70950DBVR",
         "U6": "SN74LVC1T45DBVR", "U7": "TLV7011DBVR"} | {ref: row[-1] for ref, row in DIODES.items()}
RATED = {ref: mpn for refs, mpn in (("R47", "CRCW1206100RFKEAHP"), ("R28", "1206W4F100KT5E"), ("R29 R30 R31", "HV05W8F2203T5E"),
                                    ("R34 R35 R36 R38 R39 R40 R41 R42 R43", "HV05W8F1003T5E")) for ref in refs.split()}
PARTS |= RATED
NOMINAL = {"rf": ("F1", 3.3), "vz10": ("D4", 10), "vz24": ("D5 D7", 24)}
CHARGE_KNEE = (24, 0.02)
NAMES = {"D2": "PMEG4010CEH", "D8": "BAV170", "D10": "BZT52H-B24", "Q1": "SSM3K341R", "Q3": "MMBT2222A", "Q4": "MMBT2222A", "Q5": "MMBT2222A"}
UNPOLARIZED = {"D1": "GND RECT", "F1": "DA_A DA_F", "RV1": "DA_B DA_F", "L1": "SW 3V3", "R1": "ISET CHARGE", "R2": "CHARGE IOUT",
               "C3": "DLY GND", "R12": "VREF 3V3", "R13": "VREF GND"}
PINS = {"U1": "- IOUT IOUT IOUT ISET - U1_IN U1_IN", "U2": "STORE GND UVS RUN STORE DLY", "U4": "FB RUN STORE GND SW BST",
        "U5": "STORE GND - - VDRV", "U6": "3V3 GND TX DRV 3V3 VDRV", "U7": "RX GND VIN_RX VREF 3V3", "C2": "STORE GND"}
OUTSIDE_DECK = {"omitted", "DNP", "port", "digital", "ARM"}
INTERFACES = {
    "U8": ("3V3 - OSC32_IN OSC32_OUT - - NRST GND 3V3 RX TX ADC "
           "- - - PWM1 PWM2 PWM3 PWM4 - - - GND 3V3 "
           "K1 K2 K3 K4 - - - - - SWDIO GND 3V3 "
           "SWCLK - - - GPO SCL SDA BOOT NFC_PWR - GND 3V3"),
    "U9": "- AC0 AC1 GND SDA SCL GPO NFC_PWR", "Y1": "OSC32_IN OSC32_OUT",
    "J1": "DA_A DA_B", "J2": "GND SWCLK SWDIO NRST 3V3", "J3": "KEY4 KEY3 KEY2 KEY1 GND",
    "J4": "LED1 LED2 LED3 LED4 GND", "J5": "AC0 AC1",
    **{f"TP{i}": node for i, node in enumerate("RECT STORE VDRV RX TX GND 3V3 RUN".split(), 1)},
}
PERIPHERALS = {
    "R16": ("BOOT GND", "10k"), "C25": ("NRST GND", "100n"),
    "C39": ("OSC32_IN GND", "10p"), "C40": ("OSC32_OUT GND", "10p"),
    "R25": ("NFC_PWR SDA", "4k7"), "R26": ("NFC_PWR SCL", "4k7"), "R27": ("GPO 3V3", "100k"),
    "C30": ("AC0 AC1", "DNP tune"), "C31": ("NFC_PWR GND", "100n"),
    **{f"R{16+i}": (f"K{i} KEY{i}", "1k") for i in range(2, 5)},
    **{f"C{25+i}": (f"KEY{i} GND", "100n") for i in range(2, 5)},
    **{f"R{20+i}": (f"PWM{i} LED{i}", "10k") for i in range(1, 5)},
}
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
    for line in (SIM / "board_h100.inc").read_text().splitlines():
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


def pin_errors(deck, net):
    errors = []
    for name, expected in TERMINALS.items():
        nodes = expected.split()
        if deck[name][:len(nodes)] != nodes:
            errors.append(f"{name} expected {expected}")
    for name, ref, pins in TRANSISTORS:
        order = "213" if name == "Xq2" else "312"
        nodes = dict(zip(order, deck[name][:3], strict=True))
        for pin, node in nodes.items():
            if node != pins[pin] or net[ref]["pins"][pin] != NODES[node]:
                errors.append(f"{name} {ref}.{pin} wrong node {node}")
    if deck["Vl"] != ["uin", "lnode", "0"] or deck["Dl"] != ["chg", "lnode", "zcharge"]:
        errors.append("D10 current probe or diode polarity")
    if net["D10"]["pins"] != {"1": "U1_IN", "2": "CHARGE"}:
        errors.append("D10 pin assignment")
    if deck["Bchg"][:2] != ["uin", "chg"] or any(net["U1"]["pins"][p] != "U1_IN" for p in "78"):
        errors.append("LT3092 input bypasses R47")
    bridge = net["BR1"]["pins"]
    for index, pair in enumerate(("23", "13", "42", "41"), 1):
        if [bridge[k] for k in pair] != [NODES[k] for k in deck[f"Dbr{index}"][:2]]:
            errors.append(f"BR1 diode {index} pin assignment")
    return errors


def reference_errors(deck, net, base):
    errors = []
    for name, key in VALUES.items():
        if deck[name][2] != "{" + key + "}":
            errors.append(f"{name} not using {key}")
    for name, value in FIXED.items():
        if abs(number(deck[name][2]) - value) > 1e-6 * value:
            errors.append(f"{name} wrong deck constant")
    top, bottom = [number(net[k]["value"]) for k in ("R12", "R13")]
    if abs(number(base["vref"]) - 3.3 * bottom / (top + bottom)) > 1e-6:
        errors.append("VREF disagrees with the fitted receiver divider")
    return errors


def block(path, name):
    return re.search(name + r' = """(.*?)"""', (SIM / path).read_text(), re.S).group(1)


def off(actual, expected, tolerance=1e-3):
    return abs(actual - expected) > tolerance * abs(expected)


def inventory():
    checked = {ref for _, refs, _ in MAP for ref in refs.split()} | {ref for _, ref, _ in TRANSISTORS}
    checked |= set(PARTS) | set(UNPOLARIZED) | set(PINS) | set(SUPERVISOR.values()) | set(CONVERTER) | set(FEEDBACK)
    checked |= {ref for refs, _ in BULK.values() for ref in refs.split()} | {row[0] for row in companion()}
    skipped = {ref for mode, _, refs in MODEL_GROUPS if mode in OUTSIDE_DECK for ref in refs.split()} - checked
    return checked, skipped


def companion():
    rows = [line.split() for line in block("loopback.py", "SENSE").splitlines()]
    return [row for row in rows if re.fullmatch(r"[RC]\d+", row[0] if row else "")]


def inventory_errors(net):
    checked, skipped = inventory()
    interfaces = set(INTERFACES) | set(PERIPHERALS)
    return ([f"{ref} inconsistent coverage outside the decks" for ref in sorted(skipped ^ interfaces)]
            + [f"{ref} is modelled but missing from the schematic" for ref in sorted(checked - set(net))]
            + [f"{ref} is listed as not modelled but missing from the schematic" for ref in sorted(skipped - set(net))]
            + [f"{ref} is neither modelled nor listed as not modelled" for ref in sorted(set(net) - checked - skipped)])


def part_errors(net):
    errors = []
    for ref, mpn in PARTS.items():
        if net[ref]["mpn"] != mpn or ref not in RATED and net[ref]["value"] != NAMES.get(ref, mpn):
            errors.append(f"{ref} model fits {mpn}, schematic has {net[ref]['value']} / {net[ref]['mpn']}")
    for ref, ends in UNPOLARIZED.items():
        if sorted(net[ref]["pins"].values()) != sorted(ends.split()):
            errors.append(f"{ref} ends: expected {ends}")
    for ref, nets in (PINS | INTERFACES).items():
        expected = {str(i): "" if name == "-" else name for i, name in enumerate(nets.split(), 1)}
        if net[ref]["pins"] != expected:
            errors.append(f"{ref} pins: expected {nets}")
    return errors


def peripheral_errors(net):
    errors = []
    for ref, (nodes, value) in PERIPHERALS.items():
        actual = net[ref]["value"]
        matches = actual == value if ref == "C30" else not off(number(actual), number(value))
        if not matches or sorted(net[ref]["pins"].values()) != sorted(nodes.split()):
            errors.append(f"{ref} expected {nodes} {value}")
    for first, nodes in DIVIDERS:
        chain = nodes.split()
        for i, (a, b) in enumerate(zip(chain, chain[1:]), first):
            ref = f"R{i}"
            value = number(net[ref]["value"])
            if set(net[ref]["pins"].values()) != {a, b} or value != number(net[f"R{first}"]["value"]):
                errors.append(f"{ref} not an equal section of {nodes}")
    return errors


def diode_errors(deck, net):
    errors = []
    for ref, (name, anodes, cathode, model, _) in DIODES.items():
        a, k, used = deck[name][:3]
        pins = net[ref]["pins"]
        if used != model or any(pins[p] != NODES[a] for p in anodes) or pins[cathode] != NODES[k]:
            errors.append(f"{ref} polarity or model differs from {name}")
    for name, ref, _ in TRANSISTORS:
        if MODELS[ref] not in deck[name]:
            errors.append(f"{ref} not simulated with {MODELS[ref]}")
    return errors


def model_errors(base):
    errors = [f"{key} differs from the fitted {refs}" for key, (refs, value) in NOMINAL.items() if off(number(base[key]), value)]
    knee = re.search(r"^\.model zcharge .*?\bbv=([\d.]+)", (SIM / "board_h100.inc").read_text(), re.M)
    if off(float(knee.group(1)), *CHARGE_KNEE):
        errors.append("zcharge differs from the fitted D10")
    return errors


def supply_errors(deck, net):
    text = (SIM / "cross_review_power.inc").read_text()
    lines = {row[0]: row[1:] for row in map(str.split, text.splitlines()) if row}
    rows = [[ref, *lines[name][:3]] for name, ref in SUPERVISOR.items()] + companion()
    errors = []
    for ref, a, b, value in rows:
        if {NODES[a], NODES[b]} != set(net[ref]["pins"].values()) or off(number(net[ref]["value"]), number(value)):
            errors.append(f"{ref} differs from its deck row {a} {b} {value}")
    delay = number(re.search(r"tdelay=(\w+)", text).group(1))
    if off(DELAY_OHM * number(net["C3"]["value"]), delay):
        errors.append(f"C3 does not give the modelled delay {delay:g} s")
    for rail, (refs, farads) in BULK.items():
        ends = all(set(net[ref]["pins"].values()) == {rail, "GND"} for ref in refs.split())
        if not ends or off(sum(number(net[ref]["value"]) for ref in refs.split()), farads, 1e-6):
            errors.append(f"{rail} capacitance differs from the modelled {farads:g} F")
    if off(number(re.match(r"[\d.]+[a-z]", deck["Cst"][2]).group()), BULK["STORE"][1], 1e-2):
        errors.append("Cst differs from the STORE capacitance")
    return errors


def converter_errors(net):
    fields = dict(re.findall(r"(\w+): float = ([\d.e-]+)", (SIM / "buck_h100.py").read_text()))
    constants = dict(re.findall(r"(\w+) = ([\d.]+)", (SIM / "buck_h100.cpp").read_text()))
    errors = []
    for table, values in ((CONVERTER, fields), (FEEDBACK, constants)):
        for ref, (key, ends) in table.items():
            if set(net[ref]["pins"].values()) != set(ends.split()) or off(number(net[ref]["value"]), float(values[key])):
                errors.append(f"{ref} differs from {key} in the converter model")
    return errors


def differences(net):
    bad = inventory_errors(net)
    if bad:
        return bad
    base, deck = base_params(), deck_elements()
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
    return (bad + pin_errors(deck, net) + reference_errors(deck, net, base) + part_errors(net) + diode_errors(deck, net)
            + model_errors(base) + peripheral_errors(net) + supply_errors(deck, net) + converter_errors(net))


def main():
    net = json.loads((HERE / "netlist.json").read_text())
    bad = differences(net)
    checked, skipped = inventory()
    for line in bad:
        print("FAIL", line)
    print("LT3092 %s mA" % base_params()["iset"].removesuffix("m"))
    print("%d parts compared with the decks, %d differences" % (len(checked), len(bad)))
    print(f"{len(skipped)} further parts checked against the board interfaces and population")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

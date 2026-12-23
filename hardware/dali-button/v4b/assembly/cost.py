import argparse
import csv
import itertools
import json
import math
import re
from collections import defaultdict
from dataclasses import dataclass, replace
from decimal import Decimal
from pathlib import Path

HERE = Path(__file__).resolve().parent
REV = HERE.parent
D = Decimal
ZERO = D("0")
BATCHES = (2, 5, 10, 20, 50, 100)
MODES = ("Hand", "Economic Basic", "Economic Selected", "Economic Top", "Standard Core", "Standard Selected",
         "Standard SMT", "Standard SMT+THT")
UNITS_PER_PANEL = 4
MIN_PANELS_FAB = 5
MIN_PANELS_ASSEMBLY = 2
PCB_SINGLE_REFERENCE = D("2")
PCB_PANEL_REFERENCE = D("15")
PCB_ADD_SINGLE = D("0.50")
PCB_ADD_PANEL = D("2.50")
STANDARD_PACKING = D("0.50")
STANDARD_LOAD = D("1.53")
ECONOMIC_LOAD = D("3.07")
SMT_JOINT = D("0.0016")
THT_JOINT = D("0.0164")
THT_LABOR = D("3.58")
HAND_MINIMUM = D("0.25")
STANDARD_SIDE = D("33.77")
ECONOMIC_SIDE = D("9.71")
HARD_TO_HAND = {"BR1", "D1", "Q2", "U1", "U4", "U8", "Y1"}
HAND_FIT = {"D8", "U9"}
FIXED = {
    "U4": ("AP63203WU-7", "C780769", "AP63203WU-7"),
    "L1": ("4.7µH", "C19398", "SWPA3015S4R7MT"),
    "R45": ("0Ω", "C21189", "0603WAF0000T5E"),
}


@dataclass(frozen=True)
class Part:
    ref: str
    value: str
    code: str
    mpn: str
    condition: str
    side: str
    package: str
    joints: int
    tht: bool


def read_csv(path):
    with path.open(newline="") as source:
        return list(csv.DictReader(source))


def read_design(placement):
    nets = json.loads((REV / "checks" / "netlist.json").read_text())
    packages = json.loads((REV / "placement" / "parts.json").read_text())
    sides = {p["Designator"]: p["Side"] for p in read_csv(placement)}
    assert set(nets) == set(packages) == set(sides)
    records = []
    for ref in sorted(nets, key=natural_key):
        item, package = nets[ref], packages[ref]
        pads = package["pads"]
        condition = item["variant"] if item["lcsc"] or ref == "C30" else "PCB feature"
        records.append(Part(ref, item["value"], item["lcsc"], item["mpn"], condition,
                            sides[ref], package["footprint"], len(pads), any(p["hole"] for p in pads)))
    return records


def natural_key(reference):
    return tuple(int(x) if x.isdigit() else x for x in re.split(r"(\d+)", reference))


def read_prices():
    prices = {row["Code"]: row for row in read_csv(HERE / "fixed_comparison.csv")}
    for row in read_csv(HERE / "prices.csv"):
        source = row["Estimate source"]
        prices[row["LCSC"]] = {
            "Catalog": row["JLC class"], "Stock": row["Listed stock"],
            "USD reference": row["USD each"],
            "Date": row["JLC snapshot date"], "Source": source, "URL": row["Price URL"],
            "Manufacturer part": row["MPN"], "Separate price tiers USD": row["Separate price tiers USD"],
        }
    return prices


def fixed_option(part):
    value, code, mpn = FIXED[part.ref]
    return replace(part, value=value, code=code, mpn=mpn)


def variant_names():
    for power, nfc, led in itertools.product(("BUCK_ADJ", "BUCK_FIXED"), (False, True), (False, True)):
        yield power + ("+NFC" if nfc else "") + ("+LED" if led else ""), power, nfc, led


def population(design, power, nfc, led):
    tags = {"ALL", "BUCK"}
    tags.update(tag for tag, enabled in (("NFC", nfc), ("LED", led)) if enabled)
    if power == "BUCK_ADJ":
        tags.add("FBADJ")
    parts = [p for p in design if p.condition in tags]
    if power == "BUCK_FIXED":
        parts = [fixed_option(p) if p.ref in FIXED else p for p in parts]
    assert all(p.code and p.joints for p in parts)
    return parts


def write_csv(path, header, rows):
    with path.open("w", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(rows)


def bom_rows(design, prices):
    for part in design:
        row = prices.get(part.code, {})
        if part.code:
            assert row["Manufacturer part"] == part.mpn, part.ref
        source = row.get("Source", "DNP" if part.ref == "C30" else "PCB feature")
        yield (part.ref, part.condition, part.side, part.value, part.mpn, part.code,
               part.package, "THT" if part.tht else "SMT", part.joints, row.get("Catalog", ""),
               row.get("Stock", ""), row.get("USD reference", ""), row.get("Date", ""),
               source, row.get("URL", ""))


def code_groups(parts):
    groups = defaultdict(list)
    for part in parts:
        groups[part.code].append(part)
    return groups


def selected_placement(smt, qty, hand_rate, mode, prices):
    selected = []
    for group in code_groups(smt).values():
        mandatory = any(p.side == "Bottom" or p.ref in HARD_TO_HAND for p in group)
        fee = feeder_fee(mode, prices[group[0].code]["Catalog"])
        factory_cost = fee + SMT_JOINT * qty * sum(p.joints for p in group)
        if mandatory or hand_rate * qty * len(group) > factory_cost:
            selected.extend(group)
    return selected


def mounted_parts(parts, mode, qty, prices, hand_rate):
    parts = [p for p in parts if p.ref not in HAND_FIT]
    smt = [p for p in parts if not p.tht]
    top = [p for p in smt if p.side == "Top"]
    match mode:
        case "Hand":
            return []
        case "Economic Basic":
            return [p for p in top if prices[p.code]["Catalog"] in {"Basic", "Preferred Extended"}]
        case "Economic Selected":
            return selected_placement(top, qty, hand_rate, mode, prices)
        case "Economic Top":
            return top
        case "Standard Core":
            return selected_placement(smt, qty, ZERO, mode, prices)
        case "Standard Selected":
            return selected_placement(smt, qty, hand_rate, mode, prices)
        case "Standard SMT":
            return smt
        case "Standard SMT+THT":
            return parts
    raise ValueError(mode)


def production_qty(mode, target):
    if mode.startswith("Standard"):
        panels = max(MIN_PANELS_ASSEMBLY, math.ceil(target / UNITS_PER_PANEL))
        return panels * UNITS_PER_PANEL, panels, max(panels, MIN_PANELS_FAB)
    return target, target, max(target, 5)


def pcb_budget(mode, fab_qty, panel_price, single_price):
    if mode.startswith("Standard"):
        return panel_price + PCB_ADD_PANEL * (fab_qty - MIN_PANELS_FAB)
    return single_price + PCB_ADD_SINGLE * (fab_qty - 5)


def machine_fees(mode, mounted, prices, qty):
    codes = {p.code for p in mounted}
    manual = [p for p in mounted if p.tht]
    smt = [p for p in mounted if not p.tht]
    place = SMT_JOINT * qty * sum(p.joints for p in smt)
    through = THT_LABOR + THT_JOINT * qty * sum(p.joints for p in manual) if manual else ZERO
    feeders = sum(feeder_fee(mode, prices[code]["Catalog"]) for code in codes)
    if mode.startswith("Standard"):
        return STANDARD_SIDE, feeders, place, through, STANDARD_PACKING
    if mode.startswith("Economic"):
        return ECONOMIC_SIDE, feeders, place, through, ZERO
    return (ZERO,) * 5


def feeder_fee(mode, catalog):
    if mode.startswith("Standard"):
        return STANDARD_LOAD
    return ECONOMIC_LOAD if catalog == "Extended" else ZERO


def value(part, prices):
    if prices[part.code]["Source"] == "Separate":
        return ZERO
    return D(prices[part.code]["USD reference"])


def separate_material_lot(parts, qty, prices):
    total = ZERO
    for code, group in code_groups(parts).items():
        row = prices[code]
        if row["Source"] == "Separate":
            count = qty * len(group)
            tiers = dict(item.split(":") for item in row["Separate price tiers USD"].split())
            price_break = max(int(number) for number in tiers if int(number) <= count)
            total += count * D(tiers[str(price_break)])
    return total


def shortage_notes(parts, mounted, qty, prices):
    assembled = {p.ref for p in mounted}
    flags = []
    for code, group in sorted(code_groups(parts).items()):
        row = prices[code]
        if row["Source"] == "Separate":
            flags.append(code + " separately purchased and quoted")
            if int(row["Stock"]) < qty * len(group):
                flags.append(code + " separate supply needed")
            continue
        is_factory = any(p.ref in assembled for p in group)
        stock = row["Stock"].replace(",", "")
        if stock and int(stock) < qty * len(group):
            flags.append(code + (" factory" if is_factory else " hand source needed"))
        elif not stock:
            flags.append(code + " check JLC stock" if is_factory else code + " verify loose stock")
    return "; ".join(flags)


def refs(parts):
    return " ".join(sorted((p.ref for p in parts), key=natural_key))


def cost_row(label, mode, target, parts, mounted, prices, opts):
    qty, units_assembled, fab_qty = production_qty(mode, target)
    parts_each = sum(value(p, prices) for p in parts)
    installed_each = sum(value(p, prices) for p in mounted)
    hand = [p for p in parts if p not in mounted]
    fixed, feeder, smt, tht, packing = machine_fees(mode, mounted, prices, qty)
    bare = pcb_budget(mode, fab_qty, opts.panel_pcb, opts.single_pcb)
    tooling = opts.standard_tooling if mode.startswith("Standard") else ZERO
    labor = opts.hand_rate * len(hand) * qty
    cash = (parts_each * qty) + fixed + feeder + smt + tht + packing + bare + tooling
    notes = shortage_notes(parts, mounted, qty, prices)
    separate = separate_material_lot(parts, qty, prices)
    return (label, mode, target, qty, units_assembled, fab_qty,
            sum(p.side == "Top" for p in mounted), sum(p.side == "Bottom" for p in mounted),
            sum(p.tht for p in mounted), len(hand), len({p.code for p in mounted}),
            f"{parts_each:.4f}", f"{installed_each * qty:.2f}", f"{(parts_each - installed_each) * qty:.2f}",
            f"{bare:.2f}", f"{fixed:.2f}", f"{feeder:.2f}", f"{smt:.2f}", f"{tht:.2f}",
            f"{packing:.2f}", f"{tooling:.2f}", f"{cash:.2f}", f"{cash / qty:.2f}", f"{cash / target:.2f}",
            f"{labor:.2f}", f"{(cash + labor) / qty:.2f}", f"{(cash + labor) / target:.2f}", notes,
            f"{separate:.2f}", f"{cash + separate:.2f}", f"{cash + separate + labor:.2f}")


def included_modes(target):
    return [m for m in MODES if not (target > 50 and m.startswith("Economic"))]


def estimates(design, prices, options):
    for label, power, nfc, led in variant_names():
        parts = population(design, power, nfc, led)
        for target in options.batches:
            for mode in included_modes(target):
                qty, _, _ = production_qty(mode, target)
                installed = mounted_parts(parts, mode, qty, prices, options.hand_rate)
                fitted_refs = {part.ref for part in parts}
                off = [p for p in design if p.ref not in fitted_refs]
                yield (cost_row(label, mode, target, parts, installed, prices, options),
                       (label, mode, target, qty, refs(installed),
                        refs(p for p in parts if p not in installed),
                        refs(p for p in off if p.condition != "PCB feature")))


def parse_args():
    parser = argparse.ArgumentParser(description="Build V4B BOM and planning estimates, without connecting to a supplier.")
    parser.add_argument("--batches", type=int, nargs="+", default=BATCHES)
    parser.add_argument("--hand-rate", type=D, default=HAND_MINIMUM, help="USD per hand-fitted device")
    parser.add_argument("--single-pcb", type=D, default=PCB_SINGLE_REFERENCE, help="USD budget for first five loose PCBs")
    parser.add_argument("--panel-pcb", type=D, default=PCB_PANEL_REFERENCE, help="USD budget for first five panels")
    parser.add_argument("--standard-tooling", type=D, default=ZERO, help="USD per Standard order, if a fixture is quoted")
    parser.add_argument("--placement", type=Path, default=REV / "placement" / "placement.csv")
    parser.add_argument("--output", type=Path, default=HERE)
    args = parser.parse_args()
    if any(n < 2 or n > 100 for n in args.batches):
        parser.error("batch size must be 2–100 for the included fee tiers")
    if any(amount < ZERO for amount in (args.hand_rate, args.single_pcb, args.panel_pcb, args.standard_tooling)):
        parser.error("costs must be nonnegative")
    return args


def main():
    opts = parse_args()
    prices, design = read_prices(), read_design(opts.placement)
    results = list(estimates(design, prices, opts))
    opts.output.mkdir(parents=True, exist_ok=True)
    write_csv(opts.output / "bom.csv", ("Reference", "Population", "Side", "Value", "MPN", "LCSC",
              "PCB footprint", "Mount", "Pads", "Catalog", "Stock snapshot", "USD reference",
              "Snapshot date", "Source", "Part source"), bom_rows(design, prices))
    write_csv(opts.output / "cost.csv", ("Variant", "Plan", "Target boards", "Finished boards",
              "PCBA units (panels for Standard)", "Fab units (panels for Standard)", "Top factory placements",
              "Bottom factory placements", "Factory THT (within top)", "Hand placements per board",
              "Factory unique codes", "Material USD per board", "Factory material lot USD",
              "Hand material lot USD", "Bare PCB allowance USD", "Setup and stencil USD", "Feeders USD",
              "SMT joint fees USD", "THT fees USD", "Packing USD", "Fixture allowance USD",
              "Lot cash USD", "Cash USD per finished board", "Cash USD per target board",
              "Hand labor lot USD", "Cash + labor USD per finished board",
              "Cash + labor USD per target board", "Stock checks", "Separate material lot USD",
              "Lot cash incl separate material USD", "Lot cash + labor incl separate material USD"),
              (cost for cost, _ in results))
    write_csv(opts.output / "allocation.csv", ("Variant", "Plan", "Target boards", "Finished boards",
              "Factory fit", "Hand fit", "DNP"), (allocation for _, allocation in results))


if __name__ == "__main__":
    main()

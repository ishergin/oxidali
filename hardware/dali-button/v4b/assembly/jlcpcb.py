import argparse
from collections import defaultdict
import csv
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

from shapely import STRtree

ROOT = Path(__file__).resolve().parents[1]
FAB = ROOT / "fabrication"
PASTE = "Gerber_TopPasteMaskLayer.GTP"
PREFIX = "DB4B-113-"
sys.path.insert(0, str(ROOT / "checks"))
import copper
import gbr
import release_files
import verify


def rows(path):
    with path.open(encoding="utf-8", newline="") as stream:
        return list(csv.DictReader(stream))


def comments(parts):
    devices, names = {}, {}
    pcb, = (ROOT / "Dali_Button_V4B/pcb").glob("*.epcb2")
    for item in release_files.attributes(pcb, devices):
        if item.get("Designator") not in parts:
            continue
        fields = devices[item["Device"]] | item
        name = fields["Name"]
        names[item["Designator"]] = fields[name[2:-1]] if name.startswith("={") else name
    return names


def order_rows():
    parts = {p["Reference"]: p for p in rows(ROOT / "assembly/bom.csv") if p["LCSC"]}
    names = comments(parts)
    groups = defaultdict(list)
    for ref, p in parts.items():
        fp = p["PCB footprint"]
        groups[names[ref], fp, p["LCSC"], p["MPN"]].append(ref)
    bom = [(value, ",".join(refs), fp, code, mpn, len(refs))
           for (value, fp, code, mpn), refs in groups.items()]
    cpl = [(p["Designator"], p["X mm"], p["Y mm"], p["Side"], p["Rotation"])
           for p in rows(ROOT / "placement/placement.csv") if p["Designator"] in parts]
    if len(parts) != 113 or len(bom) != 63 or len(cpl) != 113 or {r[0] for r in cpl} != parts.keys():
        raise ValueError("Unexpected full assembly population")
    return parts, bom, cpl


def check_paste(parts, pads):
    smt = {r for r, p in parts.items() if p["Mount"] == "SMT"}
    if parts.keys() - smt != {"C2", "F1", "RV1"}:
        raise ValueError("Unexpected through-hole set")
    expected = {key for key, _, _, _ in pads if key.split(".")[0] in smt}
    tree = STRtree([pad for _, _, _, pad in pads])
    found = []
    for _, shape, _ in gbr.read(FAB / PASTE):
        index, = tree.query(shape.centroid, predicate="within")
        found.append(pads[index][0])
    if len(found) != 305 or len(set(found)) != 305 or set(found) != expected:
        raise ValueError("The paste openings do not match the 110 SMT parts")


def write_order(folder, bom, cpl):
    with (folder / (PREFIX + "BOM.csv")).open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["Comment", "Designator", "Footprint", "LCSC Part #", "Manufacturer Part", "Quantity"])
        writer.writerows(bom)
    with (folder / (PREFIX + "CPL.csv")).open("w", encoding="ascii", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
        writer.writerows(cpl)
    with ZipFile(folder / (PREFIX + "Gerber.zip"), "x") as job:
        for name in sorted(release_files.MANIFEST["gerber_sha256"]):
            info = ZipInfo(name)
            info.external_attr = 0o100644 << 16
            job.writestr(info, (FAB / name).read_bytes(), compress_type=ZIP_DEFLATED)


def export(dest):
    release_files.verify()
    docs, board = copper.read_board()
    pads = list(copper.read_pads(docs, board))
    verify.placement(board, pads)
    parts, bom, cpl = order_rows()
    check_paste(parts, pads)
    with TemporaryDirectory(dir=dest.parent) as temp:
        folder = Path(temp) / "order"
        folder.mkdir()
        write_order(folder, bom, cpl)
        if dest.exists():
            raise FileExistsError(dest)
        folder.rename(dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Build the 113-part DB4B order including U9.")
    parser.add_argument("destination", type=Path, help="New directory for Gerber ZIP, BOM and CPL")
    export(parser.parse_args().destination)

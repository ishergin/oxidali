import csv
import hashlib
import json
from pathlib import Path
import sys
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "Dali_Button_V4B"
MANIFEST = json.loads((ROOT / "checks/easyeda.json").read_text())
FILES = MANIFEST["sha256"]


def attributes(path, devices):
    components = {}
    for line in path.read_text().splitlines():
        header, content = line.split("||", 1)
        kind = json.loads(header)["type"]
        if not content.rstrip("|") or kind not in {"DOCHEAD", "META", "COMPONENT", "ATTR"}:
            continue
        v = json.loads(content.rstrip("|"))
        if kind == "DOCHEAD":
            doc = v
        elif kind == "META" and doc["docType"] == "DEVICE":
            devices[doc["uuid"]] = v["attributes"]
        elif kind == "COMPONENT":
            components.setdefault(json.loads(header)["id"], {}).update(v.get("attrs") or {})
        elif kind == "ATTR":
            components.setdefault(v.get("parentId"), {})[v["key"]] = v.get("value")
    return list(components.values())


def check_parts(extension, bom):
    devices, items = {}, []
    for path in sorted(PROJECT.rglob("*." + extension)):
        items.extend(attributes(path, devices))
    found = [item for item in items if item.get("Designator") in bom]
    assert len(found) == len(bom) and {v["Designator"] for v in found} == set(bom)
    for item in found:
        ref = item["Designator"]
        fields = devices.get(item.get("Device"), {}) | {k: v for k, v in item.items() if v is not None}
        assert fields["Add into BOM"] == ("yes" if bom[ref]["LCSC"] else "no"), (extension, ref)
        for key, col in [("Manufacturer Part", "MPN"), ("LCSC Part #", "LCSC"), ("Value", "Value")]:
            value = fields.get(key)
            if key == "Value" and not value and fields.get("Name") == "={Manufacturer Part}":
                continue
            assert (value or "") == bom[ref][col], (extension, ref, key, value, bom[ref][col])
    print(extension, len(found), "designators checked against BOM")


def verify():
    with (ROOT / "assembly/bom.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    bom = {r["Reference"]: r for r in rows}
    assert len(bom) == len(rows) == 127
    for name, digest in FILES.items():
        assert hashlib.sha256((ROOT / name).read_bytes()).hexdigest() == digest, name
    for name, digest in MANIFEST["gerber_sha256"].items():
        assert hashlib.sha256((ROOT / "fabrication" / name).read_bytes()).hexdigest() == digest, name
    for ext in ("esch2", "epcb2"):
        check_parts(ext, bom)


def pack():
    target = PROJECT.with_suffix(".zip")
    temp = target.with_suffix(".tmp.zip")
    with ZipFile(temp, "w", ZIP_DEFLATED) as archive:
        for name in FILES:
            archive.write(ROOT / name, name)
    with ZipFile(temp) as archive:
        assert set(archive.namelist()) == set(FILES)
        for name in FILES:
            assert archive.read(name) == (ROOT / name).read_bytes(), name
    temp.replace(target)


if __name__ == "__main__":
    verify()
    if sys.argv[1:] == ["--pack"]:
        pack()

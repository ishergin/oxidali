"""Replay the selected router and verify the final copper against native EasyEDA data."""

from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def hand_finish(path):
    # Remove kinks at J1 and BR1, land the bootstrap lead on the SW trunk,
    # align two diagonal stitch stubs to the 0.1 mm grid.
    text = path.read_text()
    changes = [
        ("16 17 17 18\nT DA_A 0 3.6 17 18 41 18", "16 18 41 18"),
        (
            "141 18 141 37\nT DA_F 0 3.6 141 37 108 70\nT DA_F 0 3.6 108 70 108 72",
            "141 18 141 38\nT DA_F 0 3.6 141 38 108 71",
        ),
        (
            "316 87 316 101\nT SW 0 3.6 316 101 308 109\nT SW 0 3.6 308 109 303 109\nT SW 0 3.6 303 109 300 112",
            "316 87 316 112",
        ),
        ("83 215.5 74 216", "83 216 74 216"),
        ("67 193.5 58 194", "67 194 58 194"),
    ]
    for a, b in changes:
        assert text.count(a) == 1, a
        text = text.replace(a, b)
    for line in text.splitlines():
        kind, net, *coords = line.split()
        yield (kind, net, *map(float, coords))


def native():
    pcb = next((HERE.parent / "Dali_Button_V4A/pcb").glob("*.epcb2"))

    def x(v):
        return round(v * 0.254, 4)

    def y(v):
        return round(315 - v * 0.254, 4)

    for line in pcb.read_text().splitlines():
        h, b = map(json.loads, line.rstrip("|").split("||", 1))
        if h["type"] == "DOCHEAD":
            doc = b["docType"]
        if doc != "PCB":
            continue
        if h["type"] == "LINE" and b["layerId"] in (1, 2, 15, 16):
            yield (
                "T",
                b["netName"],
                b["layerId"] - 1,
                x(b["width"]),
                x(b["startX"]),
                y(b["startY"]),
                x(b["endX"]),
                y(b["endY"]),
            )
        elif h["type"] == "VIA":
            yield ("V", b["netName"], x(b["centerX"]), y(b["centerY"]))


def run(work):
    subprocess.run(
        ["c++", "-std=c++17", "-O3", HERE / "solve.cpp", "-o", work / "router"],
        check=True,
    )
    with (HERE / "pads").open() as src:
        log = subprocess.run(
            [work / "router"],
            stdin=src,
            stderr=subprocess.PIPE,
            cwd=work,
            check=True,
            text=True,
        )
    print("Last round, paths and conflicts:", log.stderr.splitlines()[-1])
    (work / "routes").rename(work / "raw")
    for name in ("stitch", "smooth"):
        subprocess.run(
            [sys.executable, HERE / (name + ".py")],
            cwd=work,
            check=True,
            stdout=subprocess.PIPE,
        )
    a, b = Counter(hand_finish(work / "routes")), Counter(native())
    assert a == b, ((a - b).most_common(5), (b - a).most_common(5))
    print(sum(a.values()), "track and via records match EasyEDA. No CAD files written.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))

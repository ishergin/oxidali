import hashlib
import itertools
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "placement"))
import place

DIGEST = "c1a6dd9463514576097969bba9278d6f958966f75fae66477fa0e854f54f2dd0"


def pad_nets():
    pads, _ = place.layout(*place.load())
    source = (HERE / "pads").read_text().splitlines()
    if len(pads) != len(source):
        raise ValueError("Pad count changed")
    for pad, line in zip(pads, source):
        net, x, y, w, h, layer, ref = line.split()
        a, b, c, d = pad["box"]
        geom = [(a + c) / 2, (b + d) / 2, c - a, d - b]
        actual = [float(k) for k in (x, y, w, h)]
        side = {"Both": 1, "Top": 0, "Bottom": -1}[pad["side"]]
        expected = pad["net"] or "NC" + pad["des"] + pad["n"]
        if (net, ref, int(layer)) != (expected, pad["des"], side):
            raise ValueError(f"Changed pin assignment at {ref} on {net}")
        if max(abs(i - j) for i, j in zip(actual, geom)) > 0.001:
            raise ValueError(f"Changed pad geometry at {ref} on {net}")
        yield net


def route(tmp):
    nets = sorted(set(pad_nets()))
    with (tmp / "gaps").open("w") as table:
        for a, b in itertools.combinations(nets, 2):
            if place.required(a, b) > place.LOW:
                print(a, b, 10 * place.required(a, b) + 0.65, file=table)
    base = HERE / "solve.cpp"
    (tmp / "solve.cpp").write_bytes(base.read_bytes())
    subprocess.run(["patch", "-s", "solve.cpp", str(HERE / "solve.patch")], cwd=tmp, check=True)
    subprocess.run(["clang++", "-std=c++17", "-O3", "solve.cpp", "-o", "solve"], cwd=tmp, check=True)
    with (HERE / "pads").open() as pads:
        subprocess.run(["./solve"], stdin=pads, cwd=tmp, check=True)
    return (tmp / "routes").read_bytes()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        data = route(Path(directory))
        if hashlib.sha256(data).hexdigest() != DIGEST:
            raise SystemExit("Route mismatch")
        sys.stdout.buffer.write(data)

import argparse
import csv
import json
from pathlib import Path

import numpy as np


def reduce_wave(path):
    wave = np.loadtxt(path, delimiter=",", skiprows=1)
    bounds = np.r_[np.linspace(0, 1, 501), np.linspace(1.01, 5, 400), np.linspace(5.1, 220, 2150)]
    indices = list(np.searchsorted(wave[:, 0], bounds).clip(0, len(wave) - 1))
    for col in wave.T[1:]:
        indices.extend([col.argmin(), col.argmax()])
    return np.round(wave[np.unique(indices)], 6).tolist()


def dataset(folder):
    results = {}
    with (folder / "scope.csv").open() as stream:
        for row in csv.DictReader(stream):
            key = "-".join(row[k] for k in ("source", "ohms", "variant"))
            results[key] = dict(row=row, samples=reduce_wave(folder / (key + ".csv")))
    assert len(results) == 24
    return results


def render(folder, destination):
    data = json.dumps(dataset(folder), allow_nan=False, separators=(",", ":"))
    template = Path(__file__).with_name("pulse_view.html").read_text()
    destination.write_text(template.replace('"__WAVES__"', data))


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("source", type=Path)
    cli.add_argument("destination", type=Path)
    args = cli.parse_args()
    render(args.source, args.destination)

import csv
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import numpy as np


def binary(raw):
    header, data = raw.read_bytes().split(b"Binary:\n", 1)
    fields = [line.split()[1] for line in header.decode().split("Variables:\n")[1].splitlines() if line.strip()]
    if not fields or fields[0] != "time" or len(fields) != len(set(fields)) or not data:
        raise ValueError("Empty or ambiguous waveform")
    samples = np.frombuffer(data, dtype="=f8").reshape(-1, len(fields))
    if not np.isfinite(samples).all() or not np.all(np.diff(samples[:, 0]) >= 0):
        raise ValueError("Invalid transient waveform")
    return dict(zip(fields, samples.T))


def simulate(params, deck, vectors, end, step):
    settings = ".param " + " ".join(f"{k}={v}" for k, v in params.items())
    save = ".save " + " ".join(vectors)
    text = f"DB4B\n{settings}\n{deck}\n{save}\n.tran {step} {end} 0 {step} uic\n.end\n"
    with TemporaryDirectory(prefix="db4b-") as directory:
        root = Path(directory)
        path, raw = root / "run.cir", root / "run.raw"
        path.write_text(text)
        result = subprocess.run(["ngspice", "-n", "-b", "-r", raw, path], capture_output=True, text=True, timeout=900)
        if result.returncode or "aborted" in result.stderr or not raw.exists():
            raise RuntimeError(result.stderr[-750:] + result.stdout[-250:])
        traces = binary(raw)
    missing = {k.lower() for k in vectors} - set(traces)
    if missing:
        raise ValueError(f"Missing vectors {missing}")
    if traces["time"][-1] < end - 1e-11:
        raise ValueError("Truncated run")
    return traces


def cross(t, v, level):
    idx = np.flatnonzero(np.diff(v >= level))
    times = t[idx] + (level - v[idx]) * (t[idx + 1] - t[idx]) / (v[idx + 1] - v[idx])
    return times, v[idx + 1] > v[idx]


def save(name, rows):
    path = Path(__file__).with_name(name + ".csv")
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def sweep(execute, cases, jobs):
    with ThreadPoolExecutor(jobs) as pool:
        return list(pool.map(execute, cases))

import base64
import csv
import gzip
import json
from pathlib import Path

import numpy as np
import plug

LABELS = {
    "normal": "Button press",
    "master": "Two masters",
    "clash": "Invalid bus pulse",
    "short": "12 µs interruption",
    "long": "64 µs interruption",
    "low": "Cold + weak supply",
    "hot": "Two masters + heat",
    "retry": "Warm immediate retry",
    "droop": "Cold deferred retry",
}
SIGNALS = {
    "line": "J1 · bus",
    "peer": "Other TX",
    "rxo": "PA0 · RX",
    "pa1": "PA1 · TX",
    "g": "Q1 · gate",
    "s1": "U6 · DRV",
    "k1": "K1 · key",
    "store": "C2 · STORE",
    "vdrive": "U5 · VDRV",
    "rail": "U4 · 3V3",
    "draw": "J1 · current",
    "ninp": "U7 · IN+",
    "ref": "U7 · REF",
    "adc": "PA2 · ADC",
    "run": "RUN",
    "remote": "Line tap",
    "vbus": "J1 · bus",
    "sense": "Remote RX",
    "rect": "RECT",
}


def simplify(t, y, epsilon):
    idx = np.arange(len(y))
    while len(idx) > 2:
        left, mid, right = idx[:-2:2], idx[1:-1:2], idx[2::2]
        part = (t[mid] - t[left]) / np.maximum(t[right] - t[left], 1e-16)
        deviation = abs(y[mid] - y[left] - part * (y[right] - y[left]))
        keep = np.ones(len(idx), dtype=bool)
        keep[1:-1:2] = deviation > epsilon
        if keep.all():
            break
        idx = idx[keep]
    return idx


def channel(w, key):
    t = w["time"]
    current = key == "draw"
    y = w[f"v({key})"] * (1000 if current else 1)
    idx = simplify(t, y, 0.001 if current else 0.00015)
    times = np.rint(t[idx] * 1e14).astype(np.int64)
    values = np.rint(y[idx] * 10000).astype(np.int64)
    error = np.max(abs(y - np.interp(t, times / 1e14, values / 10000)))
    return dict(
        id=key,
        label=SIGNALS[key],
        unit="mA" if current else "V",
        data=np.column_stack([times, values]).ravel().tolist(),
        error=round(float(error), 5),
        lo=round(float(min(y)), 3),
        hi=round(float(max(y)), 3),
    )


def register_trace(records, event, label, scale, unit):
    from loopback import END

    points = [0, 0]
    for row in records:
        kind = row["event"]
        if kind != event and kind != "boot":
            continue
        tick = int(row["time_us"]) * 10**8
        value = (int(event == "capture") if kind == "boot" else int(row["value"])) * scale
        if value != points[-1]:
            points.extend((tick, points[-1], tick, value))
    points.extend((END * 10**8, points[-1]))
    return dict(id=event + "_code", label=label, unit=unit, data=points,
                error=0, lo=0, hi=max(points[1::2]) / 10000)


def encode(w, keys, extra=()):
    channels = [channel(w, k) for k in keys] + list(extra)
    raw = json.dumps(channels, separators=(",", ":")).encode()
    return base64.b64encode(gzip.compress(raw, compresslevel=6, mtime=0)).decode()


def example(path, row):
    name = row["case"]
    with (path / f"{name}.csv").open() as f:
        records = list(csv.DictReader(f))
        events = [r for r in records if r["event"] in ("observer", "state", "boot")]
    with np.load(path / f"{name}.npz") as w:
        registers = [register_trace(records, "adc", "STORE · MCU", 10, "V"),
                     register_trace(records, "capture", "TIM2 · RX", 10000, "bit")]
        packed = encode(w, list(SIGNALS)[:15], registers)
    return dict(**row, name=LABELS[name], events=events, packed=packed)


def contact():
    w = plug.trace(plug.Line(), step=1e-9)
    packed = encode(w, ["vbus", "remote", "sense", "rect", "draw"])
    return dict(case="plug", name="Live connection", bus_v="16", temp_c="25", polarity="1", events=[], packed=packed)


def export(folder):
    with (folder / "loopback.csv").open() as stream:
        data = [example(folder, x) for x in csv.DictReader(stream)]
    report = Path(__file__).with_name("scope_template.html").read_text()
    body = json.dumps(data + [contact()], separators=(",", ":"))
    (folder / "scope.html").write_text(report.replace("__SWEEPS__", body))

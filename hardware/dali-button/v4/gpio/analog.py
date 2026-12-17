"""Timestamped offline replay through two physical interface equivalents."""

from pathlib import Path
import sys
import re

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "checks"))
from tx import deck, spice


def stage(events):
    result = ["Vio source 0 PWL(0 0"]
    old = 0
    for t, pin in events:
        if pin != old:
            result.append(f"+ {t}u {5 * old} {t + 0.02}u {5 * pin}")
            old = pin
    return "\n".join(result) + ")"


def timestamps(log):
    t0 = log[0] & 65535
    edges = [(2000 + ((v - t0) & 65535), (v >> 16) & 1) for v in log]
    assert all(407 < b[0] - a[0] < 425 for a, b in zip(edges, edges[1:]))
    assert edges[0][1] and not edges[-1][1]
    return edges


def peer():
    return """
RF bus protect2 3.3
CX protect2 0 2.2n
Dpeer protect2 node2 bridge
Mpeer node2 gate2 0 0 FET w=1u l=1u
Rdown gate2 0 100k
Rout gate2 0 3040
Cgs2 gate2 0 {cgs}
Cgd2 gate2 node2 {cgd+ext}
Cds2 node2 0 {cds}
R10p node2 sense 33k
R11p sense 0 3.9k
C16p sense 0 22p
"""


def replay(events, length, work, external, supply=16):
    text = deck(dict(hi=supply)).split("* Independent")[0]
    text = re.sub(r"Vio source 0 .*", stage(events), text)
    text += peer()
    receiver = "sense" if external else "bus"
    text += f""".options method=gear reltol=.0002
.control
tran .5u {length}u
set wr_singlescale
wrdata samples.out v(bus) v({receiver})
quit
.endc
.end
"""
    out = work / "samples.out"
    out.write_text("")
    spice(text, work)
    return crossings(out, 3.3 * 91 / 421 if external else 8, external, supply)


def crossings(out, threshold, external, supply):
    changes = []
    high = True
    lo, hi = 100, 0
    for line in out.read_text().splitlines():
        t, bus, rx = map(float, line.split())
        lo, hi = min(lo, bus), max(hi, bus)
        if high != (rx > threshold):
            high = rx > threshold
            changes.append((round(t * 1e6), high))
    assert 0 < lo < 4.5 and supply - 0.5 < hi < supply + 0.1
    widths = [b[0] - a[0] for a, b in zip(changes, changes[1:])]
    short = [n for n in widths if n < 630]
    print(
        f"ngspice {lo:.3f}..{hi:.3f} V, {len(changes)} edges, "
        f"short intervals {min(short)}..{max(short)} us, threshold {threshold:.4f} V",
        flush=True,
    )
    if not external:
        assert all(400 <= n <= 433 or 800 <= n <= 866 for n in widths), widths
    return changes


def sampled(changes, tick, phase):
    result = []
    level = True
    idx = 0
    for t in range(phase, 290 * tick, tick):
        while idx < len(changes) and changes[idx][0] <= t:
            level = changes[idx][1]
            idx += 1
        result.append("1" if level else "0")
    return "".join(result)

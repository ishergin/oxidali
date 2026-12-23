from pathlib import Path
import sys

import numpy as np

from release_h100 import SHORT_PRESS_EDGES, table, as_table
from transient import cross


def terminal_idle(times, start, last, end):
    if times[0] < start - 1 or len(times) != last+1 or end-times[last] < 2450:
        raise ValueError("truncated or disturbed stop")
    return round(float(end-times[last]), 2)


def inspect(name, wave, start, edges=46):
    t = wave["time"]*1e6
    changes, up = cross(t, wave["v(line)"], 8)
    k = np.searchsorted(changes, start-1)
    idle = terminal_idle(changes[k:], start, edges - 1, t[-1])
    if k < 1 or up[k] or not up[-1]:
        raise ValueError(name)
    gap = changes[k] - changes[k-1]
    broken = name in ("clash","retry","droop")
    width = changes[k-1] - changes[k-2] if broken else 0
    if broken and not 1200 <= width <= 1400:
        raise ValueError("break duration")
    lo, hi = (4000,4600) if name == "clash" else (16300,17700)
    constrained = broken or name in ("master","hot")
    if (constrained and not lo <= gap <= hi) or (not constrained and gap < 13500):
        raise ValueError((name, gap))
    return dict(name=name, break_us=round(width,2), wait_us=round(gap,2), final_idle_us=idle)


def check(root):
    for row in table(root/"loop/loopback.csv",9):
        with np.load(root/"loop"/(row["case"]+".npz")) as w:
            yield inspect(row["case"], w, float(row["last_us"]))
    for profile in ("normal","low"):
        folder = root/"arm2"/profile
        start = float(table(folder/"edges.csv",SHORT_PRESS_EDGES)[0]["time_us"])
        with np.load(folder/"analog.npz") as w:
            yield inspect("arm_"+profile, w, start, SHORT_PRESS_EDGES)


if __name__ == "__main__":
    root = Path(sys.argv[1])
    as_table(root/"gaps.csv", list(check(root)))

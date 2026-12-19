from itertools import product
import numpy as np

from plug import Line, trace
from transient import cross, save, sweep


def spans(t, current, level):
    edges = cross(t, current, level)[0]
    limits = np.r_[t[0], edges, t[-1]]
    pairs = limits[int(current[0] < level) :]
    pairs = pairs[: len(pairs) // 2 * 2].reshape(-1, 2)
    if not pairs.size:
        return {}
    durations = pairs[:, 1] - pairs[:, 0]
    return {
        f"{name}_{level}ma_ns": v
        for name, v in [("longest", max(durations)), ("total", sum(durations)), ("last", pairs[-1, 1])]
    }


def measure(case):
    volts, ns, step = case
    w = trace(Line(v=volts, ns=ns), step=step * 1e-9)
    t = (w["time"] - 1e-6) * 1e9
    current = w["v(draw)"] * 1000
    t, current = t[t >= 0], current[t >= 0]
    width = cross(t, current, max(current) / 2)[0]
    return dict(
        case=f"plug_{volts}_{ns}_{step}",
        bus_v=volts,
        contact_ns=ns,
        step_ns=step,
        peak_ma=max(current),
        peak_time_ns=t[np.argmax(current)],
        first_fwhm_ns=width[1] - width[0],
        charge_nc=np.trapezoid(current, t) * 0.001,
        **spans(t, current, 2),
        **spans(t, current, 3),
    )


if __name__ == "__main__":
    save("contact_current", sweep(measure, product([9.5, 16, 22.5], [5, 50, 1000], [0.5, 0.25]), 3))

from itertools import product

import numpy as np
import run
from fault_screen import restore_stim
from linked_tx import Trial, CORNERS, analog, device_values, power_params
from transient import save, simulate, sweep


def stress(case):
    temperature, sign, rms, warm = case
    trial = Trial(CORNERS[0], "adj", temperature, 16, 13 if warm else 0)
    params = run.BASE | power_params(f"adj_{run.R2}r") | device_values(trial)
    params.update(vcb0=9 if warm else 0, vbuf0=5 if warm else 0)
    stim = restore_stim(sign, 16, warm, rms, 0.065)
    deck = analog(warm) + stim + f".temp {temperature}\n" + run.OPTS
    w = simulate(params, deck, ["v(n)", "v(ninp)", "v(rail)"], 0.045, 2e-6)
    v = w["v(n)"]
    inside = w["v(ninp)"]
    return dict(
        case=f"ac_{rms}_{temperature}_{sign}_{int(warm)}",
        temp_c=temperature,
        sign=sign,
        rms_v=rms,
        warm=int(warm),
        vin_n_min_v=min(v),
        vin_n_max_v=max(v),
        rx_unclamped_min_v=min(inside),
        rx_unclamped_max_v=max(inside),
        negative_ua=max(0, -0.3 - min(v)) * 1e6 / 9900,
        positive_ua=max(0, max(v) - 6) * 1e6 / 9900,
        over_rail_v=np.max(inside - w["v(rail)"]),
    )


if __name__ == "__main__":
    save("clamp", sweep(stress, product([-20, 25, 85], [-1, 1], [230, 253], [False, True]), 3))

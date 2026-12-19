from itertools import product

import inrush_screen as port
import power_sweep as power
from run import R2, BUDGET_MA, HERE
from transient import save, sweep

RESISTORS = (180, 130, R2)


def stressed_current(r2, temp, direction):
    delta = abs(temp - 25)
    rset = 24900 * (1 + direction * 0.001) * (1 + direction * 25e-6 * delta)
    rout = r2 * (1 - direction * 0.01) * (1 - direction * 100e-6 * delta)
    ref = (10 + direction * 0.2) * 1e-6
    offset = direction * 0.0064
    return ref + (ref * rset + offset) / rout


def terminal_case(args):
    resistance, temp, ramp, state, sign, volts = args
    label = f"{resistance}r_{temp}c_{ramp}us_{state}_{sign}_{volts}v"
    profile = port.PROFILES["upper"]
    params = dict(port.parameters(profile, sign, state != "cold"), rsource=3, ilim=1000)
    params["iset"] = stressed_current(resistance, temp, 1)
    board = port.protection_model((HERE / "board.inc").read_text(), profile)
    source, start = port.power_source(ramp * 1e-6, state, sign, volts)
    end = start + 0.070
    checks = port.startup_metrics(start, end, ramp * 1e-6, 2e-6, state == "cold")
    checks += f".meas tran late max v(draw) from={start + 0.001} to={end}\n"
    checks += f".meas tran charging avg v(draw) from={end - 0.005} to={end}\n"
    net = board + source + checks + f".temp {temp}\n"
    return label, params, net


def startup(args):
    resistance, temp, ramp, state, sign, volts = args
    case = terminal_case(args)
    metrics = {k: float(v) for _, k, v in port.execute(case)}
    assert metrics["kcl_error"] < 1e-6
    peak = 1000 * metrics["j1_peak"]
    return dict(
        case=case[0],
        r2=resistance,
        temp_c=temp,
        ramp_us=ramp,
        state=state,
        polarity=sign,
        bus_v=volts,
        min_set_ma=stressed_current(resistance, temp, -1) * 1000,
        max_set_ma=case[1]["iset"] * 1000,
        edge_ma=1000 * metrics["edge_peak"],
        late_ma=1000 * metrics["late"],
        charging_ma=1000 * metrics["charging"],
        peak_ma=peak,
        headroom_ma=BUDGET_MA - peak,
    )


def traffic(args):
    resistance, variant, load = args
    event = power.Scenario("mixed", 9.5, load, 0.50, 64, 0.1, False, True, tx_every=28)
    label, params, body = power.energy_case(power.storage_model(), variant, resistance, event, 2200, 88)
    interval = f"from={power.START} to={power.START + event.frames * event.period}"
    body += f".meas tran rail_rx_min min v(rail) {interval}\n.meas tran enable_rx_min min v(run) {interval}\n"
    metrics = {k: float(v) for _, k, v in power.execute((label, params, body))}
    currents = [power.lt_current(resistance, corner) * 1e3 for corner in ("minimum", "nominal", "maximum")]
    return dict(
        case=f"{label}_{load}",
        r2=resistance,
        buck=variant,
        load_ma=load,
        min_ma=currents[0],
        nominal_ma=currents[1],
        max_ma=currents[2],
        headroom_ma=BUDGET_MA - currents[2],
        rail_rx_min=metrics["rail_rx_min"],
        run_rx_min=metrics["enable_rx_min"],
        run_outage_min=metrics["run_min"],
        store_outage_min=metrics["store_min"],
    )


def scenarios():
    yield from product(RESISTORS, [-20, 25, 85], [30, 50], ["cold", "warm5ms"], [-1, 1], [22.5])
    yield from product([R2], [-20, 25, 85], [30], ["cold", "warm5ms"], [-1, 1], [9.5, 16])
    yield from product([R2], [-20, 25, 85], [10], ["cold", "warm5ms"], [-1, 1], [22.5])


if __name__ == "__main__":
    save("current_budget", sweep(startup, scenarios(), 3))
    save("current_traffic", sweep(traffic, product(RESISTORS, power.VARIANTS, [0.30, 0.60, 0.80, 1.0]), 3))

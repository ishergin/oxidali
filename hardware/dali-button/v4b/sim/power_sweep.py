import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from dataclasses import dataclass
from itertools import product
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
from cross_review import BASE, HERE, OPTS, bus, drv, power_params
from netlist import swap


HALF = 1 / 2400
SETTLE = 0.014
PACKET = (1, *(int(bit) for bit in f"{0xA55A81:024b}"))
START = 1.2
VARIANTS = ("fixed", "adjustable")
CURRENT_RESISTORS = (150, 160, 165)
PULLDOWNS = (2200, 3300, 4700, 6800)


@dataclass(frozen=True)
class Scenario:
    name: str
    voltage: float
    load: float
    efficiency: float
    frames: int
    outage: float
    transmit: bool
    weak: bool = False
    settle: float = SETTLE
    tx_every: int = 0

    @property
    def period(self):
        return len(PACKET) * 2 * HALF + self.settle


SCENARIOS = (
    Scenario("rx_dense", 10, 1, 0.65, 32, 0.04, False),
    Scenario("tx_burst", 10, 1, 0.65, 12, 0.04, True),
    Scenario("tx_sustained", 10, 1, 0.65, 114, 0.04, True),
    Scenario("tx_weak", 9.5, 1, 0.50, 114, 0.10, True, True),
    Scenario("tx_light_weak", 9.5, 0.6, 0.50, 114, 0.10, True, True),
    Scenario("rx_heavy_outage", 9.5, 1.8, 0.50, 32, 0.20, False, True),
    Scenario("tx_typical_bus", 16, 1.8, 0.65, 114, 0.10, True),
)


def lt_current(resistor, corner):
    if corner == "maximum":
        return 10.2e-6 + (10.2e-6 * 24900 * 1.001 + .004) / (resistor * .99)
    if corner == "minimum":
        return 9.8e-6 + (9.8e-6 * 24900 * .999 - .004) / (resistor * 1.01)
    return 10e-6 * (1 + 24900 / resistor)


def frame_edges():
    levels = [level for bit in PACKET for level in (bit, 1 - bit)] + [0]
    return [(half * HALF, level) for half, level in enumerate(levels) if level != (levels[half-1] if half else 0)]


def pwl(name, node, edges):
    points = ["0 0"]
    previous = 0
    for time, level in edges:
        points.append(f"{time:.9f} {previous} {time+8e-6:.9f} {level}")
        previous = level
    return f"V{name} {node} 0 PWL(\n+ " + "\n+ ".join(points) + ")\n"


def stimulus(scenario):
    edges = [(START + frame * scenario.period + offset, level) for frame in range(scenario.frames) for offset, level in frame_edges()]
    local = tx_stimulus(scenario)
    tx_end = START + scenario.frames * scenario.period
    outage_end = tx_end + scenario.outage
    return (pwl("signal", "signal", edges) + pwl("outage", "outage", [(tx_end, 1), (outage_end, 0)])
            + local
            + f"Vservice service 0 PWL(0 0 1m {scenario.voltage})\n"
            + f"Vload load 0 PWL(0 0.2m {START-.001} 0.2m {START} {scenario.load}m)\n")


def tx_stimulus(scenario):
    if not scenario.tx_every:
        return f"Bcommand cmd 0 V=v(signal)*{int(scenario.transmit)}\n"
    frames = range(scenario.tx_every//2, scenario.frames, scenario.tx_every)
    local = [(START + frame*scenario.period + offset, level) for frame in frames for offset, level in frame_edges()]
    return pwl("command", "cmd", local)


def power_measure(scenario):
    end = START + scenario.frames * scenario.period
    stop = end + scenario.outage
    return f""".tran 100u {stop+.65:.9f} 0 100u uic
.meas tran boot_3v when v(rail)=3 rise=1
.meas tran store_before find v(store) at={START:.9f}
.meas tran store_last_frame find v(store) at={end:.9f}
.meas tran store_first_window min v(store) from={START:.9f} to={START+scenario.period:.9f}
.meas tran store_last_window min v(store) from={end-scenario.period:.9f} to={end:.9f}
.meas tran store_min min v(store) from={START:.9f} to={stop:.9f}
.meas tran drive_min_tx min v(vdrive) from={START:.9f} to={end:.9f}
.meas tran drive_min min v(vdrive) from={START:.9f} to={stop:.9f}
.meas tran run_min min v(run) from={START:.9f} to={stop:.9f}
.meas tran rail_min min v(rail) from={START:.9f} to={stop:.9f}
.meas tran rail_recovered find v(rail) at={stop+.65:.9f}
"""


def storage_model():
    model = (HERE / "cross_review_power.inc").read_text()
    model += """
Bbus busv 0 V=v(service)*(1-max(v(signal),v(outage)))+0.4*max(v(signal),v(outage))
Bcharge 0 store I={iset}*ramp((v(busv)-v(store)-{loss})/0.30)
Cstore store 0 {cstore}
Bdrain store 0 I={leak}*ramp(v(store)/2)
"""
    return model


def energy_cases():
    model = storage_model()
    for variant, r2, scenario in product(VARIANTS, CURRENT_RESISTORS, SCENARIOS):
        for pull, cap in ((2200, 88), (2200, 150), (3300, 150), (4700, 150), (6800, 150), (4700, 176)):
            yield energy_case(model, variant, r2, scenario, pull, cap)
    for variant, r2, load, period, cap in product(VARIANTS, (150, 174), (0.6, 1, 1.3), (.1, .2, .5), (150, 176)):
        scenario = Scenario(f"pace_{period:g}s_{load:g}ma", 9.5, load, 0.50, round(4/period), 0.10, True, True, period - len(PACKET) * 2 * HALF)
        yield energy_case(model, variant, r2, scenario, 2200, cap)
    yield from mixed_cases(model)
    yield from cold_cases(model)


def mixed_cases(model):
    for variant, r2, cap, load, weak in product(VARIANTS, (150, 174, 180), (88, 176), (0.6, 0.8, 1, 1.2, 5), (False, True)):
        voltage = 9.5 if weak else 10
        scenario = Scenario(f"mixed_{voltage:g}v_{load:g}ma", voltage, load, 0.50 if weak else 0.65,
                            230, 0.10 if weak else 0.04, False, weak, tx_every=28)
        yield energy_case(model, variant, r2, scenario, 2200, cap)


def energy_case(model, variant, r2, scenario, pull, cap):
    params = power_params("fixed_2m" if variant == "fixed" else "adj_2m")
    params.update(eff=scenario.efficiency, loss=3.0 if scenario.weak else 2.6, leak="45u" if scenario.weak else "12u")
    params["iset"] = lt_current(r2, "minimum" if scenario.weak else "nominal")
    name = f"energy_{variant}_{r2}_{pull}_{cap}_{scenario.name}"
    return name, dict(params, pull=pull, cstore=f"{cap}u"), swap(model, "r_pull=2.2k", "r_pull={pull}") + stimulus(scenario) + power_measure(scenario)


def cold_cases(model):
    checks = """.tran 50u 2.4 0 50u uic
.meas tran boot_3v when v(rail)=3 rise=1
.meas tran restart_3v when v(rail)=3 rise=2
.meas tran app_rail_min min v(rail) from=1.2 to=2.4
.meas tran app_run_min min v(run) from=1.2 to=2.4
.meas tran app_store_min min v(store) from=1.2 to=2.4
"""
    for variant, r2, cap, load in product(VARIANTS, (150, 174, 180), (88, 176), (0.6, 5)):
        params = power_params("fixed_2m" if variant == "fixed" else "adj_2m")
        params.update(iset=lt_current(r2, "minimum"), eff=.5, cstore=f"{cap}u", loss=3, leak="45u")
        startup = "Vservice service 0 PWL(0 0 1m 9.5)\nVsignal signal 0 0\nVoutage outage 0 0\nVcmd cmd 0 0\n"
        startup += f"Bload load 0 V=0.2m+{load-.2:.3f}m*ramp((v(rail)-2.7)/0.2)\n"
        yield f"cold_{variant}_{r2}_{cap}_{load:g}ma", params, model + startup + checks


def inrush_cases(circuit):
    circuit = swap(circuit, "120u ic={vst0}", "{cstore} ic={vst0}")
    measurements = """.tran 0.2u 12m 0 0.5u uic
.meas tran bus_peak max i(Vif)
.meas tran bus_steady avg i(Vif) from=10m to=12m
"""
    for res, ramp_ms, (corner, extra) in product((*CURRENT_RESISTORS, 174, 180), (0.001, 0.01, 0.1, 1, 5), (("nominal", 0), ("maximum", 80e-6))):
        params = dict(BASE, iset=lt_current(res, corner), vcb0=0, vst0=0, cstore="176u", iload=0)
        stress = f"Vservice s pb PWL(0 0 {ramp_ms}m 22.5)\nRsource s pa 3\nVdrv drv 0 0\nRextra daf pb {22.5/max(1e-12, extra):.12g}\n"
        yield f"inrush_{res}_{ramp_ms:g}ms_{corner}", params, circuit + stress + measurements


TX_SCREEN = """
.meas tran low_max max v(vbus) from=520u to=1.2m
.meas tran tfall trig v(vbus) val=11.5 fall=1 td=390u targ v(vbus) val=4.5 fall=1 td=390u
.meas tran trise trig v(vbus) val=4.5 rise=1 td=1.2m targ v(vbus) val=11.5 rise=1 td=1.2m
"""


def own_edges(circuit):
    for pull, case in product(PULLDOWNS, ("nominal", "weak")):
        weaker = dict(vth=2.7, rdrv=120, cc="100n", rf=3.465) if case == "weak" else {}
        params = dict(BASE, rpd=pull, **weaker)
        drive = drv([400e-6, 1.233333e-3], 4.25 if weaker else 5)
        yield f"tx_{pull}_{case}", params, circuit + bus(20.5, "100n") + drive + ".tran 0.1u 1.6m uic\n" + TX_SCREEN


def foreign_edges(circuit):
    measure = """.tran 0.1u 1.2m uic
.meas tran trise trig v(vbus) val=4.5 rise=1 td=600u targ v(vbus) val=11.5 rise=1 td=600u
.meas tran gate_max max v(g) from=710u to=1.2m
.meas tran e_q1 integ par('v(rect)*i(Viq)') from=600u to=1.2m
"""
    for pull, devices in product(PULLDOWNS, (1, 8, 32, 64)):
        stim = bus(16, f"{100/devices}n", rsrc=2 * devices).replace("min(0.25,", f"min({.25/devices},")
        stim += "Vsw sw 0 PWL(0 0 300u 0 300.1u 1 716.7u 1 716.8u 0)\nSm pa pb sw 0 swm\nVdrv drv 0 0\n"
        stim += f".model swm sw(vt=0.5 vh=0.1 ron={3*devices} roff=100meg)\n"
        params = dict(BASE, rpd=pull, rdrv="1g", vth=1.2, vst0=0, iset="1.67m")
        yield f"foreign_{pull}_{devices}", params, circuit + stim + measure


def execute(case):
    label, params, circuit = case
    body = " ".join(f"{key}={value}" for key, value in params.items())
    with TemporaryDirectory(prefix="v4b-power-") as path:
        deck = Path(path) / "case.cir"
        deck.write_text(f"{label}\n.param {body}\n{OPTS}{circuit}\n.end\n")
        sim = subprocess.run(["ngspice", "-b", deck], capture_output=True, text=True, timeout=600)
    result = re.findall(r"^([a-z_0-9]+)\s+=\s+([-+0-9.eE]+)", sim.stdout, flags=re.M)
    if sim.returncode or "aborted" in sim.stdout + sim.stderr or not result:
        raise RuntimeError(f"{label}\n{sim.stdout[-1500:]}\n{sim.stderr}")
    return [(label, key, value) for key, value in result]


def main():
    parser = argparse.ArgumentParser(description="DB4B power, inrush, and pull-down tests")
    parser.add_argument("pattern", nargs="*")
    parser.add_argument("--jobs", type=int, default=6)
    args = parser.parse_args()
    circuit = (HERE / "board.inc").read_text()
    cases = (*inrush_cases(circuit), *own_edges(circuit), *foreign_edges(circuit), *energy_cases())
    selected = [case for case in cases if not args.pattern or any(term in case[0] for term in args.pattern)]
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("case", "quantity", "value"))
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for readings in pool.map(execute, selected):
            output.writerows(readings)
            sys.stdout.flush()


if __name__ == "__main__":
    main()

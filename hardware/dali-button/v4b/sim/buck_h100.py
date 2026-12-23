import argparse
import csv
from dataclasses import dataclass, replace
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


HERE = Path(__file__).resolve().parent


@dataclass(frozen=True)
class Case:
    name: str
    mode: str
    vin: float
    load: float
    duration: float = 0
    dt: float = 20e-9
    inductance: float = 6.8e-6
    cout: float = 40e-6
    cbulk: float = 80e-6
    ccer: float = 14.6e-6
    cff: float = 100e-12
    cboot: float = 100e-9
    pfm_peak: float = .45
    loss_scale: float = 1
    f: float = 500e3
    hysteresis: float = .001
    esr: float = .004
    soft_fixed: int = 0
    iset: float = .001988149669966996
    bus: float = 9.5
    vstart: float = 6
    step_load: float = .0015

    def parameters(self):
        duration = self.duration or (.65 if self.mode == "cold" else .05)
        return [self.mode, self.vin, self.load, duration, self.dt, self.inductance,
                self.cout, self.cbulk, self.ccer, self.cff, self.cboot, self.pfm_peak,
                self.loss_scale, self.f, self.hysteresis, self.esr, self.soft_fixed,
                self.iset, self.bus, self.vstart, self.step_load]


def build(path):
    subprocess.run(["clang++", "-O3", "-std=c++17", "-Wall", "-Wextra",
                    HERE / "buck_h100.cpp", "-o", path], check=True)


def evaluate(case, binary, trace=None):
    arguments = [str(binary), *map(str, case.parameters())]
    if trace is not None:
        arguments.append(str(trace))
    result = subprocess.run(arguments, capture_output=True, text=True, check=True, timeout=180)
    values = dict(pair.split("=") for pair in result.stdout.strip().split(","))
    return dict(case=case.name, mode=case.mode, vin=case.vin, load_ma=case.load*1000,
                cout_uf=case.cout*1e6, l_uh=case.inductance*1e6, dt_ns=case.dt*1e9,
                pfm_a=case.pfm_peak, loss_scale=case.loss_scale,
                **{key: float(value) for key, value in values.items()})


def single(case):
    with TemporaryDirectory(prefix="db4b-buck-") as folder:
        binary = Path(folder) / "solver"
        build(binary)
        return evaluate(case, binary)


def steady_cases():
    for vin in (4.95, 6, 24):
        for load in (.0003, .0006, .0008, .0012, .0015, .005):
            yield Case(f"steady_{vin:g}v_{1000*load:g}ma", "fixed", vin, load)
    for load in (.0015, .003, .006):
        yield Case(f"datasheet12v_{load*1e3:g}ma", "fixed", 12, load)
    yield Case("ccm_control_6v_300ma", "ccm", 6, .3, duration=.015)
    yield Case("ccm_control_12v_300ma", "ccm", 12, .3, duration=.015)


def transient_cases():
    for vin in (4.95, 6, 24):
        yield Case(f"step_{vin:g}v", "step", vin, .0006, step_load=.0015)
        yield Case(f"step_heavy_{vin:g}v", "step", vin, .0006, step_load=.005)
    for load in (.0006, .0008, .0012):
        yield Case(f"h100_bus_{load*1e3:g}ma", "bus", 0, load, duration=.18, vstart=6)
    yield Case("traffic_rx_9p5v", "traffic", 0, .0006, duration=.20, vstart=6)
    yield Case("traffic_local_9p5v", "traffic_tx", 0, .0006, duration=.20, vstart=6)
    yield Case("residual24v", "residual", 24, .0006, duration=1.2, dt=20e-9, vstart=24, ccer=7.3e-6)
    for cap in (25e-6, 34e-6, 53e-6):
        yield Case(f"cold_{cap*1e6:g}u", "cold", 0, .0006, duration=.60, dt=50e-9, cout=cap)
        yield Case(f"start_{cap*1e6:g}u", "start", 0, .0006, duration=.025,
                   vstart=5.44453, cout=cap)
        yield Case(f"start_fixed_peak_{cap*1e6:g}u", "start", 0, .0006, duration=.025,
                   vstart=5.44453, cout=cap, soft_fixed=1)


def corners():
    sample = Case("corner", "fixed", 6, .0006)
    for vin in (4.95, 6, 24):
        for l, c, peak, loss in ((5.44e-6,25e-6,.55,2.), (8.16e-6,53e-6,.35,.5)):
            yield replace(sample, name=f"corner_{vin:g}_{l*1e6:g}u", vin=vin, inductance=l,
                          cout=c, pfm_peak=peak, loss_scale=loss)
    for dt in (20e-9, 10e-9, 5e-9, 2e-9):
        for vin in (6,24):
            yield replace(sample, name=f"step_{vin:g}v_{dt*1e9:g}ns", vin=vin, dt=dt, duration=.015)
    for frequency in (470e3, 530e3):
        yield replace(sample, name=f"fss_bound_{frequency:g}", f=frequency, duration=.03)
    for vin in (4.95, 6, 24):
        yield replace(sample,name=f"ripple_low_cout_{vin:g}",vin=vin, cout=25e-6)
    yield Case("startup_weak_store", "start", 0, .0006,duration=.15,
               vstart=5.44453, cout=53e-6, ccer=7.3e-6, loss_scale=2.)
    yield Case("cold_weak_store", "cold", 0, .0006, duration=.65, dt=50e-9,
               cout=53e-6, ccer=7.3e-6, loss_scale=2.)


def main():
    args = argparse.ArgumentParser()
    args.add_argument("task", choices=("steady", "transient", "corners", "trace"))
    cfg = args.parse_args()
    cases = {"steady": steady_cases, "transient": transient_cases, "corners": corners}
    with TemporaryDirectory(prefix="db4b-buck-") as folder:
        binary = Path(folder) / "solver"
        build(binary)
        if cfg.task == "trace":
            evaluate(Case("trace", "fixed", 6, .0006, duration=.003), binary,
                     HERE / "buck_h100_trace.csv")
            return
        writer = None
        for case in cases[cfg.task]():
            row = evaluate(case, binary)
            if writer is None:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
            sys.stdout.flush()


if __name__ == "__main__":
    main()

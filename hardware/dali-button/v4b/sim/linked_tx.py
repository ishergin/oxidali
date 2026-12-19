import argparse
from dataclasses import dataclass
from itertools import product
import re

import numpy as np

from cross_review import power_params
from fault_screen import restore_model
from netlist import resub, swap
from power_sweep import lt_current
import run
from transient import cross, save, simulate, sweep

TX = 1e-3
WORD = 0x008002
CYCLE = 417e-6
END = TX + 50 * CYCLE
VECTORS = "v(store) v(vdrive) v(rail) v(run) v(g) v(s1) v(vbus) i(vldo) i(vhi) v(rxo) v(ninp)".split()


@dataclass(frozen=True)
class Part:
    label: str
    vt25: float
    ron: float
    ro: float
    ldo: float
    dropout: float
    cdrive: float
    coupling: float
    scale: float
    bias: float
    store: float
    eff: float
    boost: float


CORNERS = (
    Part("typ", 2, 0.043, 12, 5, 5, 6, 180, 1, 0, 110, 0.65, 1),
    Part("slow", 2.5, 0.051, 22, 4.90, 10, 3, 100, 1.15, 1, 88, 0.5, 1.2),
    Part("fast", 1.5, 0.036, 8, 5.10, 3, 9, 210, 0.85, -1, 128, 0.75, 0.85),
    Part("heavy", 2.5, 0.051, 40, 4.85, 12, 2, 100, 1.20, 1, 72, 0.5, 1.35),
)


@dataclass(frozen=True)
class Trial:
    part: Part
    buck: str
    temp: int
    bus: float
    initial: float
    load: float = 1.5
    line: int = 100
    step: float = 1e-6
    word: int = WORD
    source: float = 0.25
    tag: str = "base"
    leakage: float = 0.1
    capture_us: int = 24
    d8_na: float = 160

    @property
    def case(self):
        return f"{self.tag}_{self.part.label}_{self.buck}_{self.temp}_{self.bus}_{self.initial}_{self.load}_{self.line}_{self.word:x}_{self.step:g}_{self.source:g}"


def commands(word, trim=26):
    prior = 0
    edges = []
    levels = [level for b in "1" + f"{word:024b}" for level in (int(b), 1 - int(b))]
    for n, level in enumerate(levels + [0]):
        if level != prior:
            edges.append((TX + n * CYCLE + (0 if level else trim * 1e-6), level))
            prior = level
    return edges


def device_values(x):
    p, d = x.part, x.temp - 25
    vt = p.vt25 - 0.003 * d
    return dict(
        tnomfet=x.temp,
        isbat=x.leakage * 1e-6,
        vth=vt,
        q1ron=p.ron * (1 + 0.005 * d),
        vthh=3 - 0.003 * d,
        rdr=p.boost * (1 + 0.005 * d),
        ro=p.ro * (1 + 0.003 * d),
        vset=p.ldo,
        rdrop=p.dropout * (1 + 0.003 * d),
        cbuf=p.cdrive * 1e-6,
        cscale=p.scale,
        cc=p.coupling * 1e-9,
        r8=4700 * (1 + 0.01 * p.bias),
        rf=3.3 * (1 + 0.05 * p.bias),
        c33=220e-12 * (1 + 0.05 * p.bias),
        c14=330e-12 * (1 + 0.05 * p.bias),
        rpd=2200 * (1 - 0.01 * p.bias),
        rstr=990000 * (1 + 0.01 * p.bias),
        rs=1 + 0.01 * p.bias,
        vbuf0=min(p.ldo, x.initial - 0.002),
        vcb0=min(9.5, x.bus - 1.5),
        vst0=x.initial,
        iset=lt_current(run.R2, "minimum" if p.bias > 0 else "nominal"),
        eff=p.eff,
        cstore=p.store * 1e-6,
    )


DRIVER = """
Cbuf vdrive 0 {cbuf} ic={vbuf0}
Vldo store lin5 0
Bldo lin5 vdrive I=min(.15,max(0,min((vset-v(vdrive))/2,(v(lin5)-v(vdrive))/rdrop)))
Biq store 0 I=1u
Bcmd sel 0 V=v(cmd)*ramp((v(rail)-1.65)/.15)
Ben valid 0 V=ramp((v(rail)-1.65)/.15)*ramp((v(vdrive)-1.65)/.15)
Vhi vdrive hi 0
Bhi hi s1 I=v(valid)*v(sel)*v(hi,s1)/ro
Blo s1 0 I=v(valid)*(1-v(sel))*v(s1)/(.8*ro)
Cpin s1 0 6p
"""


def analog(powered=True):
    model = restore_model((run.HERE / "board.inc").read_text(), powered)
    model = resub(r"^Cvdrive .*?(?=^Bswopen )", DRIVER, model, flags=re.M | re.S)
    model = resub(r"^Rout drv .*$", "", model)
    model = swap(model, "0.051*(4.5-vth)", "q1ron*(4.5-vth)")
    for token in ("515p", "35p"):
        model = swap(model, "+" + token + "}", "+" + token + "*cscale}")
    model = swap(model, "Cds rect 0 265p", "Cds rect 0 {265p*cscale}")
    model = swap(model, "d(is=1u n=1.05", "d(eg=.65 xti=2 is=1u n=1.05", 2)
    assert model.count("Rpd s1") == 1 and "Bdriveonly" not in model and "Rout drv" not in model
    model = swap(
        model, "bat54 d(eg=.65 xti=2 is=1u n=1.05 rs=2 cjo=10p", "bat54 d(eg=.5 xti=2 is={isbat} n=1.05 rs=1 cjo=20p"
    )
    return swap(model, "nmos(level=1", "nmos(tnom={tnomfet} level=1", 2)


def simulate_drive(x, trim, end):
    params = run.BASE | power_params(x.buck + f"_{run.R2}r") | device_values(x)
    supply = x.bus + (2e-3 * run.BUDGET_MA if x.bus == 9.5 else 0)
    vbus = run.bus(supply, f"{x.line}n").replace("min(0.25,", f"min({x.source},")
    ctrl = run.drv([t for t, _ in commands(x.word, trim)], 1).replace("Vdrv drv", "Vcmd cmd")
    model = (
        swap(analog(), "I=160n*tanh", f"I={x.d8_na}n*tanh")
        + vbus
        + ctrl
        + f"\nVload load 0 {x.load}m\n.temp {x.temp}\n"
    )
    return simulate(params, model + run.OPTS, VECTORS, end, x.step)


def first_echo(w, delay):
    t = w["time"]
    sel = t >= TX - 100e-6
    edges, up = cross(t[sel], w["v(rxo)"][sel], 1.65)
    if not len(edges) or up[0]:
        return None
    return int(np.ceil((edges[0] - TX) * 1e6)) + delay


def release_offset(elapsed):
    if elapsed is None or elapsed < 0 or elapsed > 64:
        return 0
    return max(-3, min(26, elapsed - 32))


def waveform(x):
    probe = simulate_drive(x, 0, TX + 80e-6)
    trim = release_offset(first_echo(probe, x.capture_us))
    w = simulate_drive(x, trim, END + 0.0026)
    w["offset"] = trim
    return w


def intervals(x, t, v, trim):
    edge = cross(t, v, 8)
    expect = commands(x.word, trim)
    times = np.array([at for at, _ in expect])
    lows = np.array([bool(q) for _, q in expect])
    if not np.array_equal(~edge[1], lows) or np.max(abs(times - edge[0])) > 120e-6:
        return dict(edges_ok=0, short_us="", long_us="", margin_us="", worst_delay_us="")
    width = np.diff(edge[0]) * 1e6
    single = np.diff(times) < 0.0006
    lower = np.where(single, 400, 800)
    upper = np.where(single, 433.3, 866.7)
    return dict(
        edges_ok=1,
        short_us=width[single].min(),
        long_us=width[single].max(),
        margin_us=min((width - lower).min(), (upper - width).min()),
        worst_delay_us=max(edge[0] - times) * 1e6,
    )


def charge(x, w):
    t = w["time"]
    u5 = np.trapezoid(w["i(vldo)"], t) * 1e6
    u6 = np.trapezoid(w["i(vhi)"], t) * 1e6
    pull = np.trapezoid((w["v(vdrive)"] - w["v(run)"]) / 1e5, t) * 1e6
    diff = x.part.cdrive * (w["v(vdrive)"][-1] - device_values(x)["vbuf0"])
    return dict(u5_uc=u5, u6_uc=u6, charge_error_uc=u5 - u6 - pull - diff)


def readings(x, w):
    t = w["time"]
    sel = (t >= TX) & (t < END + 10e-6)

    def m(node):
        return w["v(" + node + ")"][sel].min()

    mid = TX + (np.arange(50) + 0.5) * CYCLE
    low = np.array([q for b in "1" + f"{x.word:024b}" for q in (int(b), 1 - int(b))], dtype=bool)
    bus = np.interp(mid, t, w["v(vbus)"])
    echo = np.interp(mid, t, w["v(rxo)"])
    return dict(
        tx_start_v=np.interp(TX, t, w["v(store)"]),
        store_min=m("store"),
        vdrv_min=m("vdrive"),
        rail_min=m("rail"),
        driver_min=np.interp(mid, t, w["v(s1)"])[low].min(),
        gate_min=np.interp(mid, t, w["v(g)"])[low].min(),
        low_v=bus[low].max(),
        high_v=bus[~low].min(),
        echo_errors=int(np.sum((echo < 1.65) != low)),
    )


def slopes(x, t, v):
    if x.bus < 11.5:
        return dict(fast_us="", slow_us="")
    a, da = cross(t, v, 4.5)
    b, db = cross(t, v, 11.5)
    if not np.array_equal(da, db) or len(a) != len(commands(x.word)):
        return dict(fast_us="", slow_us="")
    times = abs(b - a) * 1e6
    return dict(fast_us=times.min(), slow_us=times.max())


def evaluate(x):
    w = waveform(x)
    sel = w["time"] >= TX - 10e-6
    timing = intervals(x, w["time"][sel], w["v(vbus)"][sel], w["offset"])
    row = dict(
        case=x.case,
        corner=x.part.label,
        buck=x.buck,
        temp_c=x.temp,
        bus_v=x.bus,
        initial_v=x.initial,
        load_ma=x.load,
        cstore_uf=x.part.store,
        source_ma=x.source * 1000,
        line_nf=x.line,
        d9_isat25_ua=x.leakage,
        d8_reverse_na=x.d8_na,
        capture_us=x.capture_us,
        offset_us=w["offset"],
        echo_us=first_echo(w, x.capture_us),
        run_min=w["v(run)"][sel].min(),
        rx_high_v=w["v(ninp)"][-1],
        **readings(x, w),
        **charge(x, w),
        **timing,
        **slopes(x, w["time"][sel], w["v(vbus)"][sel]),
    )
    row["signal_ok"] = int(
        row["edges_ok"]
        and row["margin_us"] >= 0
        and row["low_v"] <= 4.5
        and row["high_v"] >= 9.5
        and row["rail_min"] >= 3
    )
    row["pass"] = int(row["signal_ok"] and not row["echo_errors"])
    return {k: round(float(v), 6) if isinstance(v, float) else v for k, v in row.items()}


def trials():
    for p, b, t, v in product(CORNERS, ["adj", "fixed"], [-20, 0, 25, 70, 85], [9.5, 10, 16, 20.5, 22.5]):
        for initial in [4.9, 5.25, 5.5, 5.75, 6, 6.10, 6.5, 7]:
            yield Trial(p, b, t, v, initial)


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--jobs", type=int, default=5)
    cli.add_argument("--smoke", action="store_true")
    args = cli.parse_args()
    cases = [Trial(p, "adj", t, 16, 6) for p, t in product(CORNERS, [-20, 25, 85])] if args.smoke else list(trials())
    save("linked_smoke" if args.smoke else "linked_tx", sweep(evaluate, cases, args.jobs))

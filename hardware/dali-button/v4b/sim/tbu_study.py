import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory

import devices
import mains
import pulse_review as pr
import run
from netlist import resub, swap


@dataclass(frozen=True)
class Part:
    topology: str
    temp: int = 25
    r25: float = 7
    threshold: float = .5
    delay_ns: int = 30
    reset_v: int = 12
    reset_us: float = 250
    iq_ma: float = .5
    fuse: float = .15
    lead_nh: float = 15
    cap_pf: float = 5
    shunt_pf: float = 2000
    knee: float = 443
    speed_ns: float = 5
    ceiling: float = 2
    snub_pf: float = 0

    @property
    def resistance(self):
        return self.r25 * {-20: .69, 25: 1., 85: 1.49, 125: 1.85}[self.temp]

    @property
    def trigger(self):
        return self.threshold * {-20: 1.36, 25: 1., 85: .78, 125: .71}[self.temp]


def blocker(p):
    r, trig = p.resistance, p.trigger
    im = trig * p.ceiling
    return f"""Vup pf pri 0
Vif tb daf 0
Ctbu pri tb {p.cap_pf}p
Bpath pri tb I=(1-v(offb))*max(-{im},min({im},v(pri,tb)/{r}))+v(offb)*{p.iq_ma}m*tanh(v(pri,tb)/3)
Bsense detect 0 V=abs(v(pri,tb))
Btimer 0 mem I=1n*(v(mem)>.5 ? ((v(detect)>{p.reset_v} || v(offb)<.99) ? (1-v(mem))/3n : -v(mem)*{.693147/p.reset_us}meg) : (v(detect)>{trig*r} && v(offb)<.05 ? (1-v(mem))*{.693147/p.delay_ns}g : -v(mem)/5n))
Cmem mem 0 1n ic=0
Bgate latchb 0 V=(v(mem)>.5 ? 1 : 0)
Roff latchb offb {p.speed_ns}
Coff offb 0 1n ic=0
"""


def shunt(net, p):
    if p.topology == "ak":
        knee = p.knee * (1 + .001 * (p.temp - 25))
        slope = (520 - p.knee) / 3000 * (1 + .001 * (p.temp - 25))
        tvs = f"Bmov mvx pb I=sgn(v(mvx,pb))*max(0,(abs(v(mvx,pb))-{knee})/{slope})"
        net = resub("^Bmov .*", tvs, net)
        net = swap(net, "500meg", "38meg")
        net = swap(net, "{cmov}", f"{p.shunt_pf}p")
    tap = "daf" if p.topology == "down" else "pri"
    net = swap(net, "Vimov daf mvx 0", f"Llead {tap} ovp {p.lead_nh}n\nVimov ovp mvx 0")
    for item in ["Rmov", "Cmov"]:
        net = swap(net, f"{item} daf pb", f"{item} ovp pb")
    return swap(net, "Emv vmv 0 daf pb", "Emv vmv 0 ovp pb")


def insert(net, p):
    model = blocker(p)
    if p.snub_pf:
        model += f"Rdamp pri damp 33\nCdamp damp tb {p.snub_pf}p\n"
    return swap(shunt(net, p), "Vif pf daf 0\n", model)


def bench(sign, delay):
    p = Part("mov", delay_ns=delay)
    drive = f"""Vtest pf 0 PWL(0 0 1u 0 1.01u {sign*65} 1.21u {sign*65} 1.22u {sign*18} 400u {sign*18} 401u 0)
Rload daf 0 50
"""
    return devices.traces(blocker(p), {"rf": .15}, drive + run.OPTS, ["v(offb)", "i(vif)"], 710e-6, 1e-6)


def deck(p, t):
    base, commands = mains.netlist(t).split(".save ", 1)
    net = pr.modify(base, "H100") + "\n.save " + commands
    net = swap(net, "abs(v(rect,chg))", "abs(v(uin,chg))")
    net = swap(net, "rf=3.3 ", f"rf={p.fuse} ")
    net = swap(net, "i(Vif)^2*{rf}", "i(Vup)^2*{rf}")
    return swap(insert(net, p), ".tran ", measurements(p,t) + ".tran ")


def measurements(p,t):
    a, b = .005, t.duration + .005
    c = b + .01
    extra = f""".temp {p.temp}
Bwatts watts 0 V=abs(v(pri,tb)*i(Vif))
.save v(offb) v(detect) v(watts)
.meas tran max_drop max v(detect)
.meas tran block_in max v(offb) from={a} to={a+.002}
.meas tran block_ac max v(offb) from={a+.01} to={b}
.meas tran block_gap find v(offb) at={c}
.meas tran block_bus max v(offb) from={c} to={c+t.delay-1e-4}
.meas tran block_tx max v(offb) from={c+t.delay}
.meas tran drop_ac rms v(detect) from={a} to={b}
.meas tran watts_ac avg v(watts) from={a} to={b}
.meas tran rail_final find v(rail) at={c+t.delay+.049}
.meas tran bus_gap find v(vbus) at={c}
"""
    return extra


def timed_deck(p, t, stabilized=False):
    net = deck(p, t)
    if t.duration < 60 and not stabilized:
        return net
    solver = "gear reltol=2m abstol=5n vntol=25u chgtol=10p itl4=220 trtol=14"
    net = swap(net, "gear reltol=1m abstol=1n vntol=10u", solver)
    net = swap(net, " && v(offb)<.05", "")
    if t.duration < 60:
        return net
    start = net.index(".model zcharge ")
    end = net.index(".save ", start)
    return net[:start] + swap(net[end:], ".end\n", net[start:end] + ".end\n")


def transient_core(p, t, stabilized=False):
    src = timed_deck(p, t, stabilized).split(".save ")[0].split("\n", 1)[1]
    if "Ru rect uin 100" not in src or "Dl chg lnode zcharge" not in src:
        raise ValueError("incomplete transient fixture")
    return src


def restore(args, *, stabilized=False):
    p, warm, vac, angle, bus, seconds = args
    t = mains.Trial("adj_120r", warm, vac, angle, seconds, bus, load=".60m")
    with TemporaryDirectory() as directory:
        path = Path(directory) / "tbu.cir"
        path.write_text(timed_deck(p, t, stabilized))
        res = subprocess.run(["ngspice", "-n", "-b", path], capture_output=True, text=True, timeout=18000)
    return parse_result(p,t,res)


def parse_result(p,t,res):
    if res.returncode or "aborted" in res.stderr or "failed!" in res.stderr.lower():
        raise RuntimeError(res.stderr[-800:] + res.stdout[-300:])
    row = mains.postprocess(t, res)
    if not set("max_drop block_in block_ac block_gap block_bus block_tx drop_ac watts_ac rail_final bus_gap".split()) <= row.keys():
        raise ValueError(row)
    return vars(p) | row


def long_cases():
    for warm, vac, phase, bus in [(False, 230, 180, 16), (True, 253, 0, 10)]:
        yield Part("ak"), warm, vac, phase, bus, 60


if __name__ == "__main__":
    selected = int(sys.argv[1]) if len(sys.argv) > 1 else 230
    pr.report(restore, [x for x in long_cases() if x[2] == selected], 1)

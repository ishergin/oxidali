import subprocess
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import pulse_review as pr
from fault_screen import RESULT
from tbu_study import Part, blocker


def network(p, rms, polarity, r, c, bus):
    return ac_source(rms, polarity, bus) + f"""Rf pl pf {p.fuse}
Cak pri 0 {p.shunt_pf}p
Rak pri 0 38meg
Bak pri 0 I=sgn(v(pri))*max(0,(abs(v(pri))-{p.knee})/.02567)
{blocker(p)}
Rboard daf 0 {r}k
Cboard daf 0 {c}p
Bwatt watt 0 V=abs(v(pri,tb)*i(Vif))
Babs amps 0 V=abs(i(Vif))
.options reltol=1m method=gear itl4=150
.save v(detect) v(amps) v(offb) v(watt) v(a) v(daf)
.tran 50u 60.10001 0 50u uic
"""


def ac_source(rms, polarity, bus):
    return f"""TBU 60 s AC power cross
Vplug plug 0 PWL(0 0 10u 0 10.2u 1 60.00001 1 60.0000102 0)
Bexc 0 a I=v(plug)*({polarity*rms*2**.5}*cos(314.1592653589793*(time-10u))-v(a))/.5
Vreturn apply 0 PWL(0 0 60.01001 0 60.01011 1)
Bfeed 0 a I=v(apply)*min(.25,max(0,({bus}-v(a))/2))
Cline a 0 100n
Lin a pl 1u
Rlin a pl 200
"""


def measures():
    return """.meas tran peak_drop max v(detect)
.meas tran rms_drop rms v(detect) from=10u to=60.00001
.meas tran heat_w avg v(watt) from=10u to=60.00001
.meas tran entry_trip max v(offb) to=10m
.meas tran later_off max v(offb) from=20m to=60.00001
.meas tran blocked_s integ v(offb) from=10u to=60.00001
.meas tran max_on_a max v(amps) from=20m to=60.00001
.meas tran line_gap find v(a) at=60.01001
.meas tran final_off find v(offb) at=60.10001
.meas tran final_bus find v(daf) at=60.10001
.end
"""


def test(args):
    p, rms, polarity, r, c, bus = args
    with TemporaryDirectory() as folder:
        path = Path(folder)/"equivalent.cir"
        path.write_text(network(*args) + measures())
        res = subprocess.run(["ngspice", "-n", "-b", path], text=True, capture_output=True, timeout=1200)
    values = {k: float(v) for k, v in RESULT.findall(res.stdout.lower())}
    if res.returncode or "aborted" in res.stderr or len(values) != measures().count(".meas"):
        raise RuntimeError(str(args) + res.stderr[-300:] + res.stdout[-440:])
    return dict(rms_v=rms, sign=polarity, load_kohm=r, input_pf=c, bus=bus, iq_ma=p.iq_ma,
                hold_us=p.reset_us, ambient=p.temp, **values, tj_est=p.temp+98*values["heat_w"])


def cases():
    for rms, polarity in product((230, 253), (-1, 1)):
        yield Part("ak"), rms, polarity, 135, 500, 16
    for hold, iq in product((100, 1000), (.25, 1)):
        yield Part("ak", 85, reset_us=hold, iq_ma=iq), 253, -1, 100, 2000, 22.5


if __name__ == "__main__":
    pr.report(test, cases(), 2)

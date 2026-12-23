from itertools import product
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from netlist import swap
from release_h100 import as_table
import run

FITTED = Path(__file__).with_name("board_h100.inc").read_text()
EVENTS = ("mains_idle_typ", "mains_during_tx_low", "surge_1000V_42ohm_worst", "surge_1000V_2ohm_worst")
PATTERNS = {f"tx_{v}_{cl}": run.tx_case(f"tx_{v}_{cl}", v, cl) for v, cl in product([9.5, 16, 22.5], ("10n", "100n"))}
PATTERNS.update({c["name"]: c for c in run.cases() if c["name"] in EVENTS})
PATHS = ((0, 0), (38, 5), (38, 15), (60, 30))


def network(milliohms, nanohenries):
    if not milliohms and not nanohenries:
        return FITTED
    branch = f"Rret 0 nr {milliohms}m\nLret nr ng {nanohenries}n\nVih ng qd 0"
    return swap(FITTED, "Vih 0 qd 0", branch)


def body(name):
    text = PATTERNS[name]["body"].replace("par('-v(src)", "par('v(qd,src)").replace("v(rect)-v(chg)", "v(uin,chg)")
    if name.startswith("mains"):
        text = text.split(".tran")[0] + ".tran .5n 10u 0 .5n uic\n"
        text += ".meas tran local_energy integ par('v(qd,src)*i(Vih)') from=0 to=10u\n"
        text += ".meas tran u1 max par('v(uin,chg)')\n"
    window = " from=300u to=3.2m" if name.startswith("tx_") else ""
    return text + f""".meas tran q2_v max par('v(qd,src)'){window}
.meas tran q2_a max par('abs(i(Vih))'){window}
.meas tran return_v max par('abs(v(qd))'){window}
"""


def trial(folder, name, r, inductance):
    params = {**run.BASE, **PATTERNS[name]["params"]}
    values = " ".join(f"{key}={v}" for key, v in params.items())
    path = folder / "return.cir"
    path.write_text(f"DB4B {name}\n.param {values}\n{network(r, inductance)}\n{body(name)}.end\n")
    data = run.run_deck(path)
    keys = ["q2_v", "q2_a", "return_v"]
    if name.startswith("tx_"):
        keys.extend(["v_low", "f1", "r1"])
    if name.startswith("mains"):
        keys.extend(["local_energy", "u1"])
    if name.startswith("surge"):
        keys.extend(["e_qhv_all", "v_u1_pk"])
    result = {key: data[key] for key in keys}
    return dict(case=name, r_mohm=r, l_nh=inductance, **{k: result[k] for k in keys[:3]},
                low_v=result.get("v_low", ""), pulse_us=round(1e6 * (result["r1"] - result["f1"]), 4)
                if "r1" in result else "", energy_j=result.get("local_energy", result.get("e_qhv_all", "")),
                u1_v=result.get("u1", result.get("v_u1_pk", "")), reltol_m=data.get("reltol_m", 1))


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        rows = [trial(Path(tmp), name, r, inductance) for name in PATTERNS for r, inductance in PATHS]
    as_table(Path(sys.argv[1]), rows)

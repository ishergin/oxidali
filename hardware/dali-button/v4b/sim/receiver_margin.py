from itertools import product

from netlist import swap
import run
from linked_tx import Trial, CORNERS, device_values, power_params, analog
from transient import simulate, save, sweep


def divider(case, top=run.RX_DIVIDER_K[0], bottom=run.RX_DIVIDER_K[1], leg=300000, sense_r=43000):
    temp, sign, voltage, bias, bias_b, leak = case
    x = Trial(CORNERS[0], "adj", temp, voltage, 6.1)
    params = run.BASE | power_params(f"adj_{run.R2}r") | device_values(x)
    high = voltage > 8
    delta = 0.01 if high else -0.01
    params.update(rn=sense_r * (1 - delta), rleg=leg * (1 + bias * delta), vcb0=7)
    r13 = bottom * 1000 * (1 + delta)
    vref = run.RAIL_V * (1 + 3 * delta) * r13 / (top * 1000 * (1 - delta) + r13) + 1.01 * delta
    params.update(vref=vref)
    model = swap(analog(), "R10 n ninp 10k", f"R10 n ninp {10000 * (1 + delta)}")
    model = swap(model, "I=160n*tanh", f"I={leak}n*tanh")
    model = swap(model, "Rb pb n {rleg}", f"Rb pb n {leg * (1 + bias_b * delta)}")
    model += f"Vbusset pa pb {sign * voltage}\nVcmd cmd 0 0\nVload load 0 .6m\n.temp {temp}\n" + run.OPTS
    w = simulate(params, model, ["v(ninp)", "v(rxo)", "v(rail)"], 0.001, 1e-6)
    sense = w["v(ninp)"][-1]
    return dict(
        case=f"level_{temp}_{sign}_{voltage}_{bias}_{bias_b}_{leak}",
        temp_c=temp,
        sign=sign,
        bus_v=voltage,
        leg_bias=bias,
        leg_b_bias=bias_b,
        d8_na=leak,
        rx_v=sense,
        ref_v=vref,
        margin_mv=(sense - vref) * (1000 if high else -1000),
        correct=int((w["v(rxo)"][-1] > 1.65) == high),
    )


if __name__ == "__main__":
    cases = product([-20, 25, 85], [-1, 1], [6.5, 9.5], [-1, 1], [-1, 1], [0, 160, 320])
    save("receiver_margin", sweep(divider, cases, 2))

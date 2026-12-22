from current_budget import R2, scenarios, terminal_case
from inrush_screen import execute
from loopback import refinement
from transient import save, sweep


def measure(items):
    args, step = items
    name, params, line = terminal_case(args)
    _, temp, ramp, state, _, _ = args
    start = 10 if state == "cold" else 5010
    end = start + 64
    net = line.split(".tran ")[0] + refinement([(start, 0)], step / 1000)
    net += f".temp {temp}\n.tran 2u {end}u 0 2u " + ("uic" if state == "cold" else "") + "\n"
    for key, node in (("peak", "v(draw)"), ("residual", "par('abs(v(kcl))')")):
        net += f".meas tran {key} max {node} from={start}u to={end}u\n"
    data = {k: float(v) for _, k, v in execute((name, params, net))}
    assert data["residual"] < 1e-6
    return dict(case=f"{name}_{step}ns", source=name, ramp_us=ramp, marker_ns=step, peak_ma=data["peak"] * 1000)


if __name__ == "__main__":
    cases = [(x, gap) for x in scenarios() if x[0] == R2 for gap in (50, 20)]
    save("ramp_edges", sweep(measure, cases, 2))

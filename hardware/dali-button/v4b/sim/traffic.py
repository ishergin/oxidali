from event_power import cases
from power_sweep import START, Scenario, execute
from transient import save, sweep


def measure(case):
    label, params, body = case
    period = Scenario("", 9.5, 0.3, 0.5, 211, 0.1, False, True, tx_every=28).period
    events = range(14, 211, 28)
    for i in events:
        start = START + i * period
        body += f".meas tran pre{i} min v(store) from={start - 0.020} to={start}\n"
        body += f".meas tran at{i} find v(store) at={start}\n"
        body += f".meas tran hold{i} min v(store) from={start} to={start + 0.02334}\n"
    values = {key: float(v) for _, key, v in execute((label, params, body))}
    rows = []
    for i in events:
        pre, at, hold = (values[key + str(i)] for key in ("pre", "at", "hold"))
        rows.append(
            dict(
                case=label + f"_{i}",
                event=i,
                pre_v=pre,
                start_v=at,
                hold_v=hold,
                pre_adc_v=0.96 * pre - 0.03,
                start_adc_v=0.96 * at - 0.03,
                hold_adc_v=0.96 * hold - 0.03,
                rail_min_v=values["rail_tx_min"],
                run_min_v=values["run_tx_min"],
            )
        )
    return rows


if __name__ == "__main__":
    for load, name in ((0.6, "traffic_msi"), (0.3, "traffic")):
        tests = [c for c in cases() if f"rx{load}ma_tx1.5ma" in c[0]]
        save(name, [x for rows in sweep(measure, tests, 2) for x in rows])

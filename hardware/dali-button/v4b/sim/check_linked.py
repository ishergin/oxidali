import csv
import json
import math
from service_check import negative_controls
from pathlib import Path

HERE = Path(__file__).resolve().parent


def table(name, count):
    with (HERE / (name + ".csv")).open() as stream:
        rows = list(csv.DictReader(stream))
    assert len(rows) == len({row["case"] for row in rows}) == count, name
    if "temp_c" in rows[0]:
        assert all(-20 <= int(x["temp_c"]) <= 85 for x in rows)
    return rows


def test_driver_nets():
    parts = json.loads((HERE.parent / "checks/netlist.json").read_text())
    expected = {
        "D8": ["GND", "GND", "VIN_N"],
        "D9": ["GND", "GND", "GX"],
        "U5": ["STORE", "GND", "", "", "VDRV"],
        "U6": ["3V3", "GND", "TX", "DRV", "3V3", "VDRV"],
        "Q1": ["GATE", "GND", "RECT"],
        "R44": ["GND", "DRV"],
        "R8": ["GX", "GATE"],
        "C37": ["DRV", "GX"],
        "C38": ["DRV", "GX"],
        "C11": ["VDRV", "GND"],
        "C13": ["GND", "VDRV"],
    }
    assert parts["R2"]["lcsc"] == "C22787" and parts["R2"]["mpn"] == "0603WAF1200T5E"
    assert parts["BR1"]["lcsc"] == "C65028" and parts["U4"]["mpn"] == "AP63200WU-7"
    assert parts["D8"]["mpn"] == "BAV170,215" and parts["D8"]["lcsc"] == "C109309"
    assert parts["D9"]["mpn"] == "BAT54C,215"
    for ref, nets in expected.items():
        assert parts[ref]["pins"] == {str(i): net for i, net in enumerate(nets, 1)}, ref


def test_sense_nets():
    from loopback import SENSE
    parts = json.loads((HERE.parent / "checks/netlist.json").read_text())
    nodes = {"rail": "3V3", "0": "GND", "ref": "VREF", "pa1": "TX"}
    count = 0
    for line in SENSE.splitlines():
        if not line or line[0] not in "RC" or not line[1].isdigit():
            continue
        ref, a, b, value = line.split()
        assert {nodes.get(a, a.upper()), nodes.get(b, b.upper())} == set(parts[ref]["pins"].values()), ref
        assert parts[ref]["value"] == value.replace("meg", "M"), ref
        count += 1
    assert count == 9
    assert list(parts["U7"]["pins"].values()) == ["RX", "GND", "VIN_RX", "VREF", "3V3"]


def check_replay(cases, step, current):
    trials = ("nominal", "noise_low_12us", "noise_high_12us", "noise_low_64us")
    expected = {(bits, polarity, trial) for bits in (16, 24, 32)
                for polarity in ("direct", "reverse") for trial in trials}
    rx = [row for row in cases if row["kind"] == "rx"]
    assert len(cases) == len(expected) + 4 and len(rx) == len(expected)
    assert {(int(row["bits"]), row["polarity"], row["case"]) for row in rx} == expected
    assert all(row["charge_current_setpoint"] == current and int(row["sample_step_us"]) == step for row in cases)
    phases = 1 if step == 1 else 4
    for row in rx:
        assert int(row["phase_runs"]) == phases
        if row["case"] == "noise_low_64us":
            assert int(row["frames"]) == 0 and int(row["rx_errors"]) >= phases
        else:
            assert int(row["frames"]) == phases and int(row["rx_errors"]) == 0
    for row in cases:
        if row["kind"] == "collision":
            assert int(row["tx_collisions"]) == 1 and int(row["tx_sent"]) == 1
            assert int(row["observer_frames"]) == (2 if row["case"] == "same_start_different_frame" else 1)


def test_budget():
    import run
    from power_sweep import lt_current

    assert run.R2 == 120 and run.BUDGET_MA == 3
    assert math.isclose(lt_current(run.R2, "nominal") * 1000, float(run.BASE["iset"].removesuffix("m")))
    for row in table("current_traffic", 24):
        if int(row["r2"]) == run.R2:
            assert float(row["rail_rx_min"]) > 3 and float(row["run_rx_min"]) > 1.23, row
    for key, step in (("spice-fine", 1), ("spice-replay", 8)):
        with (HERE.parent / "firmware" / (key + ".csv")).open() as stream:
            cases = list(csv.DictReader(stream))
        check_replay(cases, step, run.BASE["iset"])
    for row in table("traffic", 64):
        assert f"_{run.R2}_" in row["case"]


def test_startup():
    import run
    from inrush_screen import NOMINAL, UPPER
    from ramp_profile import PARTS

    assert NOMINAL.c1 == PARTS["nominal_c1"] == "220p" and UPPER.c1 == PARTS["upper_c1"] == "231p"
    rows = [x for x in table("current_budget", 108) if int(x["r2"]) == run.R2]
    controlled = [x for x in rows if int(x["ramp_us"]) >= 30]
    assert len(controlled) == 48 and all(0 < float(x["peak_ma"]) <= run.BUDGET_MA for x in controlled)
    assert any(float(x["peak_ma"]) > run.BUDGET_MA for x in rows if x["ramp_us"] == "10")
    refined = {r["case"]: r for r in table("ramp_edges", 120)}
    for row in rows:
        name = row["case"]
        peaks = []
        for step in (50, 20):
            record = refined[f"{name}_{step}ns"]
            assert record["source"] == name and int(record["marker_ns"]) == step
            peaks.append(float(record["peak_ma"]))
        assert abs(peaks[0] - peaks[1]) < 0.005 and min(peaks) > 0
        if int(row["ramp_us"]) >= 30:
            assert max(peaks) <= run.BUDGET_MA
    profiles = {r["case"]: r for r in table("ramp_profile", 12)}
    for window, steps in [("early", (2, 10)), ("late", (100, 250))]:
        for name, value in PARTS.items():
            fine, coarse = [profiles[f"{name}_{window}_{step}ns"] for step in steps]
            assert fine["c1"] == coarse["c1"] == value
            assert abs(float(fine["peak_ma"]) - float(coarse["peak_ma"])) < 0.005
            assert abs(float(fine["rise_10_90_us"]) - 24) < 0.01
            assert (float(fine["peak_ma"]) > run.BUDGET_MA) == (name == "previous")
            assert (float(fine["over_3ma_us"]) > 0) == (name == "previous")


def test_tx():
    rows = table("linked_tx", 1600)
    assert {int(x["temp_c"]) for x in rows} == {-20, 0, 25, 70, 85}
    assert {"fixed", "adj"} == {x["buck"] for x in rows}
    assert {float(x["bus_v"]) for x in rows} == {9.5, 10, 16, 20.5, 22.5}
    for x in rows + table("linked_limits", 616):
        assert float(x["u5_uc"]) > 0 and float(x["u6_uc"]) > 0
        assert abs(float(x["charge_error_uc"])) < 0.2
        echo = int(x["echo_us"]) if x["echo_us"] else None
        expected = 0 if echo is None or not 0 <= echo <= 64 else max(-3, min(26, echo - 32))
        assert int(x["offset_us"]) == expected, x
        if float(x["initial_v"]) >= 6 and float(x["load_ma"]) <= 3:
            assert int(x["pass"]) == 1 and float(x["margin_us"]) > 0, x
    assert any(x["pass"] == "0" for x in rows)
    for x in table("linked_echo", 59):
        assert int(x["same_drive"]) == int(x["observed"]) == int(x["sent"]) == 1, x
        assert float(x["margin_us"]) > 0 and int(x["faults"]) == 0
    old = table("bit_feedback", 33)
    negative_controls(old)


def test_guard():
    import hotplug_guard
    hotplug_guard.check()
    timer = table("tx_timer", 32)
    for initial in (6, 6.1):
        points = [r for r in timer if float(r["initial_v"]) == initial]
        assert {int(r["phase"]) for r in points} == set(range(16))
        for r in points:
            assert int(r["edges_ok"]) and float(r["margin_us"]) > 0, r
            assert 0 < float(r["max_echo_us"]) <= 64 and int(r["last_tick"]) > 65535
    phase = table("contact_phase", 108)
    assert {int(r["span"]) for r in phase} == {7400, 8192, 8800}
    assert all(int(r["decoded"]) == 16 for r in phase)
    controls = table("tx_uncalibrated", 65)
    fixed = table("tx_guard", 60)
    assert {int(r["capture_us"]) for r in fixed} == {21, 27}
    assert any(float(r["initial_v"]) >= 6.1 and r["pass"] == "0" for r in controls)
    for row in fixed + controls:
        assert abs(float(row["charge_error_uc"])) < 0.2
        assert float(row["u5_uc"]) > 0 and float(row["u6_uc"]) > 0
    for row in fixed:
        if float(row["initial_v"]) >= 6:
            assert int(row["pass"]) and float(row["margin_us"]) > 0, row


def test_receiver():
    for x in table("receiver_margin", 144):
        assert int(x["correct"]) and float(x["margin_mv"]) > 30, x
    with (HERE / "results.csv").open() as stream:
        measurements = list(csv.DictReader(stream))
    old = [x for x in measurements if x["quantity"] == "v_n_min" and float(x["value"]) < -0.45]
    assert len(old) >= 12
    bounds = {x["case"]: x for x in measurements if x["quantity"] == "i_rx_neg_bound"}
    assert all(float(bounds[x["case"]]["value"]) <= 1e-4 for x in old)
    assert all(math.isclose(float(bounds[x["case"]]["value"]), -float(x["value"]) / 9900, rel_tol=1e-5) for x in old)
    for x in table("clamp", 24):
        assert float(x["negative_ua"]) < 100 and float(x["positive_ua"]) == 0
        assert float(x["rx_unclamped_max_v"]) < 6


def test_storage():
    assert all(x["run_edges"] == "1" and float(x["rail_end_v"]) > 3 for x in table("plug_start", 50))
    rows = table("store_budget", 240)
    for x in rows:
        selected = float(x["threshold_v"]) == {"idle": 6.0, "retry": 7.2}[x["history"]]
        if selected:
            assert x["hold_ok"] == "1" and float(x["adc_low_v"]) > 5.0, x
            assert float(x["run_min"]) > 1.23 and float(x["rail_min"]) > 3
    assert any(x["history"] == "retry" and x["hold_ok"] == "0" for x in rows)
    for x in table("traffic", 64) + table("traffic_msi", 64):
        assert float(x["pre_adc_v"]) >= 6.0 and float(x["hold_adc_v"]) >= 4.95, x
        assert float(x["rail_min_v"]) > 3 and float(x["run_min_v"]) > 1.23
    for x in table("low_bus", 36):
        assert int(x["admitted"]) and float(x["hold_low_v"]) > 4.95, x
        assert float(x["rail_min_v"]) > 3 and float(x["run_min_v"]) > 1.23
        assert int(x["edges_ok"]) and float(x["margin_us"]) > 0
        assert float(x["ready_after_ms"]) < 250


def test_edges():
    pulses = table("contact_current", 18)
    for x in pulses:
        assert float(x["peak_ma"]) > 0 and float(x["charge_nc"]) > 0
        assert float(x["longest_2ma_ns"]) <= float(x["total_2ma_ns"]) <= float(x["last_2ma_ns"]) + 0.01
    for x in pulses:
        if x["step_ns"] != "0.5":
            continue
        match = [r for r in pulses if r["step_ns"] == "0.25" and
                 (r["bus_v"], r["contact_ns"]) == (x["bus_v"], x["contact_ns"])]
        assert len(match) == 1
        for key in ("peak_ma", "charge_nc", "first_fwhm_ns", "total_2ma_ns"):
            assert math.isclose(float(x[key]), float(match[0][key]), rel_tol=0.02, abs_tol=0.5), x
    assert sum(x["step_ns"] == "0.5" for x in pulses) == 9
    idle = table("plug_edges", 107)
    assert {int(x["length_m"]) for x in idle} == {1, 10, 100, 300}
    assert all(math.isfinite(float(x["rise_ns"])) and float(x["rise_ns"]) > 0 for x in idle)
    reference = [x for x in idle if x["case"].startswith("typ_10m_250mA_10n_16V_50ns_current_") and x["temp_c"] == "25"]
    assert len(reference) == 4
    assert all(float(x["min_tap_v"]) > 12 and float(x["under8_us"]) == 0 for x in reference)
    for key in ("rise_ns", "peak_ma", "charge_nc"):
        values = [float(x[key]) for x in reference]
        assert max(values) <= min(values) * 1.02, key


def test_frames():
    cases = table("plug_frames", 446) + table("plug_reserve", 486)
    contacts = [x for x in cases if x["contact"] in ("once", "bounce") and float(x["step_us"]) == 2]
    typical = [x for x in contacts if x["line"] == "typ"]
    assert {int(x["bits"]) for x in typical} == {8, 16, 24}
    assert len(typical) == 78 and all(int(x["baseline_ok"]) and int(x["decoded_ok"]) for x in typical)
    assert all(int(x["lost_decoded_ok"]) for x in cases if x["contact"] == "short")
    assert any(int(x["lost_decoded_ok"]) for x in contacts if x["line"] == "starved")
    for x in cases:
        assert int(x["lost_decoded_ok"]) == int(x["baseline_ok"] == "1" and x["decoded_ok"] == "0")
    fine = [x for x in cases if float(x["step_us"]) < 1]
    for x in fine:
        nominal = next(
            y
            for y in contacts
            if all(x[k] == y[k] for k in ("line", "bits", "contact")) and float(x["at_us"]) == float(y["at_us"])
        )
        assert x["decoded_ok"] == nominal["decoded_ok"]


def test_reconnect():
    rows = table("plug_reconnect", 360)
    contacts = [x for x in rows if x["contact"] != "open"]
    assert all(int(x["baseline_ok"]) for x in contacts)
    assert sum(int(x["lost_decoded_ok"]) for x in contacts if x["line"] == "typ") == 0
    assert any(int(x["lost_decoded_ok"]) for x in contacts if x["line"] == "starved")


def release_limits():
    with (HERE / "results.csv").open() as stream:
        results = list(csv.DictReader(stream))
    from run import cases
    required = {(c["name"], key) for c in cases() for key, _, _ in c["checks"]}
    measured = {(r["case"], r["quantity"]) for r in results if r["verdict"]}
    assert measured == required, "incomplete SPICE results"
    failed = [r for r in results if r["verdict"] == "FAIL"]
    stress = [r for r in table("linked_tx", 1600) + table("linked_limits", 616)
              if 5.25 <= float(r["initial_v"]) < 6 and float(r["load_ma"]) <= 3 and not int(r["pass"])]
    feedback = [r for r in table("bit_feedback", 33) if float(r["margin_us"]) <= 2]
    guards = [x for x in table("tx_guard", 60) if float(x["initial_v"]) >= 6]
    assert len(guards) == 52
    margin = min(float(r["margin_us"]) for r in guards)
    print("Current SPICE violations", len(failed), "allowed starts", len(guards), "min TX margin us", margin)
    print("Earlier controls, low STORE timing failures", len(stress), "feedback margin <=2 us", len(feedback))
    for r in stress + feedback:
        print(r["case"], r["margin_us"], "us")
    if failed or stress or feedback or margin <= 2:
        raise SystemExit("HOLD. Electrical limits are open.")


if __name__ == "__main__":
    test_driver_nets()
    test_sense_nets()
    test_budget()
    test_startup()
    test_reconnect()
    test_tx()
    test_guard()
    test_receiver()
    test_storage()
    test_edges()
    test_frames()
    print("PASS scenario coverage, charge balance, TX start gate, contact and decoder regressions")
    release_limits()

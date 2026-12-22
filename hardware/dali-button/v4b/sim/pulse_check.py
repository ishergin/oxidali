import csv
from pathlib import Path
import sys

import loopback


retry_gate = loopback.retry_gate


def retry_event(row, events, states):
    adc = [(int(float(x["time_us"])), int(x["value"])) for x in events if x["event"] == "adc"]
    when = next(t for t, q in states if q == 5)
    sent = int(row["last_us"])
    deferred = any(q == 8 for t, q in states if when <= t < sent)
    assert [t for t, q in states if q == 1] == [int(row["first_us"]), sent]
    assert [q for _, q in states].count(3) == 1
    assert int(row["recovered"]) == int(not deferred)
    mv, fresh = loopback.recovery_samples(when, sent, adc, states, deferred)
    return dict(before_mv=mv, fresh_mv=fresh, waited=int(deferred), delta_us=sent - int(row["first_us"]))


def verify_retry(row, events, states):
    assert not row.get("failure")
    assert all(int(row[k]) == 0 for k in ("faults", "dropped", "resets", "predicted", "yielded"))
    assert all(int(row[k]) == 1 for k in ("sent", "collisions", "line_errors", "errors", "received"))
    assert row["local"] == "01A0" and row["line"] == "01A0 008002"
    assert 0 < float(row["startup_ma"]) <= 3 and float(row["rail_v"]) >= 3
    assert int(row["fast_edges"]) >= 45 and float(row["margin_us"]) > 0
    return retry_event(row, events, states)


def verify(name, folder, output):
    with (folder / "loopback.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    assert [r["case"] for r in rows] == [e.name for e in loopback.EXAMPLES]
    for row in rows:
        with (output / (row["case"] + ".csv")).open() as stream:
            events = list(csv.DictReader(stream))
        states = [(int(float(x["time_us"])), int(x["value"])) for x in events if x["event"] == "state"]
        assert float(row["low_v"]) <= 4.5 and float(row["high_v"]) >= 9.5
        if row["case"] in ("retry", "droop"):
            stats = verify_retry(row, events, states)
            expected = int(stats["waited"] == (row["case"] == "droop"))
            yield dict(variant=name, case=row["case"], **stats, same_as_reference=expected)
        else:
            loopback.validate(row, [q for _, q in states])


def comparison(name, folder):
    rows = list(verify(name, folder, folder))
    for row in rows:
        if not row["same_as_reference"]:
            print("Changed recovery path", row, file=sys.stderr)
    with (folder / "gate.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    delayed = name in ("H100", "Z47", "Z100", "T100", "Tlight")
    loopback.check(folder, deferred_cases=("retry", "droop") if delayed else ("droop",))


def main(paths):
    rows = []
    for folder in paths:
        ref = folder.name == "sim"
        rows.extend(verify("PCB" if ref else folder.name, folder, folder / "loopback" if ref else folder))
    writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)


if __name__ == "__main__":
    main(map(Path, sys.argv[1:]))

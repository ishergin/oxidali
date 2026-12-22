import csv
from itertools import product

from plug import Line, START, WORDS, frames, times
from run import HERE


def scenarios(binary):
    for b, powered in product(WORDS, [True, False]):
        line = Line("charged" if powered else "empty", powered=powered)
        yield binary, line, b, "open", START, 2e-6
        for kind, at in product(("once", "bounce"), times(b)):
            yield binary, line, b, kind, at, 2e-6
        yield binary, line, b, "short", START - 200, 2e-6


def check():
    with (HERE / "hotplug_guard.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    expected = {(line.name, str(b), kind, f"{at:.2f}") for _, line, b, kind, at, _ in scenarios(None)}
    actual = {(x["line"], x["bits"], x["contact"], f"{float(x['at_us']):.2f}") for x in rows}
    assert len(rows) == len(actual) and actual == expected
    for bits, name in product(WORDS, ["empty", "charged"]):
        sample = [x for x in rows if int(x["bits"]) == bits and x["line"] == name]
        assert len(sample) == 28 and all(int(x["baseline_ok"]) for x in sample)
        for row in sample:
            valid = row["contact"] != "short"
            assert bool(int(row["decoded_ok"])) == valid, row
            assert bool(int(row["lost_decoded_ok"])) != valid, row
            if valid:
                assert row["ok_6v5"] == row["ok_9v5"] == "1", row
    print("PASS 156 insertions, six open references, six short controls")


if __name__ == "__main__":
    frames(3, scenarios, "hotplug_guard")
    check()

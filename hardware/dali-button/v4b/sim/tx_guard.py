from itertools import product

from linked_tx import CORNERS, Trial, evaluate
from transient import save, sweep


def controls():
    for part, store, capture in product((CORNERS[1], CORNERS[3]), (5.25, 5.75, 6, 6.1), (17, 19, 23, 24, 27)):
        yield Trial(part, "adj", -20, 22.5, store, capture_us=capture, tag=f"filter{capture}")
    yield Trial(CORNERS[3], "fixed", -20, 22.5, 5.25)
    for part, temperature, bus in product(CORNERS, (-20, 85), (9.5, 16, 22.5)):
        yield Trial(part, "adj", temperature, bus, 6, load=3, tag="load")


def corrected():
    for part, temp, supply in product(CORNERS, (-20, 85), (9.5, 16, 22.5)):
        for delay in (21, 27):
            yield Trial(part, "adj", temp, supply, 6, capture_us=delay, tag=f"equiv{delay}")
    for part, store in product((CORNERS[1], CORNERS[3]), (5.25, 5.75, 6.1)):
        for delay in (21, 27):
            yield Trial(part, "adj", -20, 22.5, store, capture_us=delay, tag=f"equiv{delay}")


def screen(legacy):
    rows = sweep(evaluate, controls() if legacy else corrected(), 3)
    save("tx_uncalibrated" if legacy else "tx_guard", rows)
    for row in rows:
        if not row["pass"]:
            print(row["case"], row["margin_us"])
    if any(not r["pass"] and r["initial_v"] >= 6 for r in rows):
        raise SystemExit("HOLD at or above the start gate")


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("--legacy", action="store_true")
    screen(parser.parse_args().legacy)

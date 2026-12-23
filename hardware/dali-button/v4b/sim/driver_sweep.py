import csv
import sys
from concurrent.futures import ThreadPoolExecutor

import bit_timing
import run


def test(entry):
    r, case = entry
    case["params"]["r8"] = r
    case["name"] += "_r" + r
    row = bit_timing.check((case, 417, 6))
    if case["name"].startswith("tx_") and not case["name"].startswith("tx_10_"):
        data = run.run_deck(run.write_deck(case))
        if data["_aborted"]:
            raise RuntimeError(case["name"])
        row.update(tfall_us=data["tfall"] * 1e6, trise_us=data["trise"] * 1e6)
    return dict(r8=r, **row)


if __name__ == "__main__":
    run.OUT.mkdir(exist_ok=True)
    cases = [(r, c) for r in ("3.3k", "3.6k", "3.9k", "4.3k", "4.7k") for c in bit_timing.corners()]
    with ThreadPoolExecutor(4) as pool:
        output = None
        for result in pool.map(test, cases):
            if not output:
                output = csv.DictWriter(sys.stdout, fieldnames=list(result), lineterminator="\n")
                output.writeheader()
            output.writerow(result)

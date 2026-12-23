from concurrent.futures import ThreadPoolExecutor
from math import ceil

import run
from bit_timing import corners, check
from linked_tx import release_offset
from transient import save


def evaluate(case):
    head = case["body"].split("Vdrv")[0]
    body = head + run.drv([run.T0], case.get("driver", 5)) + run.OPTS
    body += ".tran .2u .52m uic\n.meas tran first when v(rxo)=1.65 fall=1 td=300u\n"
    sample = dict(case, name="feedback_" + case["name"], body=body)
    data = run.run_deck(run.write_deck(sample))
    elapsed = ceil((data["first"] - run.T0) * 1e6) + 24
    trim = release_offset(elapsed)
    old = check((case, 417, 6))
    return check((case, 417, trim)) | dict(echo_us=elapsed, old_margin_us=old["margin_us"])


if __name__ == "__main__":
    run.OUT.mkdir(exist_ok=True)
    with ThreadPoolExecutor(3) as pool:
        save("bit_feedback", list(pool.map(evaluate, corners())))

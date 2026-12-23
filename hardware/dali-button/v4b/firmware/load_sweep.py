import argparse
import csv
from dataclasses import dataclass
from pathlib import Path

from cycle_budget import LOAD_LIMIT
from emulate import Speed, honest_mips, words
from load_emulate import FRESH_MS, US_PER_S, emulated, monitor, prepare, verify_traffic
from load_measure import breaches, measure

SLOWEST_HZ = 3788800
SLOWEST_MIPS = (1.804, 2.0, honest_mips(SLOWEST_HZ))
IMAGES = {"device": False, "provision": True}
FRAME_PERIOD_US = 23_000
PHASES = 16
FIELDS = ("image", "clock_hz", "mips", "phase_us", "sample_gap_ms", "gate_closures", "tim2_response_cycles",
          "tim2_limit_cycles", "transmit_load", "receive_load", "ok")


@dataclass(frozen=True)
class Case:
    image: str
    speed: Speed
    phase_us: float


def exercise(work, image, case):
    trace = work / "load.trace"
    provision = IMAGES[case.image]
    stdout = emulated(work, monitor(image, case.speed, trace, phase_s=case.phase_us / US_PER_S))
    verify_traffic(work, stdout, words(stdout), case.speed, provision)
    summary, _ = measure(work, case.speed.clock_hz)
    trace.unlink()
    found = breaches(summary)
    print(f"{'FAIL' if found else 'PASS'} {case.image} {case.speed} phase {case.phase_us:.0f} us: "
          f"gap {summary['adc_exact_pair_gap_ms']:.3f} ms, transmit {summary['transmit_load']}, "
          f"receive {summary['receive_load']}" + "".join(f"; {breach}" for breach in found), flush=True)
    values = (case.image, case.speed.clock_hz, round(case.speed.mips, 3), round(case.phase_us, 1),
              summary["adc_exact_pair_gap_ms"], summary["gate_closures"], summary["tim2_response_cycles"],
              summary["tim2_response_limit_cycles"], summary["transmit_load"], summary["receive_load"], int(not found))
    return dict(zip(FIELDS, values, strict=True))


def sweep(platform, out, images, speeds, phases):
    prepared = []
    for name in images:
        for speed in speeds:
            work = out / f"{name}-{speed.clock_hz}-{speed.mips:.3f}"
            prepared.append((name, speed, work, prepare(work, platform, speed, IMAGES[name], latency=False)))
    for name, speed, work, image in prepared:
        for index in range(phases):
            yield exercise(work, image, Case(name, speed, index * FRAME_PERIOD_US / phases))


def conclude(rows):
    failed = sum(not row["ok"] for row in rows)
    gap = max(row["sample_gap_ms"] for row in rows)
    print(f"{len(rows)} runs, {failed} failed: worst STORE gap {gap:.3f} ms, margin {FRESH_MS - gap:.3f} ms; "
          f"gate closed {sum(row['gate_closures'] for row in rows)} times; "
          f"TIM2 response {max(row['tim2_response_cycles'] for row in rows)} cycles; "
          f"transmit {max(row['transmit_load'] for row in rows)}, receive {max(row['receive_load'] for row in rows)} "
          f"of {LOAD_LIMIT}")
    if failed:
        raise SystemExit("FAIL traffic phase sweep")


def record(stream, results):
    writer = csv.DictWriter(stream, FIELDS, lineterminator="\n")
    writer.writeheader()
    rows = []
    for row in results:
        writer.writerow(row)
        stream.flush()
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser(description="Move the bus traffic over one frame period against the STORE sampling")
    parser.add_argument("platform", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--image", choices=IMAGES, action="append")
    parser.add_argument("--mips", type=float, action="append")
    parser.add_argument("--clock", type=int, default=SLOWEST_HZ)
    parser.add_argument("--phases", type=int, default=PHASES)
    args = parser.parse_args()
    out = args.out.resolve()
    speeds = [Speed(args.clock, mips) for mips in args.mips or SLOWEST_MIPS]
    out.mkdir(parents=True, exist_ok=True)
    with (out / "sweep.csv").open("w", newline="") as stream:
        conclude(record(stream, sweep(args.platform, out, args.image or IMAGES, speeds, args.phases)))


if __name__ == "__main__":
    main()

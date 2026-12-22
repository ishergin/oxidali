import argparse
import csv
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

from cycle_budget import (Clock, Invocation, account, cost, disassemble, observe, receive_load, steps, transmit_load,
                          EXCEPTION_ENTRY_CYCLES, EXCEPTION_EXIT_CYCLES, LOAD_LIMIT, TIMER_COUNTER, TIMER_CAPTURE,
                          TIMER_WRAP, RX_HALF_MIN_US, TX_HALF_US, LATE_US, CHECK_US)
from cycle_budget import HANDLERS as WIRE_HANDLERS
from emulate import MSI_HZ
from load_emulate import FRESH_MS, supply

HANDLERS = (*WIRE_HANDLERS, "service_irq")
FOREGROUND = "foreground"
OWNERS = (FOREGROUND, *HANDLERS)
ADC_DATA = 0x40012440
ADC_CR = 0x40012408
ADC_REG_ENABLE = 1 << 28
I2C_BASE = 0x40005400
REF_CAPTURE = 0x40010834
READ_ADC = "adc_data"
READ_REF = "reference_capture"
I2C_DATA = "i2c_data"
COUNTS = (READ_ADC, READ_REF, I2C_DATA)
ADC_POWERED = "adc_powered_ticks"


def classify_io(accesses):
    counts = Counter()
    for direction, target, _ in accesses:
        if direction == "Read" and target == ADC_DATA:
            counts[READ_ADC] += 1
        if direction == "Read" and target == REF_CAPTURE:
            counts[READ_REF] += 1
        if ((direction, target) == ("Read", I2C_BASE + 0x24) or
                (direction, target) == ("Write", I2C_BASE + 0x28)):
            counts[I2C_DATA] += 1
    return counts


def account_step(active, finished, instruction, symbol, spent, seen):
    size = len(active)
    if size:
        account(active, finished, instruction, symbol, spent, seen)
    return EXCEPTION_EXIT_CYCLES if len(active) < size else 0


def pairs(stream):
    old = next(stream, None)
    for step in stream:
        yield old, step[0]
        old = step
    if old:
        yield old, None


class Timeline:
    def __init__(self):
        self.clock = Clock()
        self.previous = None
        self.counts = Counter()
        self.intervals = []
        self.reads = defaultdict(list)
        self.capture_values = []
        self.adc_powered = False

    def record(self, accesses):
        seen = observe(self.clock, accesses)
        counts = classify_io(accesses)
        self.counts.update(counts)
        for name, count in counts.items():
            self.reads[name].extend([self.clock.now] * count)
        for direction, target, raw in accesses:
            if direction == "Write" and target == ADC_CR:
                self.adc_powered = bool(raw & ADC_REG_ENABLE)
            if direction == "Read" and target == TIMER_CAPTURE:
                self.capture_values.append(raw)
            if direction != "Read" or target != TIMER_COUNTER:
                continue
            if self.previous is not None and self.clock.now > self.previous:
                if self.adc_powered:
                    self.counts[ADC_POWERED] += self.clock.now - self.previous
                self.intervals.append((self.previous, self.clock.now, self.counts))
            if self.previous is None or self.clock.now > self.previous:
                self.counts = Counter()
            self.previous = self.clock.now
        return seen


def steps_measured(elf, trace):
    code, symbols = disassemble(elf)
    entries = {symbols[name]: name for name in HANDLERS}
    active, finished = [], []
    timeline = Timeline()
    masked, max_mask = None, 0
    for (address, accesses), following in pairs(steps(trace)):
        if address not in code and not active:
            continue
        instruction, symbol = code[address]
        spent = cost(instruction, address, following)
        entry = entries.get(address)
        if entry:
            active.append(Invocation(entry, start=timeline.clock.now))
            timeline.counts[entry] += EXCEPTION_ENTRY_CYCLES
        owner = active[-1].handler if active else FOREGROUND
        timeline.counts[owner] += spent
        seen = timeline.record(accesses)
        timeline.counts[owner] += account_step(active, finished, instruction, symbol, spent, seen)
        if instruction.mnemonic == "cpsid":
            masked = 0
        if masked is not None:
            masked += spent
        if instruction.mnemonic == "cpsie" and masked is not None:
            max_mask, masked = max(max_mask, masked), None
    return timeline, finished, max_mask


def reduce_bins(intervals, clock_hz):
    width = clock_hz / 1000
    bins = defaultdict(Counter)
    for start, end, counts in intervals:
        for number in range(int(start // width), int((end - 1) // width) + 1):
            overlap = min(end, (number + 1) * width) - max(start, number * width)
            if overlap <= 0:
                continue
            for owner in (*OWNERS, ADC_POWERED):
                bins[number][owner] += counts[owner] * overlap / (end - start)
        for name in COUNTS:
            bins[int(end // width)][name] += counts[name]
    return bins


def write_bins(output, bins):
    with output.open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(("timer_ms", *OWNERS, *COUNTS, ADC_POWERED))
        for number, counts in sorted(bins.items()):
            writer.writerow((number, *(round(counts[key], 2) for key in (*OWNERS, *COUNTS, ADC_POWERED))))


def service_statistics(invocations):
    return {handler: {"count": len(found), "max_cycles": max(found, default=0),
                      "mean_cycles": round(sum(found)/len(found), 1) if found else 0}
            for handler in HANDLERS
            for found in [[i.cycles for i in invocations if i.handler == handler]]}


def measured_windows(bins, clock_hz):
    width = clock_hz / 1000
    best = {}
    for span in (1, 5, 10, 20):
        combined = []
        for start in range(min(bins), max(bins) - span + 2):
            counts = sum((bins.get(i, Counter()) for i in range(start, start + span)), Counter())
            interrupt = sum(counts[owner] for owner in HANDLERS)
            combined.append((interrupt / (span * width), start, counts))
        share, start, counts = max(combined, key=lambda item: item[0])
        best[f"{span}ms"] = {"start_ms": start, "irq_share": round(share, 3),
                             "total_cpu_demand": round(sum(counts[owner] for owner in OWNERS) / (span * width), 3)}
    return best


def capture_latency(timeline, clocks, hz):
    if not clocks or len(clocks) != len(timeline.capture_values):
        raise ValueError(f"TIM2 hook/trace count mismatch: {len(clocks)} / {len(timeline.capture_values)}")
    delays = [(now - edge) % TIMER_WRAP * 1e6 / hz
              for now, edge in zip(clocks, timeline.capture_values)]
    if max(delays) >= RX_HALF_MIN_US:
        raise ValueError(f"TIM2 capture read latency {max(delays):.1f} us")
    return delays


def verify_capture(work, timeline, metadata):
    if not metadata["latency"]:
        return {}
    clocks = list(map(int, re.findall(r"^CTREAD (\d+)$", (work/"monitor.log").read_text(), re.M)))
    delays = capture_latency(timeline, clocks, metadata["clock_hz"])
    return {"tim2_capture_reads": len(delays), "tim2_capture_max_read_latency_us": round(max(delays), 3)}


def timer_start_ms(log, timeline, metadata):
    stamps = [float(at) * metadata["dilation"] for at in re.findall(r"^ADCREAD (\d+\.\d+)$", log, re.M)]
    starts = [stamp - tick / metadata["clock_hz"] for stamp, tick in zip(stamps, timeline.reads[READ_ADC], strict=True)]
    return round(min(starts) * 1e3, 3)


def verify_freshness(work, timeline, metadata):
    log = (work/"monitor.log").read_text()
    reads = len(re.findall(r"^ADCREAD ", log, re.M))
    if reads != len(timeline.reads[READ_ADC]):
        raise ValueError(f"ADC hook/trace count mismatch: {reads} / {len(timeline.reads[READ_ADC])}")
    gap_ms, closures = supply(log, metadata["dilation"])
    return {"timer_start_ms": timer_start_ms(log, timeline, metadata), "frames_ms": metadata["frames_ms"],
            "adc_exact_pair_gap_ms": round(gap_ms, 3), "gate_closures": closures,
            "adc_freshness_ok": gap_ms < FRESH_MS and not closures}


def verify_loads(invocations, clock_hz):
    wire = [invocation for invocation in invocations if invocation.handler in WIRE_HANDLERS]
    loads = {"transmit_load": transmit_load(wire, clock_hz), "receive_load": receive_load(wire, clock_hz)}
    if not all(edges for _, edges in loads.values()):
        raise ValueError(f"no transmitted or no received frame in the trace: {loads}")
    return {name: round(share, 3) for name, (share, _) in loads.items()}


def coincidences(bins):
    def together(*keys):
        return [ms for ms, counts in bins.items() if all(counts[key] for key in keys)]

    return {"co_load_ms": together("timer_irq", "reference_irq", READ_ADC, I2C_DATA),
            "ref_with_i2c_ms": together("reference_irq", I2C_DATA),
            "dali_ref_adc_ms": together("timer_irq", "reference_irq", READ_ADC),
            "dali_ref_adc_powered_ms": together("timer_irq", "reference_irq", ADC_POWERED)}


def measure(work, clock_hz):
    metadata = json.loads((work / "run.json").read_text())
    if metadata["clock_hz"] != clock_hz:
        raise ValueError("Trace frequency does not match run metadata")
    timeline, invocations, max_mask = steps_measured(work / "db4b-device.elf", work / "load.trace")
    stats = service_statistics(invocations)
    bins = reduce_bins(timeline.intervals, clock_hz)
    response_limit = min(RX_HALF_MIN_US, TX_HALF_US - LATE_US - CHECK_US) * clock_hz / 1e6
    summary = {"clock_hz": clock_hz, "handler": stats, "max_masked_cycles": max_mask,
               "tim2_response_cycles": stats["timer_irq"]["max_cycles"] + max_mask,
               "tim2_response_limit_cycles": int(response_limit),
               "adc_reads": len(timeline.reads[READ_ADC]), "i2c_byte_accesses": len(timeline.reads[I2C_DATA]),
               "reference_capture_reads": len(timeline.reads[READ_REF]), **coincidences(bins),
               "worst_interrupt_windows": measured_windows(bins, clock_hz),
               **verify_loads(invocations, clock_hz), **verify_freshness(work, timeline, metadata),
               **verify_capture(work, timeline, metadata)}
    return summary, bins


def breaches(summary):
    found = []
    if summary["tim2_response_cycles"] >= summary["tim2_response_limit_cycles"]:
        found.append(f"TIM2 response {summary['tim2_response_cycles']} of {summary['tim2_response_limit_cycles']} cycles")
    if not summary["adc_freshness_ok"]:
        found.append(f"STORE sample {summary['adc_exact_pair_gap_ms']:.3f} ms old of {FRESH_MS:.0f}, "
                     f"transmit gate closed {summary['gate_closures']} times")
    found += [f"{name} {summary[name]:.3f} of {LOAD_LIMIT}" for name in ("transmit_load", "receive_load")
              if summary[name] > LOAD_LIMIT]
    return found


def report(work, clock_hz, output):
    summary, bins = measure(work, clock_hz)
    write_bins(output / "load_bins.csv", bins)
    (output / "cycle_summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    if found := breaches(summary):
        raise ValueError("; ".join(found))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("work", type=Path)
    parser.add_argument("--clock", type=int, default=MSI_HZ)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report(args.work, args.clock, args.out)

import argparse
import csv
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

from cycle_budget import (Clock, Invocation, account, cost, disassemble, steps,
                          EXCEPTION_ENTRY_CYCLES, EXCEPTION_EXIT_CYCLES, TIMER_COUNTER, TIMER_CAPTURE,
                          TIMER_WRAP, RX_HALF_MIN_US, TX_HALF_US, LATE_US, CHECK_US, STORE, source_constant)
from emulate import MSI_HZ

HANDLERS = ("timer_irq", "reference_irq", "wire_service", "service_irq")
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


def account_step(active, finished, instruction, symbol, spent):
    size = len(active)
    if size:
        account(active, finished, instruction, symbol, spent, None)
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
            if self.clock.raw is None:
                self.clock.now = raw
            self.clock.read(raw)
            if self.previous is not None and self.clock.now > self.previous:
                if self.adc_powered:
                    self.counts[ADC_POWERED] += self.clock.now - self.previous
                self.intervals.append((self.previous, self.clock.now, self.counts))
                self.counts = Counter()
            self.previous = self.clock.now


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
            active.append(Invocation(entry))
            timeline.counts[entry] += EXCEPTION_ENTRY_CYCLES
        owner = active[-1].handler if active else FOREGROUND
        timeline.counts[owner] += spent
        timeline.counts[owner] += account_step(active, finished, instruction, symbol, spent)
        if instruction.mnemonic == "cpsid":
            masked = 0
        if masked is not None:
            masked += spent
        if instruction.mnemonic == "cpsie" and masked is not None:
            max_mask, masked = max(max_mask, masked), None
        timeline.record(accesses)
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


def adc_pair_gaps(timeline, stamps, dilation):
    if len(stamps) != len(timeline.reads[READ_ADC]) or len(stamps) < 4 or len(stamps) % 2:
        raise ValueError(f"ADC hook/trace count mismatch: {len(stamps)} / {len(timeline.reads[READ_ADC])}")
    gaps = [(b-a)*dilation*1e3 for a,b in zip(stamps[1::2], stamps[3::2])]
    return gaps


def hook_statistics(work, timeline, clock_hz):
    metadata_path = work / "run.json"
    if not metadata_path.exists() or not (metadata := json.loads(metadata_path.read_text()))["latency"]:
        return {}
    if metadata["clock_hz"] != clock_hz:
        raise ValueError("Trace frequency does not match run metadata")
    log = (work/"monitor.log").read_text()
    clocks = list(map(int, re.findall(r"^CTREAD (\d+)$", log, re.M)))
    stamps = list(map(float, re.findall(r"^ADCREAD (\d+\.\d+)$", log, re.M)))
    delays = capture_latency(timeline, clocks, clock_hz)
    gaps = adc_pair_gaps(timeline, stamps, metadata["dilation"])
    limit_ms = source_constant("STORE_FRESH_US", STORE) / 1000
    return {"tim2_capture_reads": len(delays), "tim2_capture_max_read_latency_us": round(max(delays), 3),
            "adc_exact_pair_gap_ms": round(max(gaps), 3), "adc_freshness_ok": max(gaps) < limit_ms}


def report(work, clock_hz, output):
    timeline, invocations, max_mask = steps_measured(work / "db4b-device.elf", work / "load.trace")
    stats = service_statistics(invocations)
    bins = reduce_bins(timeline.intervals, clock_hz)
    write_bins(output / "load_bins.csv", bins)
    overlapping = [ms for ms, c in bins.items()
                   if c["timer_irq"] and c["reference_irq"] and c[READ_ADC] and c[I2C_DATA]]
    ref_and_i2c = [ms for ms, c in bins.items() if c["reference_irq"] and c[I2C_DATA]]
    dali_overlap = [ms for ms, c in bins.items()
                    if c["timer_irq"] and c["reference_irq"] and c[READ_ADC]]
    powered_overlap = [ms for ms, c in bins.items()
                       if c["timer_irq"] and c["reference_irq"] and c[ADC_POWERED]]
    adc = timeline.reads[READ_ADC]
    max_gap = max((b - a for a, b in zip(adc[1::2], adc[3::2])), default=0)
    response_cycles = stats["timer_irq"]["max_cycles"] + max_mask
    response_limit = min(RX_HALF_MIN_US, TX_HALF_US - LATE_US - CHECK_US) * clock_hz / 1e6
    if response_cycles >= response_limit:
        raise ValueError(f"TIM2 response {response_cycles} cycles exceeds {response_limit:.0f}")
    summary = {"clock_hz": clock_hz, "handler": stats, "max_masked_cycles": max_mask,
               "tim2_response_cycles": response_cycles, "tim2_response_limit_cycles": int(response_limit),
               "adc_reads": len(adc), "adc_max_pair_gap_ms_approx": round(max_gap / clock_hz * 1000, 3),
               "i2c_byte_accesses": len(timeline.reads[I2C_DATA]),
               "reference_capture_reads": len(timeline.reads[READ_REF]),
               "co_load_ms": overlapping, "ref_with_i2c_ms": ref_and_i2c, "dali_ref_adc_ms": dali_overlap,
               "dali_ref_adc_powered_ms": powered_overlap,
               "worst_interrupt_windows": measured_windows(bins, clock_hz)}
    summary.update(hook_statistics(work, timeline, clock_hz))
    (output / "cycle_summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    if summary.get("adc_freshness_ok") is False:
        raise ValueError(f"ADC pair gap {summary['adc_exact_pair_gap_ms']:.3f} ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("work", type=Path)
    parser.add_argument("--clock", type=int, default=MSI_HZ)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report(args.work, args.clock, args.out)

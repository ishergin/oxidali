import argparse
import re
import subprocess
from dataclasses import dataclass, field
from pathlib import Path

from emulate import HERE, MSI_HZ

EXCEPTION_ENTRY_CYCLES = 15
EXCEPTION_EXIT_CYCLES = 13
LOAD_LIMIT = 0.9
EDGE_HANDLER = "timer_irq"
DEFERRED_HANDLER = "wire_service"
HANDLERS = (EDGE_HANDLER, "reference_irq", "sampler_irq", DEFERRED_HANDLER)
CAPTURE = "capture_edge"
COMPARE = "tx_compare"
DEADLINE = "wire_deadline"
TIMER_COUNTER = 0x40000024
TIMER_CAPTURE = 0x40000034
TIMER_WRAP = 1 << 16
TIMER_COMPARES = (0x40000038, 0x4000003C, 0x40000040)
TRACE_PC = re.compile(r"^(?:Couldn't disassemble opcode at PC )?0x([0-9A-Fa-f]+)")
TRACE_IO = re.compile(r"^MemoryIO(Read|Write) with address 0x([0-9A-Fa-f]+), value 0x([0-9A-Fa-f]+)")
LOCAL_JUMP = re.compile(r"<(.+)\+0x[0-9a-f]+>")
LISTING = re.compile(r"^\s*([0-9a-f]+):\s+((?:[0-9a-f]{4} )+)\s*(\S+)\s*(.*)$")
SYMBOL = re.compile(r"^([0-9a-f]+) <([^>]+)>:$")
LOADS = ("ldr", "ldrb", "ldrh", "ldrsb", "ldrsh", "str", "strb", "strh")
BRANCHES = ("b", "beq", "bne", "bcs", "bhs", "bcc", "blo", "bmi", "bpl", "bvs", "bvc", "bhi", "bls",
            "bge", "blt", "bgt", "ble")
FIXED_CYCLES = {"bl": 3, "blx": 3, "bx": 3, "dsb": 3, "dmb": 3, "isb": 3, "mrs": 3, "msr": 3}
LOAD_CYCLES = 2
LINK = HERE.parents[3] / "crates/dali2rust-button-link/src"
TIMING, STORE = LINK / "wire/timing.rs", LINK / "store.rs"
TAKEN_BRANCH_CYCLES = 2
POP_PC_EXTRA_CYCLES = 2


def source_constant(name, source=TIMING):
    return int(re.search(rf"\bconst {name}: \w+ = ([\d_]+);", source.read_text())[1])


TX_HALF_US = source_constant("TX_HALF_US")
CHECK_US = source_constant("CHECK_US")
LATE_US = source_constant("LATE_US")
RX_HALF_MIN_US = source_constant("RX_HALF_MIN")
RX_STOP_US = source_constant("RX_STOP_US")
EVENT_COUNT = source_constant("EVENT_COUNT", HERE / "src/mcu/edges.rs")
LOAD_WINDOW_US = EVENT_COUNT * RX_HALF_MIN_US


def cycles_in(us, clock_hz=MSI_HZ):
    return int(us * clock_hz / 1e6)


RESPONSE_BUDGET_CYCLES = min(cycles_in(RX_HALF_MIN_US), cycles_in(TX_HALF_US - LATE_US - CHECK_US))


@dataclass
class Instruction:
    size: int
    mnemonic: str
    operands: str


@dataclass
class Invocation:
    handler: str
    cycles: int = EXCEPTION_ENTRY_CYCLES + EXCEPTION_EXIT_CYCLES
    depth: int = 0
    symbols: set = field(default_factory=set)
    captured: int | None = None
    start: int = 0
    dated: bool = False

    def overlap(self, begin, end):
        return max(0, min(self.start + self.cycles, end) - max(self.start, begin))


@dataclass
class Clock:
    raw: int | None = None
    now: int = 0

    def read(self, value):
        self.now = value if self.raw is None else self.now + (value - self.raw) % TIMER_WRAP
        self.raw = value

    def at(self, value):
        if self.raw is None:
            return value
        offset = (value - self.raw) % TIMER_WRAP
        return self.now + (offset - TIMER_WRAP if offset >= TIMER_WRAP // 2 else offset)


class Mask:
    def __init__(self):
        self.spent, self.saved = None, []

    def step(self, instruction, spent):
        name, ended = instruction.mnemonic, None
        primask = "primask" in instruction.operands.lower()
        if name == "mrs" and primask:
            self.saved.append(self.spent is not None)
        if name == "cpsid" and self.spent is None:
            self.spent = 0
        if self.spent is not None:
            self.spent += spent
        if name == "cpsie" or name == "msr" and primask and not (self.saved and self.saved.pop()):
            ended, self.spent = self.spent, None
        return ended or 0


@dataclass
class Measurement:
    invocations: list = field(default_factory=list)
    masked: int = 0
    lead: tuple = (0, TIMER_WRAP)


def verify_local(instruction, function):
    jump = LOCAL_JUMP.search(instruction.operands) if instruction.mnemonic == "bl" else None
    if jump and jump[1] != function:
        raise ValueError(f"{function} jumps with bl into the middle of {jump[1]}")


def disassemble(elf):
    listing = subprocess.check_output(
        ["objdump", "-d", "--triple=thumbv6m-none-eabi", "--mcpu=cortex-m0plus", str(elf)], text=True)
    return parse_listing(listing)


def parse_listing(listing):
    code, symbols, current = {}, {}, None
    for line in listing.splitlines():
        if match := SYMBOL.match(line):
            current = match[2]
            symbols[current] = int(match[1], 16)
        elif (match := LISTING.match(line)) and current:
            instruction = Instruction(len(match[2].split()) * 2, match[3], match[4])
            verify_local(instruction, current)
            code[int(match[1], 16)] = (instruction, current)
    return code, symbols


def register_count(operands):
    count = 0
    for part in operands.strip("{} ").split(","):
        bounds = re.findall(r"\d+", part)
        count += int(bounds[1]) - int(bounds[0]) + 1 if "-" in part and len(bounds) == 2 else 1
    return count


def cost(instruction, address, next_address):
    mnemonic, operands = instruction.mnemonic, instruction.operands
    if mnemonic in FIXED_CYCLES:
        return FIXED_CYCLES[mnemonic]
    if mnemonic in LOADS:
        return LOAD_CYCLES
    if mnemonic in ("push", "pop", "ldm", "stm", "ldmia", "stmia"):
        registers = register_count(operands.split("}")[0].split("{")[-1])
        return 1 + registers + (POP_PC_EXTRA_CYCLES if mnemonic == "pop" and "pc" in operands else 0)
    if mnemonic in BRANCHES:
        return TAKEN_BRANCH_CYCLES if next_address != address + instruction.size else 1
    if re.match(r"^(mov|add)s?$", mnemonic) and operands.startswith("pc"):
        return TAKEN_BRANCH_CYCLES
    return 1


def calls(instruction):
    return instruction.mnemonic in ("bl", "blx") and not LOCAL_JUMP.search(instruction.operands)


def returns(instruction):
    if instruction.mnemonic == "pop":
        return "pc" in instruction.operands
    return instruction.mnemonic == "bx"


def steps(trace):
    address, accesses = None, []
    with open(trace) as stream:
        for line in stream:
            if match := TRACE_PC.match(line):
                if address is not None:
                    yield address, accesses
                address, accesses = int(match[1], 16), []
            elif match := TRACE_IO.match(line):
                accesses.append((match[1], int(match[2], 16), int(match[3], 16)))
    if address is not None:
        yield address, accesses


def observe(clock, accesses):
    captured, now = None, None
    for direction, target, value in accesses:
        if direction == "Read" and target == TIMER_COUNTER:
            clock.read(value)
            now = clock.now
        elif direction == "Read" and target == TIMER_CAPTURE:
            captured = now = clock.at(value)
    return captured, now


def account(active, finished, instruction, symbol, spent, seen):
    captured, now = seen
    current = active[-1]
    current.cycles += spent
    if captured is not None and current.captured is None:
        current.captured = captured
    if now is not None and not current.dated:
        current.start, current.dated = now, True
    current.symbols.add(symbol)
    if calls(instruction):
        current.depth += 1
    elif returns(instruction):
        current.depth -= 1
        if current.depth < 0:
            finished.append(active.pop())


def handler_entries(symbols, handlers):
    if missing := [name for name in handlers if name not in symbols]:
        raise ValueError(f"the image has no {', '.join(missing)}")
    return {symbols[name]: name for name in handlers}


def measure(elf, trace):
    code, symbols = disassemble(elf)
    entries = handler_entries(symbols, HANDLERS)
    result, active, mask, since_counter, clock = Measurement(), [], Mask(), None, Clock()
    stream = steps(trace)
    step = next(stream, None)
    while step is not None:
        address, accesses = step
        step = next(stream, None)
        following = step[0] if step else None
        if address not in code and not active:
            continue
        if address in entries:
            active.append(Invocation(entries[address], start=clock.now))
        instruction, symbol = code[address]
        spent = cost(instruction, address, following)
        seen = observe(clock, accesses)
        if active:
            account(active, result.invocations, instruction, symbol, spent, seen)
        if instruction.mnemonic == "cpsid" and mask.spent is None:
            since_counter = None
        result.masked = max(result.masked, mask.step(instruction, spent))
        if mask.spent is not None:
            if since_counter is not None:
                since_counter += spent
            touched = {(direction, target): value for direction, target, value in accesses}
            compares = [value for (direction, target), value in touched.items()
                        if direction == "Write" and target in TIMER_COMPARES]
            if ("Read", TIMER_COUNTER) in touched:
                since_counter = 0
            elif since_counter is not None and compares:
                written = (since_counter, (compares[0] - clock.raw) % TIMER_WRAP)
                result.lead = min(result.lead, written, key=lambda lead: lead[1] - lead[0])
                since_counter = None
    return result


def kind(invocation, transmit):
    captured, compared = CAPTURE in invocation.symbols, COMPARE in invocation.symbols
    if captured and compared:
        return "tx compare and echo"
    if compared:
        return "tx compare"
    if captured:
        return "tx echo" if transmit else "rx edge"
    return "deadline" if DEADLINE in invocation.symbols else "other"


def microseconds(cycles):
    return cycles * 1e6 / MSI_HZ


def frames(invocations, clock_hz=MSI_HZ):
    captures = [(i, invocation.captured) for i, invocation in enumerate(invocations)
                if invocation.captured is not None]
    frame = captures[:1]
    for capture in captures[1:]:
        if capture[1] - frame[-1][1] > cycles_in(RX_STOP_US, clock_hz):
            yield frame
            frame = []
        frame.append(capture)
    if frame:
        yield frame


def classified(invocations, clock_hz=MSI_HZ):
    for frame in frames(invocations, clock_hz):
        first, last = frame[0][0], frame[-1][0]
        yield frame, any(COMPARE in invocation.symbols for invocation in invocations[first:last + 1])


def transmitting(invocations):
    return {index for frame, transmit in classified(invocations) if transmit
            for index in range(frame[0][0], frame[-1][0] + 1)}


def receive_load(invocations, clock_hz=MSI_HZ):
    worst, edges = 0.0, 0
    for frame, sent in classified(invocations, clock_hz):
        if len(frame) < 2 or sent:
            continue
        first, last = frame[0][1], frame[-1][1]
        span = min(last - first, (len(frame) - 1) * cycles_in(RX_HALF_MIN_US, clock_hz))
        busy = sum(invocation.overlap(first, last) for invocation in invocations)
        if busy / span > worst:
            worst, edges = busy / span, len(frame)
    return worst, edges


def transmit_load(invocations, clock_hz=MSI_HZ):
    window = cycles_in(LOAD_WINDOW_US, clock_hz)
    worst, edges = 0.0, 0
    for frame, sent in classified(invocations, clock_hz):
        for _, begin in frame if sent else ():
            share = sum(invocation.overlap(begin, begin + window) for invocation in invocations) / window
            if share > worst:
                worst, edges = share, sum(begin <= at < begin + window for _, at in frame)
    return worst, edges


def check(failures, label, value, budget, text):
    verdict = "ok" if value <= budget else "OVER"
    print(f"{label} {text}, budget {budget} {verdict}")
    if value > budget:
        failures.append(label)


def report_trace(trace, failures):
    measured = measure(trace.with_suffix(".elf"), trace)
    if not any(i.handler == EDGE_HANDLER for i in measured.invocations):
        raise ValueError(f"{trace.stem} contains no TIM2 interrupt")
    sent = transmitting(measured.invocations)
    if trace.stem != "rx-app" and trace.stem.startswith(("busy-", "tx-")) and not sent:
        raise ValueError(f"{trace.stem} contains no transmit activity")
    worst = {}
    for index, invocation in enumerate(measured.invocations):
        key = kind(invocation, index in sent) if invocation.handler == EDGE_HANDLER else invocation.handler
        cycles, count = worst.get(key, (0, 0))
        worst[key] = (max(cycles, invocation.cycles), count + 1)
    for name, (cycles, count) in sorted(worst.items()):
        print(f"{trace.stem} {name}: worst {cycles} cycles {microseconds(cycles):.1f} us over {count} entries")
    edge = max((cycles for name, (cycles, _) in worst.items() if name not in HANDLERS), default=0)
    response = edge + measured.masked
    check(failures, f"{trace.stem} response", response, RESPONSE_BUDGET_CYCLES,
          f"worst {EDGE_HANDLER} {edge} + masked {measured.masked} = {response} cycles "
          f"{microseconds(response):.1f} us")
    for name, load, part in (
            ("transmit", transmit_load, f"{LOAD_WINDOW_US} us from an edge"),
            ("receive", receive_load, f"frame with every edge {RX_HALF_MIN_US} us apart")):
        share, edges = load(measured.invocations)
        if edges:
            check(failures, f"{trace.stem} {name} load", round(share, 3), LOAD_LIMIT,
                  f"handlers take {share:.3f} of the busiest {part}, {edges} edges")
    spent, lead = measured.lead
    check(failures, f"{trace.stem} lead", spent, lead,
          f"tightest compare is written {spent} cycles after the counter read that set it {lead} ticks ahead")


def report(directory, partial=False):
    from emulate_tx import SCENARIOS

    failures = []
    traces = sorted(Path(directory).glob("*.trace"))
    if not traces:
        raise SystemExit(f"FAIL cycle budget: no traces in {directory}")
    if not partial:
        expected = {"rx-app"} | {s.name for s in SCENARIOS}
        missing = expected - {f.stem for f in traces}
        if missing:
            raise SystemExit("FAIL cycle budget, missing " + ", ".join(sorted(missing)))
    for trace in traces:
        report_trace(trace, failures)
    if failures:
        raise SystemExit("FAIL cycle budget: " + ", ".join(failures))
    print("PASS partial cycle analysis" if partial else "PASS cycle budget")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("traces", type=Path)
    parser.add_argument("--partial", action="store_true")
    args = parser.parse_args()
    report(args.traces, args.partial)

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
HANDLERS = (EDGE_HANDLER, DEFERRED_HANDLER)
CAPTURE = "capture_edge"
COMPARE = "tx_compare"
DEADLINE = "wire_deadline"
TIMER_COUNTER = 0x40000024
TIMER_CAPTURE = 0x40000034
TIMER_WRAP = 1 << 16
TIMER_COMPARES = (0x40000038, 0x4000003C, 0x40000040)
TRACE_PC = re.compile(r"^(?:Couldn't disassemble opcode at PC )?0x([0-9A-Fa-f]+)")
TRACE_IO = re.compile(r"^MemoryIO(Read|Write) with address 0x([0-9A-Fa-f]+), value 0x([0-9A-Fa-f]+)")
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


def cycles_in(us):
    return int(us * MSI_HZ / 1e6)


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


@dataclass
class Clock:
    raw: int | None = None
    now: int = 0

    def read(self, value):
        self.now += 0 if self.raw is None else (value - self.raw) % TIMER_WRAP
        self.raw = value

    def at(self, value):
        if self.raw is None:
            return value
        offset = (value - self.raw) % TIMER_WRAP
        return self.now + (offset - TIMER_WRAP if offset >= TIMER_WRAP // 2 else offset)


@dataclass
class Measurement:
    invocations: list = field(default_factory=list)
    masked: int = 0
    lead: tuple = (0, TIMER_WRAP)


def disassemble(elf):
    listing = subprocess.check_output(
        ["objdump", "-d", "--triple=thumbv6m-none-eabi", "--mcpu=cortex-m0plus", str(elf)], text=True)
    code, symbols, current = {}, {}, None
    for line in listing.splitlines():
        if match := SYMBOL.match(line):
            current = match[2]
            symbols[current] = int(match[1], 16)
        elif (match := LISTING.match(line)) and current:
            code[int(match[1], 16)] = (Instruction(len(match[2].split()) * 2, match[3], match[4]), current)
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
    return instruction.mnemonic in ("bl", "blx") and "+0x" not in instruction.operands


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


def account(active, finished, instruction, symbol, spent, captured):
    current = active[-1]
    current.cycles += spent
    if captured is not None and current.captured is None:
        current.captured = captured
    current.symbols.add(symbol)
    if calls(instruction):
        current.depth += 1
    elif returns(instruction):
        current.depth -= 1
        if current.depth < 0:
            finished.append(active.pop())


def measure(elf, trace):
    code, symbols = disassemble(elf)
    entries = {symbols[name]: name for name in HANDLERS if name in symbols}
    result, active, masked, since_counter, clock = Measurement(), [], None, None, Clock()
    stream = steps(trace)
    step = next(stream, None)
    while step is not None:
        address, accesses = step
        step = next(stream, None)
        following = step[0] if step else None
        if address not in code and not active:
            continue
        if address in entries:
            active.append(Invocation(entries[address]))
        instruction, symbol = code[address]
        spent = cost(instruction, address, following)
        captured = None
        for direction, target, value in accesses:
            if direction == "Read" and target == TIMER_COUNTER:
                clock.read(value)
            elif direction == "Read" and target == TIMER_CAPTURE:
                captured = clock.at(value)
        if active:
            account(active, result.invocations, instruction, symbol, spent, captured)
        if instruction.mnemonic == "cpsid":
            masked, since_counter = 0, None
        elif instruction.mnemonic == "cpsie" and masked is not None:
            result.masked = max(result.masked, masked + spent)
            masked = None
        if masked is not None:
            masked += spent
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


def frames(invocations):
    captures = [(i, invocation.captured) for i, invocation in enumerate(invocations)
                if invocation.captured is not None]
    frame = captures[:1]
    for capture in captures[1:]:
        if capture[1] - frame[-1][1] > cycles_in(RX_STOP_US):
            yield frame
            frame = []
        frame.append(capture)
    if len(frame) > 1:
        yield frame


def classified(invocations):
    for frame in frames(invocations):
        first, last = frame[0][0], frame[-1][0]
        yield frame, any(COMPARE in invocation.symbols for invocation in invocations[first:last + 1])


def transmitting(invocations):
    return {index for frame, transmit in classified(invocations) if transmit
            for index in range(frame[0][0], frame[-1][0] + 1)}


def load(invocations, transmit):
    worst, edges = 0.0, 0
    for frame, sent in classified(invocations):
        if len(frame) < 2 or sent != transmit:
            continue
        shortest = (len(frame) - 1) * cycles_in(RX_HALF_MIN_US)
        span = frame[-1][1] - frame[0][1] if transmit else min(frame[-1][1] - frame[0][1], shortest)
        busy = sum(invocation.cycles for invocation in invocations[frame[0][0]:frame[-1][0]])
        if busy / span > worst:
            worst, edges = busy / span, len(frame)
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
        key = kind(invocation, index in sent) if invocation.handler == EDGE_HANDLER else DEFERRED_HANDLER
        cycles, count = worst.get(key, (0, 0))
        worst[key] = (max(cycles, invocation.cycles), count + 1)
    for name, (cycles, count) in sorted(worst.items()):
        print(f"{trace.stem} {name}: worst {cycles} cycles {microseconds(cycles):.1f} us over {count} entries")
    edge = max((cycles for name, (cycles, _) in worst.items() if name != DEFERRED_HANDLER), default=0)
    response = edge + measured.masked
    check(failures, f"{trace.stem} response", response, RESPONSE_BUDGET_CYCLES,
          f"worst {EDGE_HANDLER} {edge} + masked {measured.masked} = {response} cycles "
          f"{microseconds(response):.1f} us")
    for transmit, pace in ((True, "as sent"), (False, f"with every edge {RX_HALF_MIN_US} us apart")):
        share, edges = load(measured.invocations, transmit)
        if edges:
            check(failures, f"{trace.stem} {'transmit' if transmit else 'receive'} load", round(share, 3),
                  LOAD_LIMIT, f"handlers take {share:.3f} of the busiest frame, {edges} edges {pace}")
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

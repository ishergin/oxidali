import argparse
import bisect
import shutil
import subprocess
import tempfile
import re
from dataclasses import dataclass
from pathlib import Path

from cycle_budget import RX_HALF_MIN_US
from emulate import HERE, MSI_HZ, machine, platform_text, renode, speeds, symbols, verify_speed, words

ECHO_DELAY_US = 40
NOMINAL_HALF_US = 417
RETRY_GAP_US = 3900
BREAK_MIN_US = 1000
TIMESTAMP_RESOLUTION_US = 1
FOREIGN_HALF_US = RX_HALF_MIN_US + TIMESTAMP_RESOLUTION_US
RECOVERY_FRAME_AFTER_BREAK_US = 3000
RECHARGE_FRAMES_AFTER_BREAK_US = (10000, 25000)
STORE_DIP_AFTER_BREAK_US = 200
STORE_RESTORE_AFTER_BREAK_US = 100000
SHORT_FRAME = (0x01A0, 16)
LONG_FRAME = (0x123456, 24)
PLATFORM_FIXTURE = """
db4bEcho: Miscellaneous.Db4bEcho @ sysbus
    Rx -> gpioPortA@0
    StoreDip -> gpioPortB@0
gpioPortA:
    1 -> db4bEcho@0
"""


@dataclass
class Scenario:
    name: str
    description: str = ""
    collision: bool = False
    recovery_frame: tuple = None
    recharge_frames: tuple = ()
    expected: tuple = (1, 0, 0, 0, 0)
    run_s: float = 0.09

    @property
    def frames(self):
        return ((self.recovery_frame,) if self.recovery_frame else ()) + self.recharge_frames


SCENARIOS = (
    Scenario("tx-clean"),
    Scenario("tx-collision", " after collision break and retry", collision=True, expected=(1, 1, 1, 0, 0)),
    Scenario("busy-recovery-16", ", a 16-bit frame at 335 us half bits received during recovery, then the retry",
             collision=True, recovery_frame=SHORT_FRAME, expected=(1, 1, 0, 0, 0)),
    Scenario("busy-recovery-24", ", a 24-bit frame at 335 us half bits received during recovery, then the retry",
             collision=True, recovery_frame=LONG_FRAME, expected=(1, 1, 0, 0, 0)),
    Scenario("busy-recharge", ", 16- and 24-bit frames at 335 us half bits received during the recharge wait, "
             "retry only after the store recovers", collision=True, recharge_frames=(SHORT_FRAME, LONG_FRAME),
             expected=(1, 1, 0, 0, 0), run_s=0.2),
)


def foreign(frame, after_break_us):
    data, bits = frame
    return f"sysbus.db4bEcho QueueForeignFrame 0x{data:x} {bits} {FOREIGN_HALF_US} {after_break_us}"


def monitor(speed, scenario, trace):
    yield "include @EmulatorEcho.cs"
    yield from machine("db4b-emulator.elf", trace)
    yield f"sysbus.db4bEcho Dilation {speed.dilation!r}"
    yield f"sysbus.db4bEcho EchoDelayMicroseconds {ECHO_DELAY_US}"
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield speed.run_for(0.05)
    yield "sysbus.db4bEcho Peer true"
    yield speed.run_for(0.001)
    yield "sysbus.db4bEcho Peer false"
    yield speed.run_for(0.01)
    yield f"sysbus.db4bEcho InjectCollision {str(scenario.collision).lower()}"
    if scenario.recovery_frame:
        yield foreign(scenario.recovery_frame, RECOVERY_FRAME_AFTER_BREAK_US)
    for frame, after in zip(scenario.recharge_frames, RECHARGE_FRAMES_AFTER_BREAK_US):
        yield foreign(frame, after)
    if scenario.recharge_frames:
        yield f"sysbus.db4bEcho StoreDipMicroseconds {STORE_DIP_AFTER_BREAK_US}"
        yield f"sysbus.db4bEcho StoreRestoreMicroseconds {STORE_RESTORE_AFTER_BREAK_US}"
        yield "sysbus.db4bEcho DipStoreAfterBreak true"
    yield "sysbus.gpioPortB OnGPIO 12 false"
    yield speed.run_for(0.03)
    yield "sysbus.gpioPortB OnGPIO 12 true"
    yield speed.run_for(scenario.run_s)


def checks(work):
    layout = work / "offset.c"
    layout.write_text(
        '#include "capture.h"\n#include <stddef.h>\n#include <stdio.h>\n'
        'int main(void) { printf("%zu %zu %zu %zu %zu %zu %zu %zu\\n", offsetof(Board, tx),'
        'offsetof(Transmitter, sent), offsetof(Transmitter, collisions), offsetof(Transmitter, recovered),'
        'offsetof(Transmitter, faults), offsetof(Board, frames),'
        'offsetof(Board, rx) + offsetof(Receiver, last) + offsetof(Frame, data),'
        'offsetof(Board, rx) + offsetof(Receiver, last) + offsetof(Frame, bits)); }\n'
    )
    subprocess.run(["cc", "-I", str(HERE), str(layout), "-o", work / "offset"], check=True)
    values = list(map(int, subprocess.check_output([work / "offset"], text=True).split()))
    addrs = symbols(work / "db4b-emulator.elf")
    board = addrs["db4b_app"]
    transmitter = board + values.pop(0)
    counters = [transmitter + offset for offset in values[:4]]
    return counters + [addrs["db4b_status"]] + [board + offset for offset in values[4:]]


def verify_pulses(edges):
    t0 = edges[0][0]
    times = [at - t0 for at, _ in edges]
    levels = [v for _, v in edges]
    assert levels[0] and not levels[-1]
    for a, b in zip(times, times[1:]):
        width = b - a
        assert 400 <= width <= 433.3 or 800 <= width <= 866.7, width
    values = []
    for bit in range(25):
        left = levels[bisect.bisect_right(times, (2 * bit + .5) * NOMINAL_HALF_US) - 1]
        right = levels[bisect.bisect_right(times, (2 * bit + 1.5) * NOMINAL_HALF_US) - 1]
        assert left != right
        values.append(left)
    assert values[0]
    assert sum(value << (23 - i) for i, value in enumerate(values[1:])) == 0x008002


def device_edges(stdout, speed):
    return [(speed.bus_us(float(at)), value == "True")
            for at, value in re.findall(r"^EDGE ([0-9.Ee-]+) (True|False)$", stdout, re.M)]


def break_release(edges):
    return next(b[0] for a, b in zip(edges, edges[1:]) if a[1] and not b[1] and b[0] - a[0] >= BREAK_MIN_US)


def verify(work, speed, scenario, trace):
    trace_file = trace / f"{scenario.name}.trace" if trace else None
    commands = list(monitor(speed, scenario, trace_file))
    commands += [f"sysbus ReadDoubleWord 0x{x:x}" for x in checks(work)]
    if trace_file:
        shutil.copyfile(work / "db4b-emulator.elf", trace_file.with_suffix(".elf"))
    result = renode(work, commands)
    actual = words(result.stdout)
    last = scenario.frames[-1] if scenario.frames else actual[6:8]
    expected = scenario.expected + (len(scenario.frames),) + tuple(last)
    if result.returncode or actual != expected:
        raise SystemExit(f"FAIL at {speed} {scenario.name}: expected sent, collisions, recovered, faults, "
                         f"compare misses, frames, last data, last bits {expected}, read {actual}\n{result.stdout}")
    edges = device_edges(result.stdout, speed)
    restored = break_release(edges) + STORE_RESTORE_AFTER_BREAK_US if scenario.recharge_frames else None
    if scenario.collision:
        i = next(i for i, (a, b) in enumerate(zip(edges, edges[1:])) if b[0] - a[0] > RETRY_GAP_US)
        edges = edges[i + 1:]
    if restored is not None and edges[0][0] < restored:
        raise SystemExit(f"FAIL at {speed} {scenario.name}: retry at {edges[0][0]:.0f} us, "
                         f"before the store recovered at {restored:.0f} us")
    verify_pulses(edges)
    print(f"PASS at {speed} {scenario.name}: ARM TIM2 PA1 0x008002 and virtual PA0 echo"
          + scenario.description, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--trace", type=Path)
    args = parser.parse_args()
    trace = args.trace.resolve() if args.trace else None
    if trace:
        trace.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder).resolve()
        shutil.copyfile(HERE / "EmulatorEcho.cs", work / "EmulatorEcho.cs")
        for index, speed in enumerate(speeds(MSI_HZ)):
            verify_speed(work, args.platform, speed)
            subprocess.run(["sh", HERE / "build.sh", work, "app-test"], check=True)
            (work / "platform.repl").write_text(platform_text(args.platform, speed, PLATFORM_FIXTURE))
            for scenario in SCENARIOS:
                verify(work, speed, scenario, trace if index == 0 else None)

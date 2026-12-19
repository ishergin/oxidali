import argparse
import bisect
import shutil
import subprocess
import tempfile
import re
from pathlib import Path

from emulate import HERE, MSI_HZ, machine, platform_text, renode, speeds, symbols, verify_speed, words

ECHO_DELAY_US = 40
NOMINAL_HALF_US = 417
RETRY_GAP_US = 3900
PLATFORM_FIXTURE = """
db4bEcho: Miscellaneous.Db4bEcho @ sysbus
    Rx -> gpioPortA@0
gpioPortA:
    1 -> db4bEcho@0
"""


def monitor(speed, inject, trace):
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
    yield f"sysbus.db4bEcho InjectCollision {str(inject).lower()}"
    yield "sysbus.gpioPortB OnGPIO 12 false"
    yield speed.run_for(0.03)
    yield "sysbus.gpioPortB OnGPIO 12 true"
    yield speed.run_for(0.09)


def checks(work):
    layout = work / "offset.c"
    layout.write_text(
        '#include "capture.h"\n#include <stddef.h>\n#include <stdio.h>\n'
        'int main(void) { printf("%zu %zu %zu %zu %zu\\n", offsetof(Board, tx), offsetof(Transmitter, sent),'
        'offsetof(Transmitter, collisions), offsetof(Transmitter, recovered), offsetof(Transmitter, faults)); }\n'
    )
    subprocess.run(["cc", "-I", str(HERE), str(layout), "-o", work / "offset"], check=True)
    values = list(map(int, subprocess.check_output([work / "offset"], text=True).split()))
    addrs = symbols(work / "db4b-emulator.elf")
    address = addrs["db4b_app"] + values.pop(0)
    return [address + offset for offset in values] + [addrs["db4b_status"]]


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


def verify(work, speed, inject, trace):
    trace_file = trace / f"tx-{'collision' if inject else 'clean'}.trace" if trace else None
    commands = list(monitor(speed, inject, trace_file))
    commands += [f"sysbus ReadDoubleWord 0x{x:x}" for x in checks(work)]
    if trace_file:
        shutil.copyfile(work / "db4b-emulator.elf", trace_file.with_suffix(".elf"))
    result = renode(work, commands)
    actual = words(result.stdout)
    expected = (1, int(inject), int(inject), 0, 0)
    if result.returncode or actual != expected:
        raise SystemExit(f"FAIL at {speed}: expected sent, collisions, recovered, faults, compare misses "
                         f"{expected}, read {actual}\n{result.stdout}")
    edges = [(speed.bus_us(float(at)), value == "True")
             for at, value in re.findall(r"^EDGE ([0-9.Ee-]+) (True|False)$", result.stdout, re.M)]
    if inject:
        i = next(i for i, (a, b) in enumerate(zip(edges, edges[1:])) if b[0] - a[0] > RETRY_GAP_US)
        edges = edges[i + 1:]
    verify_pulses(edges)
    print(f"PASS at {speed}: ARM TIM2 PA1 0x008002 and virtual PA0 echo"
          + (" after collision break and retry" if inject else ""), flush=True)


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
            for inject in (False, True):
                verify(work, speed, inject, trace if index == 0 else None)

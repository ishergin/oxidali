import argparse
import bisect
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PLATFORM_FIXTURE = """
db4bEcho: Miscellaneous.Db4bEcho @ sysbus
    Rx -> gpioPortA@0
gpioPortA:
    1 -> db4bEcho@0
"""
MONITOR = """
include @EmulatorEcho.cs
mach create
machine LoadPlatformDescription @platform.repl
sysbus LoadELF @db4b-emulator.elf
sysbus.cpu VectorTableOffset 0x08000000
sysbus.cpu PerformanceInMips 4
logLevel 3
sysbus.gpioPortB OnGPIO 12 true
sysbus.gpioPortB OnGPIO 13 true
sysbus.gpioPortB OnGPIO 14 true
sysbus.gpioPortB OnGPIO 15 true
emulation RunFor "0.05"
sysbus.db4bEcho Peer true
emulation RunFor "0.001"
sysbus.db4bEcho Peer false
emulation RunFor "0.01"
sysbus.db4bEcho InjectCollision {inject}
sysbus.gpioPortB OnGPIO 12 false
emulation RunFor "0.03"
sysbus.gpioPortB OnGPIO 12 true
emulation RunFor "0.09"
"""


def checks(work):
    layout = work / "offset.c"
    layout.write_text(
        '#include "capture.h"\n#include <stddef.h>\n#include <stdio.h>\n'
        'int main(void) { printf("%zu %zu %zu %zu %zu\\n", offsetof(Board, tx), offsetof(Transmitter, sent),'
        'offsetof(Transmitter, collisions), offsetof(Transmitter, recovered), offsetof(Transmitter, faults)); }\n'
    )
    subprocess.run(["cc", "-I", str(HERE), str(layout), "-o", work / "offset"], check=True)
    values = list(map(int, subprocess.check_output([work / "offset"], text=True).split()))
    symbols = subprocess.check_output(["nm", work / "db4b-emulator.elf"], text=True)
    addrs = {name: int(addr, 16) for addr, name in re.findall(r"^(\w+) B (\w+)$", symbols, re.M)}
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
        left = levels[bisect.bisect_right(times, (2 * bit + .5) * 417) - 1]
        right = levels[bisect.bisect_right(times, (2 * bit + 1.5) * 417) - 1]
        assert left != right
        values.append(left)
    assert values[0]
    assert sum(value << (23 - i) for i, value in enumerate(values[1:])) == 0x008002


def verify(work, inject):
    commands = MONITOR.format(inject=str(inject).lower())
    commands += "".join(f"sysbus ReadDoubleWord 0x{x:x}\n" for x in checks(work))
    (work / "monitor.resc").write_text(commands)
    cfg = work / "renode.cfg"
    cfg.write_text(f"[general]\nhistory-path = {work}/history\n")
    result = subprocess.run(
        ["renode", "--console", "--disable-gui", "--plain", "--config", cfg,
         "-e", "include @monitor.resc; quit"], cwd=work, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, text=True, timeout=40
    )
    actual = tuple(int(x, 16) for x in re.findall(r"^0x([0-9a-fA-F]+)$", result.stdout, re.M))
    assert not result.returncode and actual == (1, int(inject), int(inject), 0, 0), result.stdout
    edges = [(float(part) * 1e6, value == "True")
             for part, value in re.findall(r"^EDGE 00:00:([0-9.]+) (True|False)$", result.stdout, re.M)]
    if inject:
        i = next(i for i, (a, b) in enumerate(zip(edges, edges[1:])) if b[0] - a[0] > 3900)
        edges = edges[i + 1:]
    verify_pulses(edges)
    print("PASS ARM TIM2 PA1 0x008002 and virtual PA0 echo" + (" after collision break and retry" if inject else ""),
          flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder).resolve()
        subprocess.run(["sh", HERE / "build.sh", work, "app-test"], check=True)
        shutil.copyfile(HERE / "EmulatorEcho.cs", work / "EmulatorEcho.cs")
        lines = [line.replace("frequency: 10000000", "frequency: 2097152")
                 if line.strip() == "frequency: 10000000" else line
                 for line in args.platform.read_text().splitlines() if "ApplySVD" not in line]
        (work / "platform.repl").write_text("\n".join(lines) + "\n" + PLATFORM_FIXTURE)
        for inject in (False, True):
            verify(work, inject)

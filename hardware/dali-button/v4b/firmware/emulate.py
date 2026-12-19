import argparse
import re
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXPECTED = (0xEBFFFCF4, 0x00FFFFFF, 0, 0, 0x01A0, 16, 1)
LISTEN_EXPECTED = (0xEBFFFCF2, 0xFFFFFFFF, 0x01A0, 16, 1, 1, 0)
APP_EXPECTED = (0xEBFFFCFA, 0x00FDFFFF, 0x01A0, 16, 1, 1, 0, 0, 0)
PATTERN = (1, *(0x01A0 >> shift & 1 for shift in range(15, -1, -1)))


def structure_address(work, profile):
    layout = work / "layout.c"
    layout.write_text(
        '#include "capture.h"\n#include <stddef.h>\n#include <stdio.h>\n'
        'int main(void) { printf("%zu %zu %zu %zu\\n", offsetof(Board, rx) + offsetof(Receiver, last),'
        'offsetof(Board, frames), offsetof(Listener, written), offsetof(Listener, overruns)); }\n'
    )
    subprocess.run(["cc", "-I", str(HERE), str(layout), "-o", str(work / "layout")], check=True)
    offsets = [int(x) for x in subprocess.check_output([work / "layout"], text=True).split()]
    image = {"listen": "db4b-listen.elf", "app": "db4b.elf", "poll": "db4b-poll.elf"}[profile]
    symbols = subprocess.check_output(["nm", work / image], text=True)
    locations = {name: int(addr, 16) for addr, name in re.findall(r"^(\w+) B (\w+)$", symbols, re.M)}
    base = locations[{"listen": "db4b_listen", "app": "db4b_app", "poll": "db4b"}[profile]]
    frame = [base + offsets[0], base + offsets[0] + 4, base + offsets[1]]
    if profile != "poll":
        result = frame + [base + offsets[2], base + offsets[3]]
        return result + [locations["db4b_status"] + 4, locations["db4b_status"] + 12] if profile == "app" else result
    return [locations["timing_faults"], locations["calibration_q8"]] + frame


def monitor(work, profile):
    yield "mach create"
    yield "machine LoadPlatformDescription @platform.repl"
    image = {"listen": "db4b-listen.elf", "app": "db4b.elf", "poll": "db4b-poll.elf"}[profile]
    yield f"sysbus LoadELF @{image}"
    yield "sysbus.cpu VectorTableOffset 0x08000000"
    yield f"sysbus.cpu PerformanceInMips {24 if profile == "poll" else 4}"
    yield "logLevel 3"
    yield "sysbus.gpioPortA OnGPIO 0 true"
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield 'emulation RunFor "0.300"'
    if profile != "poll":
        yield "sysbus.gpioPortA OnGPIO 0 false"
        yield 'emulation RunFor "0.001"'
        yield "sysbus.gpioPortA OnGPIO 0 true"
        yield 'emulation RunFor "0.008"'
    yield "sysbus ReadDoubleWord 0x50000000"
    yield "sysbus ReadDoubleWord 0x50000400"
    for bit in PATTERN:
        for high in (not bit, bool(bit)):
            yield f"sysbus.gpioPortA OnGPIO 0 {str(high).lower()}"
            yield 'emulation RunFor "0.000416"'
    yield "sysbus.gpioPortA OnGPIO 0 true"
    yield 'emulation RunFor "0.003"'
    for addr in structure_address(work, profile):
        yield f"sysbus ReadDoubleWord 0x{addr:x}"


def verify(work, platform, profile):
    timer_hz = 24000000 if profile == "poll" else 2097152
    target = "0" if profile == "app" else profile
    subprocess.run(["sh", HERE / "build.sh", work, target], check=True)
    local = [line.replace("frequency: 10000000", f"frequency: {timer_hz}")
             if line.strip() == "frequency: 10000000" else line
             for line in platform.read_text().splitlines() if "ApplySVD" not in line]
    (work / "platform.repl").write_text("\n".join(local) + "\n")
    (work / "monitor.resc").write_text("\n".join(monitor(work, profile)) + "\n")
    cfg = work / "renode.cfg"
    cfg.write_text(f"[general]\nhistory-path = {work}/history\n")
    result = subprocess.run(
        ["renode", "--console", "--disable-gui", "--plain", "--config", cfg,
         "-e", "include @monitor.resc; quit"],
        cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=45, text=True
    )
    actual = tuple(int(x, 16) for x in re.findall(r"^0x[0-9a-fA-F]+$", result.stdout, re.M))
    expected = {"listen": LISTEN_EXPECTED, "app": APP_EXPECTED, "poll": EXPECTED}[profile]
    if result.returncode or actual != expected:
        raise SystemExit(f"Expected {expected}, read {actual}\n{result.stdout}")
    if profile == "app":
        print("PASS combined ARM ELF reset, TIM2 PA0 receive, history and fail-closed TX gates")
    elif profile == "listen":
        print("PASS ARM ELF reset, PA0 0x01A0 through TIM2 capture and receive history")
    else:
        print("PASS ARM ELF reset, GPIO configuration, receive-only clock fallback and PA0 0x01A0 capture")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--listen", action="store_true")
    parser.add_argument("--app", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        verify(Path(folder).resolve(), args.platform, "app" if args.app else "listen" if args.listen else "poll")

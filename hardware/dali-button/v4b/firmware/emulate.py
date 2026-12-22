import argparse
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXPECTED = (0xEBFFFCF4, 0x00FFFFFF, 0, 0, 0x01A0, 16, 1)
LISTEN_EXPECTED = (0xEBFFFCF2, 0xFFFFFFFF, 0x01A0, 16, 1, 1, 0)
APP_EXPECTED = (0xEBFFFCFA, 0x00FDF3FF, 0x01A0, 16, 1, 1, 1, 0, 0)
PATTERN = (1, *(0x01A0 >> shift & 1 for shift in range(15, -1, -1)))
MSI_HZ = 4194304
LISTEN_MSI_HZ = 2097152
POLL_HZ = 24000000
CYCLES_PER_INSTRUCTION = 1.75
EMULATED_MIPS = 5
QUANTUM_SECONDS = 1 / (EMULATED_MIPS * 1e6)
SPEED_TOLERANCE = 0.01
SHORT_SLED, LONG_SLED = 1000, 2000
RENODE_TIMEOUT_S = 600
HALF_BIT_S = 0.000416
TIM2_DIER = 0x4000000C
TIM2_SR = 0x40000010
TIMER_IDLE_INTERRUPTS = 0x1B
PAD_CAPTURE = r"^(gpioPortA:[ \t]*\n)[ \t]+0 -> timer2@00[ \t]*\n"


def honest_mips(clock_hz):
    return clock_hz / CYCLES_PER_INSTRUCTION / 1e6

IMAGES = {"listen": "db4b-listen.elf", "app": "db4b.elf", "poll": "db4b-poll.elf"}
PROFILE_HZ = {"listen": LISTEN_MSI_HZ, "app": MSI_HZ, "poll": POLL_HZ}
MARGIN_MIPS = {LISTEN_MSI_HZ: 1.0, MSI_HZ: 2.0}


class Speed:
    def __init__(self, clock_hz, mips):
        self.clock_hz = clock_hz
        self.mips = mips
        self.dilation = EMULATED_MIPS / mips
        self.timer_hz = round(clock_hz * self.dilation)

    def run_for(self, bus_seconds):
        return f'emulation RunFor "{bus_seconds / self.dilation:.9f}"'

    def bus_us(self, virtual_seconds):
        return virtual_seconds * 1e6 * self.dilation

    def __str__(self):
        return f"{self.mips:.3f} MIPS"


def speeds(clock_hz):
    honest = Speed(clock_hz, honest_mips(clock_hz))
    return [honest, Speed(clock_hz, MARGIN_MIPS[clock_hz])] if clock_hz in MARGIN_MIPS else [honest]


def platform_text(platform, speed, fixture=""):
    lines = [line for line in platform.read_text().splitlines() if "ApplySVD" not in line]
    pattern = r"^(timer2:\s+Timers\.STM32_Timer @ sysbus 0x40000000[ \t]*\n[ \t]+frequency:[ \t]*)\d+[ \t]*$"
    text, count = re.subn(pattern, lambda m: m[1] + str(speed.timer_hz), "\n".join(lines), flags=re.MULTILINE)
    if count != 1:
        raise ValueError(f"Expected one STM32 TIM2 clock at 0x40000000, got {count}")
    if fixture:
        text, count = re.subn(PAD_CAPTURE, r"\1", text, flags=re.MULTILINE)
        if count != 1:
            raise ValueError(f"Expected one connection of PA0 to TIM2 channel 1, got {count}")
    return text + "\n" + fixture


ZERO_COMPARE_FIRES = 'sysbus SetHookBeforePeripheralWrite sysbus.timer2 "value = value or 1" <0x34 0x10>'


def machine(image, trace=None, vectors=0x08000000):
    yield "mach create"
    yield "machine LoadPlatformDescription @platform.repl"
    yield ZERO_COMPARE_FIRES
    yield f"sysbus LoadELF @{image}"
    yield f"sysbus.cpu VectorTableOffset 0x{vectors:08x}"
    yield f"sysbus.cpu PerformanceInMips {EMULATED_MIPS}"
    yield "sysbus.cpu MaximumBlockSize 1"
    yield f'emulation SetGlobalQuantum "{QUANTUM_SECONDS:.9f}"'
    if trace:
        yield f'sysbus.cpu CreateExecutionTracing "trace" @{trace} PC'
        yield "trace TrackMemoryAccesses"
    yield "logLevel 3"


def renode(work, commands):
    (work / "monitor.resc").write_text("\n".join(commands) + "\n")
    cfg = work / "renode.cfg"
    cfg.write_text(f"[general]\nhistory-path = {work}/history\n")
    return subprocess.run(
        ["renode", "--console", "--disable-gui", "--plain", "--config", cfg,
         "-e", "include @monitor.resc; quit"],
        cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=RENODE_TIMEOUT_S, text=True
    )


def words(output):
    return tuple(int(x, 16) for x in re.findall(r"^0x([0-9a-fA-F]+)$", output, re.M))


def symbols(elf):
    listing = subprocess.check_output(["nm", elf], text=True)
    return {name: int(addr, 16) for addr, name in re.findall(r"^(\w+) [BD] (\w+)$", listing, re.M)}


def verify_speed(work, platform, speed):
    probe = work / "speed"
    subprocess.run(["sh", HERE / "build.sh", probe, "speed"], check=True)
    shutil.copyfile(probe / "db4b-speed.elf", work / "db4b-speed.elf")
    (work / "platform.repl").write_text(platform_text(platform, speed))
    base = symbols(work / "db4b-speed.elf")["db4b_speed"]
    commands = [*machine("db4b-speed.elf"), speed.run_for(0.01),
                f"sysbus ReadDoubleWord 0x{base:x}", f"sysbus ReadDoubleWord 0x{base + 4:x}"]
    result = renode(work, commands)
    short, long = words(result.stdout)
    measured = (long - short) / (LONG_SLED - SHORT_SLED)
    expected = speed.clock_hz / (speed.mips * 1e6)
    if result.returncode or abs(measured / expected - 1) > SPEED_TOLERANCE:
        raise SystemExit(f"Emulated speed {measured:.4f} timer ticks per instruction, expected {expected:.4f}\n"
                         + result.stdout)
    print(f"SPEED {speed}: {measured:.4f} timer ticks per instruction, expected {expected:.4f}", flush=True)


def structure_address(work, profile):
    layout = work / "layout.c"
    layout.write_text(
        '#include "capture.h"\n#include <stddef.h>\n#include <stdio.h>\n'
        'int main(void) { printf("%zu %zu %zu %zu\\n", offsetof(Board, rx) + offsetof(Receiver, last),'
        'offsetof(Board, frames), offsetof(Listener, written), offsetof(Listener, overruns)); }\n'
    )
    subprocess.run(["cc", "-I", str(HERE), str(layout), "-o", str(work / "layout")], check=True)
    offsets = [int(x) for x in subprocess.check_output([work / "layout"], text=True).split()]
    image = IMAGES[profile]
    locations = symbols(work / image)
    base = locations[{"listen": "db4b_listen", "app": "db4b_app", "poll": "db4b"}[profile]]
    frame = [base + offsets[0], base + offsets[0] + 4, base + offsets[1]]
    if profile != "poll":
        result = frame + [base + offsets[2], base + offsets[3]]
        return result + [locations["db4b_status"] + 4, locations["db4b_status"] + 12] if profile == "app" else result
    return [locations["timing_faults"], locations["calibration_q8"]] + frame


def monitor(work, profile, speed, trace):
    image = IMAGES[profile]
    yield from machine(image, trace)
    yield "sysbus.gpioPortA OnGPIO 0 true"
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield speed.run_for(0.300)
    if profile == "app":
        yield "sysbus.gpioPortA OnGPIO 0 true"
        yield speed.run_for(0.008)
        yield "sysbus.gpioPortA OnGPIO 0 false"
        yield speed.run_for(0.005)
        yield f"sysbus WriteDoubleWord 0x{TIM2_DIER:x} 0"
        yield "sysbus.gpioPortA OnGPIO 0 true"
        yield f"sysbus WriteDoubleWord 0x{TIM2_SR:x} 0"
        yield f"sysbus WriteDoubleWord 0x{TIM2_DIER:x} 0x{TIMER_IDLE_INTERRUPTS:x}"
        yield speed.run_for(0.012)
    elif profile == "listen":
        yield "sysbus.gpioPortA OnGPIO 0 false"
        yield speed.run_for(0.001)
        yield "sysbus.gpioPortA OnGPIO 0 true"
        yield speed.run_for(0.008)
    yield "sysbus ReadDoubleWord 0x50000000"
    yield "sysbus ReadDoubleWord 0x50000400"
    for bit in PATTERN:
        for high in (not bit, bool(bit)):
            yield f"sysbus.gpioPortA OnGPIO 0 {str(high).lower()}"
            yield speed.run_for(HALF_BIT_S)
    yield "sysbus.gpioPortA OnGPIO 0 true"
    yield speed.run_for(0.003)
    for addr in structure_address(work, profile):
        yield f"sysbus ReadDoubleWord 0x{addr:x}"


def verify(work, platform, profile, speed, trace):
    target = "0" if profile == "app" else profile
    subprocess.run(["sh", HERE / "build.sh", work, target], check=True)
    (work / "platform.repl").write_text(platform_text(platform, speed))
    trace_file = trace / f"rx-{profile}.trace" if trace else None
    if trace_file:
        shutil.copyfile(work / IMAGES[profile], trace_file.with_suffix(".elf"))
    result = renode(work, list(monitor(work, profile, speed, trace_file)))
    actual = words(result.stdout)
    expected = {"listen": LISTEN_EXPECTED, "app": APP_EXPECTED, "poll": EXPECTED}[profile]
    if result.returncode or actual != expected:
        raise SystemExit(f"FAIL at {speed}: expected {expected}, read {actual}\n{result.stdout}")
    if profile == "app":
        print(f"PASS at {speed}: combined ARM ELF reset, TIM2 PA0 receive after a missed capture, "
              "history and fail-closed TX gates")
    elif profile == "listen":
        print(f"PASS at {speed}: ARM ELF reset, PA0 0x01A0 through TIM2 capture and receive history")
    else:
        print(f"PASS at {speed}: ARM ELF reset, GPIO configuration, receive-only clock fallback "
              "and PA0 0x01A0 capture")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--listen", action="store_true")
    parser.add_argument("--app", action="store_true")
    parser.add_argument("--trace", type=Path)
    args = parser.parse_args()
    profile = "app" if args.app else "listen" if args.listen else "poll"
    trace = args.trace.resolve() if args.trace else None
    if trace:
        trace.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder).resolve()
        for index, speed in enumerate(speeds(PROFILE_HZ[profile])):
            verify_speed(work, args.platform, speed)
            verify(work, args.platform, profile, speed, trace if index == 0 else None)

import argparse
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from package import finalise, load_image

HERE = Path(__file__).resolve().parent
BOOT_VECTORS, SLOT = 0x08000000, 0x08001000
FIRMWARE, HARDWARE = b"\x01\x00", b"\x04\x01"
EXPECTED = (0xEBFFFCFA, 0x00FFFFFF, 0x01A0, 16, 1, 1, 1, 0, 0)
STATUS_FIELDS, CLOCK_SPAN, PERMITTED = 7, 1, 3
PATTERN = (1, *(0x01A0 >> shift & 1 for shift in range(15, -1, -1)))
MSI_HZ = 4194304
CYCLES_PER_INSTRUCTION = 1.75
EMULATED_MIPS = 5
QUANTUM_SECONDS = 1 / (EMULATED_MIPS * 1e6)
SPEED_TOLERANCE = 0.01
SHORT_SLED, LONG_SLED = 1000, 2000
RENODE_TIMEOUT_S = 600
HALF_BIT_S = 0.000416
RECEIVE_S = 0.005
TIM2_DIER = 0x4000000C
TIM2_SR = 0x40000010
TIMER_IDLE_INTERRUPTS = 0x1B
CLOCKED_TIMERS = (("timer2", 0x40000000), ("timer6", 0x40001000))
PAD_CAPTURE = r"^(gpioPortA:[ \t]*\n)[ \t]+0 -> timer2@00[ \t]*\n"


def honest_mips(clock_hz):
    return clock_hz / CYCLES_PER_INSTRUCTION / 1e6

MARGIN_MIPS = {MSI_HZ: 2.0}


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
    text = "\n".join(lines)
    for name, base in CLOCKED_TIMERS:
        pattern = rf"^({name}:\s+Timers\.STM32_Timer @ sysbus 0x{base:x}[ \t]*\n[ \t]+frequency:[ \t]*)\d+[ \t]*$"
        text, count = re.subn(pattern, lambda m: m[1] + str(speed.timer_hz), text, flags=re.MULTILINE)
        if count != 1:
            raise ValueError(f"Expected one STM32 {name} clock at 0x{base:x}, got {count}")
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
    return {name: int(addr, 16) for addr, name in re.findall(r"^(\w+) [ABD] ([\w.]+)$", listing, re.M)}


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


class Image:
    def __init__(self, work, name):
        self.name = name
        self.symbols = symbols(work / name)
        self.reception = self.fields("db4b_app", ("written", "overwritten", "overruns"))
        self.storage = self.fields("db4b_button", ("writes", "commits", "errors"))
        self.transmission = self.fields("db4b_app", ("sent", "collisions", "recovered", "faults"))
        self.last = self.frame(self.symbols["db4b_app"] + self.symbols["db4b_app.last"])
        self.status = [self.symbols["db4b_status"] + 4 * field for field in range(STATUS_FIELDS)]

    def fields(self, structure, names):
        return [self.symbols[structure] + self.symbols[f"{structure}.{name}"] for name in names]

    def frame(self, address):
        return [address, address + self.symbols["db4b_frame.bits"]]

    def history(self, count):
        first = self.symbols["db4b_app"] + self.symbols["db4b_app.history"] + self.symbols["db4b_record.frame"]
        return [address for record in range(count)
                for address in self.frame(first + record * self.symbols["db4b_record.bytes"])]

    def read(self, addresses):
        return [f"sysbus ReadDoubleWord 0x{address:x}" for address in addresses]


def build(work, profile, **options):
    environment = {**os.environ, **{name: str(int(value)) for name, value in options.items()}}
    subprocess.run(["sh", HERE / "build.sh", work, profile], env=environment, check=True)
    subprocess.run(["sh", HERE / "build_boot.sh", work], check=True, stdout=subprocess.DEVNULL)
    name = f"db4b-{profile}.elf"
    (work / "application.bin").write_bytes(finalise(load_image(work / name), FIRMWARE, (HARDWARE, HARDWARE)))
    return Image(work, name)


def board(name, trace=None):
    yield from machine(name, trace, BOOT_VECTORS)
    yield f"sysbus LoadBinary @application.bin 0x{SLOT:08x}"
    yield "sysbus LoadELF @db4b-boot.elf"


def monitor(image, speed, trace):
    yield from board(image.name, trace)
    yield "sysbus.gpioPortA OnGPIO 0 true"
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield speed.run_for(0.300)
    yield "sysbus.gpioPortA OnGPIO 0 true"
    yield speed.run_for(0.008)
    yield "sysbus.gpioPortA OnGPIO 0 false"
    yield speed.run_for(0.005)
    yield f"sysbus WriteDoubleWord 0x{TIM2_DIER:x} 0"
    yield "sysbus.gpioPortA OnGPIO 0 true"
    yield f"sysbus WriteDoubleWord 0x{TIM2_SR:x} 0"
    yield f"sysbus WriteDoubleWord 0x{TIM2_DIER:x} 0x{TIMER_IDLE_INTERRUPTS:x}"
    yield speed.run_for(0.012)
    yield "sysbus ReadDoubleWord 0x50000000"
    yield "sysbus ReadDoubleWord 0x50000400"
    for bit in PATTERN:
        for high in (not bit, bool(bit)):
            yield f"sysbus.gpioPortA OnGPIO 0 {str(high).lower()}"
            yield speed.run_for(HALF_BIT_S)
    yield "sysbus.gpioPortA OnGPIO 0 true"
    yield speed.run_for(RECEIVE_S)
    frames = image.fields("db4b_app", ("frames",))
    written, _, overruns = image.reception
    yield from image.read([*image.last, *frames, written, overruns, image.status[CLOCK_SPAN], image.status[PERMITTED]])


def verify(work, platform, speed, trace):
    image = build(work, "device")
    (work / "platform.repl").write_text(platform_text(platform, speed))
    trace_file = trace / "rx-app.trace" if trace else None
    if trace_file:
        shutil.copyfile(work / image.name, trace_file.with_suffix(".elf"))
    result = renode(work, list(monitor(image, speed, trace_file)))
    actual = words(result.stdout)
    if result.returncode or actual != EXPECTED:
        raise SystemExit(f"FAIL at {speed}: expected {EXPECTED}, read {actual}\n{result.stdout}")
    print(f"PASS at {speed}: device ELF through its bootloader, TIM2 PA0 receive after a missed capture, "
          "history and fail-closed TX gates")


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
        for index, speed in enumerate(speeds(MSI_HZ)):
            verify_speed(work, args.platform, speed)
            verify(work, args.platform, speed, trace if index == 0 else None)

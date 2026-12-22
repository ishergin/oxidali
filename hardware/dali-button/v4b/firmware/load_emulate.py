import argparse
import csv
import hashlib
import json
import os
import re
import shutil
import subprocess
from pathlib import Path

from emulate import HERE, MSI_HZ, Speed, honest_mips, machine, platform_text, renode, symbols, verify_speed, words
from emulate_tx import PLATFORM_FIXTURE, device_edges, echo, register_layout, verify_pulses

IMAGE = "db4b.elf"
TEST_FRAMES = ((0x000000, 24), (0x010000, 24), (0x00FF, 16))
FOREIGN_HALF_US = 333.4
FACTORY_REGISTER = 0x1ff80078
VREF_FACTORY = 1650
CLOCK_REGISTERS = (0x40021050, 0x40021004, 0x40007000, 0x40021000,
                   0x4002100C, 0x40007004, 0x40022000)
REGISTER_FIXTURES = """
adc1: Miscellaneous.LoadAdc @ sysbus 0x40012400
timer21: Miscellaneous.LoadReference @ sysbus 0x40010800
    IRQ -> nvic@20
i2c1: Miscellaneous.LoadTag @ sysbus 0x40005400
signature: Memory.MappedMemory @ sysbus 0x1ff80000
    size: 0x400
flashController: Miscellaneous.LoadFlash @ sysbus 0x40022000
eeprom: Miscellaneous.LoadEeprom @ sysbus 0x08080000
    controller: flashController
"""


def fixture_platform(platform, speed):
    result = platform_text(platform, speed, PLATFORM_FIXTURE)
    for name in ("adc1", "timer21", "i2c1", "flashController", "eeprom"):
        result = re.sub(rf"(?m)^{name}:.*\n(?:[ \t].*\n)*", "", result)
    result = re.sub(r" \| timer21@\d+", "", result)
    result = re.sub(r"(?m)^ +\d+ -> timer21@\d+\n", "", result)
    result = re.sub(r"(?m)^gpioPortD:\n(?=\s*\n)", "", result)
    result = result.replace("priorityMask: 0xF0", "priorityMask: 0xC0")
    return result + REGISTER_FIXTURES


def initialize(speed, trace):
    yield "include @load_fixture.cs"
    yield "include @EmulatorEcho.cs"
    yield from machine(IMAGE, trace)
    for name in ("db4bEcho", "adc1", "timer21", "i2c1"):
        yield f"sysbus.{name} Dilation {speed.dilation}"
    for name in ("adc1", "i2c1"):
        yield f"sysbus.{name} ClockHz {speed.clock_hz}"
    yield f"sysbus.timer21 ClockSpan {round(speed.clock_hz / 512)}"
    yield from echo(speed)
    yield f"sysbus WriteDoubleWord 0x{FACTORY_REGISTER:x} {VREF_FACTORY}"
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"


def foreign(frame):
    data, bits = frame
    return f"sysbus.db4bEcho PlayFrame 0x{data:x} {bits} {FOREIGN_HALF_US}"


def read_registers(work, count):
    tx, sent, collisions, recovered, faults, *values = register_layout(work)
    *offsets, data, bits, stride = values
    addrs = symbols(work / IMAGE)
    board = addrs["db4b_app"]
    counters = [board + tx + offset for offset in (sent, collisions, recovered, faults)]
    history = [board + i * stride + offset for i in range(count) for offset in (data, bits)]
    status = [addrs["db4b_status"] + offset for offset in range(0, 28, 4)]
    return counters + [board + offset for offset in offsets] + history + status


def read_words(addresses):
    return [f"sysbus ReadDoubleWord 0x{x:x}" for x in addresses]


def latency_hooks():
    yield ('sysbus AddWatchpointHook 0x40000034 DoubleWord Read '
           '"print(\'CTREAD %d\'%cpu.GetMachine().SystemBus.ReadDoubleWord(0x40000024))"')
    yield ('sysbus AddWatchpointHook 0x40012440 DoubleWord Read '
           '"print(\'ADCREAD %0.9f\'%cpu.GetMachine().ElapsedVirtualTime.TimeElapsed.TotalSeconds)"')


def after_provision(actual):
    if actual[:3] != (1, 2, 48):
        raise ValueError(f"NFC incomplete before DALI stimulus: {actual[:3]}")
    return actual[3:]


def monitor(work, speed, trace, smoke=False, latency=False, separate=False):
    yield from initialize(speed, trace)
    if latency:
        yield from latency_hooks()
    if smoke:
        yield speed.run_for(0.05)
        yield from read_words(read_registers(work, 0))
        yield from read_words(CLOCK_REGISTERS)
        return
    yield speed.run_for(0.005)
    yield "sysbus.db4bEcho Peer true"
    yield speed.run_for(0.001)
    yield "sysbus.db4bEcho Peer false"
    yield speed.run_for(0.934)
    if separate:
        yield speed.run_for(1.)
        yield from read_words(read_registers(work, 0)[-2:])
        yield "sysbus.i2c1 TextLength"
    yield "sysbus.gpioPortB OnGPIO 12 false"
    yield speed.run_for(0.055)
    yield "sysbus.timer21 ClockSpan 7000"
    yield foreign(TEST_FRAMES[0])
    yield speed.run_for(0.023)
    yield f"sysbus.timer21 ClockSpan {round(speed.clock_hz / 512)}"
    yield foreign(TEST_FRAMES[1])
    yield speed.run_for(0.058)
    yield "sysbus.gpioPortB OnGPIO 12 true"
    yield foreign(TEST_FRAMES[2])
    yield speed.run_for(0.185)
    yield from read_words(read_registers(work, len(TEST_FRAMES)))
    for name in ("sysbus.adc1 Samples", "sysbus.timer21 Captures", "sysbus.timer21 Misses",
                 "sysbus.i2c1 WireBytes", "sysbus.i2c1 Writes", "sysbus.i2c1 TextLength",
                 "sysbus.timer21 MaxReadLatencyUs", "sysbus.i2c1 RfAwake"):
        yield name
    yield from read_words(CLOCK_REGISTERS)


def build(work, provision=True):
    env = os.environ.copy()
    env["NFC_PROVISION"] = str(int(provision))
    subprocess.run(["sh", HERE / "build.sh", work, "0"], env=env, check=True)
    for source in ("load_fixture.cs", "EmulatorEcho.cs"):
        shutil.copyfile(HERE / source, work / source)


def validate(actual, speed, provision=True):
    n = len(TEST_FRAMES)
    expected = (1, 0, 0, 0, n, *TEST_FRAMES[-1], n, 0, 0,
                *(word for frame in TEST_FRAMES for word in frame))
    if actual[:len(expected)] != expected:
        raise ValueError(f"TX/RX/history: expected {expected}, got {actual}")
    status = actual[len(expected):len(expected)+7]
    adc, captures, overruns, i2c, writes, text_length, ref_latency, *clock = actual[len(expected)+7:]
    misses, span, mv, permitted, timer_irqs, nfc_requests, nfc_result = status
    state = (1, 2) if provision else (0, 0)
    if (misses, span, mv, permitted, nfc_requests, nfc_result) != (0, round(speed.clock_hz/512), 7978, 1, *state):
        raise ValueError(f"status {status}")
    tag_ready = i2c >= 100 and writes >= 50 and text_length == 48
    if not (tag_ready if provision else (i2c, writes, text_length) == (0, 0, 0)):
        raise ValueError(f"unexpected tag activity: {i2c}, {writes}, {text_length}")
    if timer_irqs < 100 or adc < 100 or captures < 27 or overruns or not 0 < ref_latency < 245:
        raise ValueError(f"fixture coverage insufficient: {actual[len(expected)+7:]}")
    validate_clock(clock)
    return status


def validate_clock(actual):
    lse, msi, vos, cr, cfgr, csr, flash = actual
    if lse & 0x1b00 != 0x1300 or msi & 0xe000 != 0xc000 or cr & 0x300 != 0x300:
        raise ValueError(f"oscillator configuration: {actual}")
    if vos & 0x1800 != 0x1000 or cfgr & 0x3fff or csr & 0x10 or flash & 3:
        raise ValueError(f"voltage, prescaler or flash configuration: {actual}")


def run(args, speed):
    work = args.out / args.name
    work.mkdir(parents=True, exist_ok=True)
    build(work, not args.dali_only)
    metadata = dict(clock_hz=speed.clock_hz, mips=speed.mips, dilation=speed.dilation,
                    nfc_provision=not args.dali_only, latency=args.latency, after_provision=args.after_provision,
                    binary_sha256=hashlib.sha256((work/"db4b.bin").read_bytes()).hexdigest())
    (work/"run.json").write_text(json.dumps(metadata, indent=2)+"\n")
    verify_speed(work, args.platform, speed)
    (work / "platform.repl").write_text(fixture_platform(args.platform, speed))
    trace = work / "load.trace" if args.trace else None
    commands = list(monitor(work, speed, trace, args.smoke, args.latency, args.after_provision))
    print(f"Running {args.name} at {speed}, clock {speed.clock_hz} Hz", flush=True)
    result = renode(work, commands)
    (work / "monitor.log").write_text(result.stdout)
    if result.returncode or "There was an error executing command" in result.stdout or "Python runtime error" in result.stdout:
        raise SystemExit(result.stdout)
    actual = words(result.stdout)
    print(f"MMIO / RAM reads: {actual}", flush=True)
    if args.after_provision:
        actual = after_provision(actual)
    if args.smoke:
        validate_clock(actual[-len(CLOCK_REGISTERS):])
    else:
        edges = device_edges(result.stdout, speed)
        with (work / "pa1_edges.csv").open("w", newline="") as stream:
            writer = csv.writer(stream)
            writer.writerow(("bus_us", "pa1"))
            writer.writerows((round(at, 3), int(level)) for at, level in edges)
        status = validate(actual, speed, not args.dali_only)
        verify_pulses(edges)
        print(f"PASS: TX, RX history, STORE {status[2]} mV, span {status[1]}, NFC requests {status[5]}", flush=True)
    return result.stdout


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--name", default="nominal")
    parser.add_argument("--clock", type=int, default=MSI_HZ)
    parser.add_argument("--mips", type=float)
    parser.add_argument("--dali-only", action="store_true")
    parser.add_argument("--after-provision", action="store_true")
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--trace", action="store_true")
    parser.add_argument("--latency", action="store_true")
    args = parser.parse_args()
    if args.after_provision and (args.dali_only or args.smoke):
        parser.error("--after-provision requires the full NFC provisioning image")
    if args.latency and not args.trace:
        parser.error("--latency requires --trace")
    speed = Speed(args.clock, args.mips or honest_mips(args.clock))
    args.out = args.out.resolve()
    stdout = run(args, speed)
    if args.smoke:
        print(stdout)


if __name__ == "__main__":
    main()

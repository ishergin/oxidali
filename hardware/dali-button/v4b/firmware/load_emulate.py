import argparse
import csv
import hashlib
import json
import re
import shutil
from pathlib import Path

import emulate
from cycle_budget import STORE, source_constant
from emulate import HERE, MSI_HZ, PERMITTED, Speed, board, honest_mips, platform_text, renode, verify_speed, words
from emulate_tx import PLATFORM_FIXTURE, device_edges, echo, verify_press

TEST_FRAMES = ((0x000000, 24), (0x010000, 24), (0x00FF, 16))
FOREIGN_HALF_US = 333.4
START_INSTRUCTIONS = 108_000
PULSE_S, SETTLED_S, PROVISIONED_S = 0.001, 0.934, 1.
FRAMES_S = (0.055, 0.078, 0.136)
US_PER_S = 1e6
FRESH_MS = source_constant("STORE_FRESH_US", STORE) / 1000
CONVERSION_MS = 5.5
REFERENCE_FAULT_S = (0.061, 0.084)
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


def start_s(speed):
    return START_INSTRUCTIONS / (speed.mips * 1e6)


def frames_ms(speed, phase_s, separate):
    traffic = start_s(speed) + PULSE_S + SETTLED_S + (PROVISIONED_S if separate else 0.) + phase_s
    return [round((traffic + at) * 1e3, 3) for at in FRAMES_S]


def initialize(image, speed, trace):
    yield "include @load_fixture.cs"
    yield "include @EmulatorEcho.cs"
    yield from board(image.name, trace)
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


def read_registers(image, count):
    frames = image.fields("db4b_app", ("frames",))
    return [*image.transmission, *frames, *image.last, *image.reception, *image.history(count), *image.status]


def read_words(addresses):
    return [f"sysbus ReadDoubleWord 0x{x:x}" for x in addresses]


def latency_hook():
    return ('sysbus AddWatchpointHook 0x40000034 DoubleWord Read '
            '"print(\'CTREAD %d\'%cpu.GetMachine().SystemBus.ReadDoubleWord(0x40000024))"')


def supply_hooks(image):
    now = "cpu.GetMachine().ElapsedVirtualTime.TimeElapsed.TotalSeconds"
    yield f'sysbus AddWatchpointHook 0x40012440 DoubleWord Read "print(\'ADCREAD %0.9f\'%{now})"'
    yield (f'sysbus AddWatchpointHook 0x{image.status[PERMITTED]:x} DoubleWord Write '
           f'"print(\'PERMIT %0.9f %d\'%({now},value))"')


def after_provision(actual):
    if actual[:3] != (1, 2, 48):
        raise ValueError(f"NFC incomplete before DALI stimulus: {actual[:3]}")
    return actual[3:]


def stimulus(speed, phase_s):
    press, first, second, third = (at + phase_s for at in (0., *FRAMES_S))
    events = ((press, "sysbus.gpioPortB OnGPIO 12 false"),
              (REFERENCE_FAULT_S[0], "sysbus.timer21 ClockSpan 7000"),
              (first, foreign(TEST_FRAMES[0])),
              (REFERENCE_FAULT_S[1], f"sysbus.timer21 ClockSpan {round(speed.clock_hz / 512)}"),
              (second, foreign(TEST_FRAMES[1])),
              (third, "sysbus.gpioPortB OnGPIO 12 true"),
              (third, foreign(TEST_FRAMES[2])))
    now = 0.
    for at, command in sorted(events, key=lambda event: event[0]):
        if at > now:
            yield speed.run_for(at - now)
            now = at
        yield command
    yield speed.run_for(0.185)


def monitor(image, speed, trace, smoke=False, latency=False, separate=False, phase_s=0.):
    yield from initialize(image, speed, trace)
    if latency:
        yield latency_hook()
    if smoke:
        yield speed.run_for(start_s(speed))
        yield from read_words(read_registers(image, 0))
        yield from read_words(CLOCK_REGISTERS)
        return
    yield from supply_hooks(image)
    yield speed.run_for(start_s(speed))
    yield "sysbus.db4bEcho Peer true"
    yield speed.run_for(PULSE_S)
    yield "sysbus.db4bEcho Peer false"
    yield speed.run_for(SETTLED_S)
    if separate:
        yield speed.run_for(PROVISIONED_S)
        yield from read_words(read_registers(image, 0)[-2:])
        yield "sysbus.i2c1 TextLength"
    yield from stimulus(speed, phase_s)
    yield from read_words(read_registers(image, len(TEST_FRAMES)))
    for name in ("sysbus.adc1 Samples", "sysbus.timer21 Captures", "sysbus.timer21 Misses",
                 "sysbus.i2c1 WireBytes", "sysbus.i2c1 Writes", "sysbus.i2c1 TextLength",
                 "sysbus.timer21 MaxReadLatencyUs", "sysbus.i2c1 RfAwake"):
        yield name
    yield from read_words(CLOCK_REGISTERS)


def build(work, provision=True):
    image = emulate.build(work, "provision" if provision else "device")
    for source in ("load_fixture.cs", "EmulatorEcho.cs"):
        shutil.copyfile(HERE / source, work / source)
    return image


def supply(stdout, dilation):
    stamps = [float(at) * dilation * 1e3 for at in re.findall(r"^ADCREAD (\d+\.\d+)$", stdout, re.M)]
    pairs = list(zip(stamps[::2], stamps[1::2]))
    if len(pairs) < 2 or max(last - first for first, last in pairs) >= CONVERSION_MS:
        raise ValueError(f"no whole STORE samples in the log: {len(stamps)} converter reads")
    gates = [int(value) for value in re.findall(r"^PERMIT \d+\.\d+ (\d+)$", stdout, re.M)]
    if 1 not in gates:
        raise ValueError("the log never shows the transmit gate open")
    gaps = [after - before for (_, before), (_, after) in zip(pairs, pairs[1:])]
    opened = gates[gates.index(1):]
    return max(gaps), sum(before and not after for before, after in zip(opened, opened[1:]))


def verify_supply(stdout, dilation):
    gap_ms, closures = supply(stdout, dilation)
    if gap_ms >= FRESH_MS or closures:
        raise ValueError(f"STORE sample {gap_ms:.3f} ms old of {FRESH_MS:.0f}, transmit gate closed {closures} times")
    print(f"STORE samples at most {gap_ms:.3f} ms apart, limit {FRESH_MS:.0f} ms; the transmit gate stayed open",
          flush=True)
    return gap_ms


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


def prepare(work, platform, speed, provision, separate=False, phase_s=0., **metadata):
    work.mkdir(parents=True, exist_ok=True)
    image = build(work, provision)
    metadata |= dict(clock_hz=speed.clock_hz, mips=speed.mips, dilation=speed.dilation, nfc_provision=provision,
                     image=image.name,
                     frames_ms=frames_ms(speed, phase_s, separate),
                     binary_sha256=hashlib.sha256((work/"application.bin").read_bytes()).hexdigest())
    (work/"run.json").write_text(json.dumps(metadata, indent=2)+"\n")
    verify_speed(work, platform, speed)
    (work / "platform.repl").write_text(fixture_platform(platform, speed))
    return image


def emulated(work, commands):
    result = renode(work, commands)
    (work / "monitor.log").write_text(result.stdout)
    if result.returncode or "There was an error executing command" in result.stdout or "Python runtime error" in result.stdout:
        raise SystemExit(result.stdout)
    return result.stdout


def verify_traffic(work, stdout, actual, speed, provision):
    edges = device_edges(stdout, speed)
    with (work / "pa1_edges.csv").open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(("bus_us", "pa1"))
        writer.writerows((round(at, 3), int(level)) for at, level in edges)
    status = validate(actual, speed, provision)
    verify_press(edges)
    return status


def run(args, speed):
    work, provision = args.out / args.name, not args.dali_only
    image = prepare(work, args.platform, speed, provision, args.after_provision, args.phase / US_PER_S,
                    latency=args.latency)
    trace = work / "load.trace" if args.trace else None
    print(f"Running {args.name} at {speed}, clock {speed.clock_hz} Hz", flush=True)
    stdout = emulated(work, monitor(image, speed, trace, args.smoke, args.latency, args.after_provision,
                                    args.phase / US_PER_S))
    actual = words(stdout)
    print(f"MMIO / RAM reads: {actual}", flush=True)
    if args.after_provision:
        actual = after_provision(actual)
    if args.smoke:
        validate_clock(actual[-len(CLOCK_REGISTERS):])
        return stdout
    status = verify_traffic(work, stdout, actual, speed, provision)
    verify_supply(stdout, speed.dilation)
    print(f"PASS: TX, RX history, STORE {status[2]} mV, span {status[1]}, NFC requests {status[5]}", flush=True)
    return stdout


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--name", default="nominal")
    parser.add_argument("--clock", type=int, default=MSI_HZ)
    parser.add_argument("--mips", type=float)
    parser.add_argument("--dali-only", action="store_true")
    parser.add_argument("--after-provision", action="store_true")
    parser.add_argument("--phase", type=float, default=0., help="delay of the bus traffic in microseconds")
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

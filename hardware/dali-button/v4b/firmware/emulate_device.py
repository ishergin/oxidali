import argparse
import bisect
import csv
import hashlib
import os
import re
import shutil
import subprocess
import struct
import tempfile
from contextlib import nullcontext
from pathlib import Path

from emulate import HERE, MSI_HZ, Speed, machine, platform_text, renode, speeds, symbols, verify_speed, words
from emulate_tx import PLATFORM_FIXTURE, ECHO_DELAY_US, device_edges, echo
from package import HEADER_OFFSET, MAGIC, blocks, finalise, load_image, public_key, signed_image

BOOT_VECTORS, SLOT, OTHER_SLOT = 0x08000000, 0x08001000, 0x08019000
BOOT_STATE_HIGH, BOOT_STATE_WORDS = 0x08081780, 30
HALF_US = 417
ANSWER_WINDOW_US = (5500, 10500)
FRAME_GAP_US = 2000
VIOLATION_US = 1200
BOOT_SECONDS, POWER_UP_SECONDS, PULSE_SECONDS = 0.1, 0.12, 0.001
FRAME_SECONDS = 0.04
VIOLATION, SILENCE = "violation", None
MARGIN_HZ, MARGIN_MIPS = 3788800, 1.804
FACTORY_REGISTER, VREF_FACTORY = 0x1ff80078, 1650
STORE_SENSE, STORE_LOW_SENSE, MIN_STORE_READINGS = 900, 650, 30
TX_GATE_MV = 6000
UNIQUE_ID = {0x50: 0x00340021, 0x54: 0x33353101, 0x64: 0x32383938}
SERIAL = b"\xdb\x4b" + hashlib.sha256(struct.pack("<3I", *UNIQUE_ID.values())).digest()[:6]


def twice(frame):
    return [(frame, SILENCE)] * 2


ASSIGN_ADDRESS_7 = [(0xC13007, SILENCE), *twice(0xFFFE14)]
TALK = [
    *ASSIGN_ADDRESS_7,
    (0x0FFE35, 4),
    (0x0FFE00, SILENCE),
    (0x0F0080, 1),
    (0xC13002, SILENCE), *twice(0x0F0167),
    (0x0F018B, 2),
    (0x0FFF8B, VIOLATION),
    (0x0F008B, 0),
    (0xC7000B, SILENCE), *[(0x0FFE3C, byte) for byte in SERIAL],
]
SAVE = [
    *ASSIGN_ADDRESS_7,
    (0xC13005, SILENCE), *twice(0x0F0061),
    (0xC13002, SILENCE), *twice(0x0F0067),
    *twice(0x0FFE21),
]
CHANGE = [(0xC13004, SILENCE), *twice(0x0F0061), *twice(0x0FFE21)]
RESTORED = [(0x0F0084, 5), (0x0F008B, 2)]
QUESTION = [*ASSIGN_ADDRESS_7, (0x0FFE35, 4)]
KEY_EVENTS = [(1, 0x0E8402)]
SAVE_SECONDS, CUT_SECONDS, HELD_SECONDS = 0.275, 0.045, 0.02
EEPROM_COUNTERS = ("Programmed", "LockedWrites", "BusyWrites", "BusyReads", "Interrupted")
LOW_KEY, STORE_BACK, LOW_KEY_EVENT = 1, 9, 0x828402
FIRMWARE, NEW_FIRMWARE, HARDWARE, GTIN = b"\x01\x00", b"\x02\x00", b"\x04\x01", 0x04652A102030
DATA_SECONDS = 0.043
STACK_TOP, STACK_BYTES, STACK_SPARE_BYTES = 0x20005000, 8192, 1024
CHECK_SECONDS = 8
COARSE_TIME = ("sysbus.cpu MaximumBlockSize 1000", 'emulation SetGlobalQuantum "0.0002"')
TRANSFER_READY_SECONDS = 0.55
START, STARTED = (0x0FFB0000, SILENCE), (0x0FFB0000, 0xFF)
AFTER_DATA = [(0xBFFB0800, SILENCE), (0xBFFB0700, 0xFF), *twice(0xBFFB0300), (0xBFFB0700, SILENCE), (0x0FFB0600, 0xFF)]
RESTART = twice(0x0FFB0100)
CHIP_ID = f'sysbus SetHookAfterPeripheralRead sysbus.flashController "value = {UNIQUE_ID}.get(offset, value)" <0x50 0x18>'
END_OF_PROGRAM = 'sysbus SetHookAfterPeripheralRead sysbus.flashController "value = value | 2" <0x18 0x4>'


def layout(work, structure, header, fields):
    source = work / f"{structure}-layout.c"
    arguments = ", ".join(f"offsetof({structure}, {field})" for field in fields)
    pattern = " ".join("%zu" for _ in fields)
    source.write_text(f'#include "{header}"\n#include <stddef.h>\n#include <stdio.h>\n'
                      f'int main(void) {{ printf("{pattern}\\n", {arguments}); }}\n')
    program = source.with_suffix("")
    subprocess.run(["cc", "-DDB4B_DEVICE_PROFILE=1", "-I", str(HERE), source, "-o", program], check=True)
    return [int(value) for value in subprocess.check_output([program], text=True).split()]


class Image:
    def __init__(self, work, name):
        self.name = name
        self.symbols = symbols(work / name)
        listener = layout(work, "Listener", "capture.h", ("written", "overwritten", "overruns"))
        store = layout(work, "ButtonApp", "button_app.h", ("nv.writes", "nv.commits", "nv.errors"))
        self.reception = [self.symbols["db4b_app"] + offset for offset in listener]
        self.storage = [self.symbols["db4b_button"] + offset for offset in store]

    def read(self, addresses):
        return [f"sysbus ReadDoubleWord 0x{address:x}" for address in addresses]


def prepare_bus(speed, real):
    if real:
        for name in ("adc1", "timer21", "i2c1", "flashController"):
            yield f"sysbus.{name} Dilation {speed.dilation}"
        for name in ("adc1", "i2c1"):
            yield f"sysbus.{name} ClockHz {speed.clock_hz}"
        yield f"sysbus.timer21 ClockSpan {round(speed.clock_hz / 512)}"
        yield f"sysbus WriteDoubleWord 0x{FACTORY_REGISTER:x} {VREF_FACTORY}"
    yield f"sysbus.db4bEcho Dilation {speed.dilation!r}"
    yield from echo(speed)
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield speed.run_for(BOOT_SECONDS)
    yield "sysbus.db4bEcho Peer true"
    yield speed.run_for(PULSE_SECONDS)
    yield "sysbus.db4bEcho Peer false"
    yield speed.run_for(POWER_UP_SECONDS)


def play(speed, script, bits=24, seconds=FRAME_SECONDS):
    for frame, _ in script:
        yield f'echo "FRAME 0x{frame:0{bits // 4}x}"'
        yield f"sysbus.db4bEcho PlayFrame 0x{frame:x} {bits} {HALF_US}"
        yield speed.run_for(seconds)


def press(speed, key):
    yield f'echo "KEY {key}"'
    yield f"sysbus.gpioPortB OnGPIO {12 + key} false"
    yield speed.run_for(0.1)
    yield f"sysbus.gpioPortB OnGPIO {12 + key} true"
    yield speed.run_for(0.1)


def split_frames(edges):
    frames = []
    for time, low in edges:
        if not frames or time - frames[-1][-1][0] > FRAME_GAP_US:
            frames.append([])
        frames[-1].append((time, low))
    return frames


def decode(frame):
    times = [time - frame[0][0] for time, _ in frame]
    levels = [low for _, low in frame]
    assert levels == [index % 2 == 0 for index in range(len(levels))], frame
    widths = [b - a for a, b in zip(times, times[1:])]
    if any(low and width > VIOLATION_US for width, low in zip(widths, levels)):
        return VIOLATION, 0
    assert all(400 <= width <= 433.3 or 800 <= width <= 866.7 for width in widths), widths
    count = (round(times[-1] / HALF_US) + 1) // 2
    bits = []
    for bit in range(count):
        halves = [levels[bisect.bisect_right(times, (2 * bit + part) * HALF_US) - 1] for part in (0.5, 1.5)]
        assert halves[0] != halves[1], (bit, frame)
        bits.append(halves[0])
    assert bits[0]
    return sum(value << (count - 2 - index) for index, value in enumerate(bits[1:])), count - 1


def sections(output):
    marks = list(re.finditer(r"^(FRAME 0x[0-9a-f]+|KEY \d)$", output, re.M))
    for mark, after in zip(marks, [*marks[1:], None]):
        yield mark[1], output[mark.end():after.start() if after else None]


def heard(output, speed):
    result = []
    for name, text in sections(output):
        edges = device_edges(text, speed)
        result.append((name, [decode(frame) for frame in split_frames(edges)], edges))
    return result


def verify_script(results, script):
    assert len(results) >= len(script)
    for (name, frames, _), (frame, answer) in zip(results, script):
        assert int(name.split()[-1], 16) == frame, name
        wanted = [] if answer is SILENCE else [(answer, 0 if answer == VIOLATION else 8)]
        assert frames == wanted, (name, frames, wanted)
    return results[len(script):]


def verify_answer_delay(results, script, speed):
    start = BOOT_SECONDS + PULSE_SECONDS + POWER_UP_SECONDS
    delays = []
    for index, ((_, frames, edges), _) in enumerate(zip(results, script)):
        if not frames:
            continue
        frame_end = (start + index * FRAME_SECONDS) * 1e6 + 49 * HALF_US + ECHO_DELAY_US
        delays.append(edges[0][0] - frame_end)
    assert all(ANSWER_WINDOW_US[0] <= delay <= ANSWER_WINDOW_US[1] for delay in delays), delays
    return min(delays), max(delays)


class Keys:
    def __init__(self, work):
        self.own, self.stranger = work / "own.pem", work / "stranger.pem"
        for key in (self.own, self.stranger):
            subprocess.run(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", key], check=True)
        self.public = ",".join(f"0x{byte:02x}" for byte in public_key(self.own))


def build(work, profile, nfc):
    keys = Keys(work)
    environment = {**os.environ, "DB4B_PUBLIC_KEY": keys.public, "DB4B_NFC": str(int(nfc))}
    subprocess.run(["sh", HERE / "build.sh", work, profile], env=environment, check=True)
    subprocess.run(["sh", HERE / "build_boot.sh", work], check=True, stdout=subprocess.DEVNULL)
    elf = work / f"db4b-{profile}.elf"
    image = finalise(load_image(elf), FIRMWARE, (HARDWARE, HARDWARE))
    (work / "application.bin").write_bytes(signed_image(image, keys.own))
    return keys


def board(name, trace=None):
    yield from machine(name, trace, BOOT_VECTORS)
    yield f"sysbus LoadBinary @application.bin 0x{SLOT:08x}"
    yield "sysbus LoadELF @db4b-boot.elf"


def question_end_us():
    start = BOOT_SECONDS + PULSE_SECONDS + POWER_UP_SECONDS + (len(QUESTION) - 1) * FRAME_SECONDS
    return start * 1e6 + 49 * HALF_US + ECHO_DELAY_US


def ask(work, platform, speed, first_echo_us=None):
    (work / "platform.repl").write_text(platform_text(platform, speed, PLATFORM_FIXTURE))
    commands = ["include @EmulatorEcho.cs", *board("db4b-device-test.elf"), *prepare_bus(speed, False)]
    if first_echo_us is not None:
        commands.append(f"sysbus.db4bEcho QueueDelay {first_echo_us:.6f}")
    commands += [*play(speed, QUESTION), "sysbus.db4bEcho EchoesUsed"]
    result = renode(work, commands)
    (work / f"ask-{speed.mips:.3f}.log").write_text(result.stdout)
    assert not result.returncode and words(result.stdout) == (int(first_echo_us is not None),), result.stdout[-3000:]
    return result.stdout


def write_edges(path, output, speed):
    assert not verify_script(heard(output, speed), QUESTION)
    edges = device_edges(output, speed)
    with path.open("w", newline="") as target:
        writer = csv.writer(target, lineterminator="\n")
        writer.writerow(("bus_us", "pa1"))
        writer.writerows((f"{time:.6f}", int(low)) for time, low in edges)


def talk(work, platform, speed, trace):
    (work / "platform.repl").write_text(platform_text(platform, speed, PLATFORM_FIXTURE))
    image = Image(work, "db4b-device-test.elf")
    commands = ["include @EmulatorEcho.cs", *board(image.name, trace), CHIP_ID, *prepare_bus(speed, False),
                *play(speed, TALK)]
    for key, _ in KEY_EVENTS:
        commands += press(speed, key)
    if trace:
        shutil.copyfile(work / image.name, trace.with_suffix(".elf"))
    result = renode(work, commands + image.read(image.reception))
    (work / f"talk-{speed.mips:.3f}.log").write_text(result.stdout)
    try:
        results = heard(result.stdout, speed)
        delays = verify_answer_delay(results, TALK, speed)
        rest = verify_script(results, TALK)
        assert [frames for _, frames, _ in rest] == [[(event, 24)] for _, event in KEY_EVENTS], rest
        assert not result.returncode and words(result.stdout) == (len(TALK), 0, 0), words(result.stdout)
    except AssertionError as error:
        raise SystemExit(f"FAIL {speed}: {error!r}\n{result.stdout[-4000:]}") from error
    print(f"PASS {speed}: {len(TALK)} frames received, answers after {delays[0]:.0f}-{delays[1]:.0f} us, "
          f"serial number {SERIAL.hex()}, a violating answer from differing instances and a key event", flush=True)


def watch_store(image):
    script = ("print('STORE %0.7f %d'%(cpu.GetMachine().ElapsedVirtualTime.TimeElapsed.TotalSeconds,value))")
    yield f'sysbus AddWatchpointHook 0x{image.symbols["db4b_status"] + 8:x} DoubleWord Write "{script}"'


def verify_store(output):
    samples = [int(value) for value in re.findall(r"^STORE [0-9.]+ (\d+)$", output, re.M)]
    assert len(samples) > MIN_STORE_READINGS and all(samples), samples


def press_while_low(speed):
    yield f"sysbus.adc1 Sense {STORE_LOW_SENSE}"
    yield speed.run_for(0.05)
    yield from press(speed, LOW_KEY)
    yield from (speed.run_for(0.2), f'echo "KEY {STORE_BACK}"', f"sysbus.adc1 Sense {STORE_SENSE}", speed.run_for(0.2))


def cut_the_next_save(speed):
    yield from play(speed, CHANGE)
    yield from (speed.run_for(CUT_SECONDS), "sysbus.flashController HoldNext true", speed.run_for(HELD_SECONDS))
    yield from ('echo "CUT"', "sysbus.flashController InProgress")


def eeprom_counters():
    return [f"sysbus.flashController {name}" for name in EEPROM_COUNTERS]


def restart(work, platform, speed, real, trouble):
    from load_emulate import fixture_platform
    low = trouble == "low"
    fixture = fixture_platform(platform, speed) if real else platform_text(platform, speed, PLATFORM_FIXTURE)
    (work / "platform.repl").write_text(fixture)
    image = Image(work, "db4b-device.elf" if real else "db4b-device-test.elf")
    commands = ["include @EmulatorEcho.cs", *board(image.name)]
    if real:
        commands.insert(0, "include @load_fixture.cs")
    commands += [*prepare_bus(speed, real), *(watch_store(image) if real else ())]
    if trouble == "fail":
        commands.append("sysbus.flashController FailNext true")
    commands += play(speed, SAVE)
    if low:
        commands.append(f"sysbus.adc1 Sense {STORE_LOW_SENSE}")
    commands += [speed.run_for(SAVE_SECONDS), *image.read(image.storage)]
    if low:
        commands += image.read([image.symbols["db4b_status"] + 8, image.symbols["db4b_status"] + 12])
    if trouble == "cut":
        commands += cut_the_next_save(speed)
    commands.append("machine Reset")
    if low:
        commands.append(f"sysbus.adc1 Sense {STORE_SENSE}")
    commands += [f"sysbus.cpu VectorTableOffset 0x{BOOT_VECTORS:08x}", *prepare_bus(speed, real), *play(speed, RESTORED),
                 *image.read(image.storage), *(press_while_low(speed) if low else ()),
                 *(eeprom_counters() if real else ())]
    result = renode(work, commands)
    (work / f"restart-{speed.mips:.3f}.log").write_text(result.stdout)
    verify_restart(result, speed, real, trouble)


def verify_eeprom(actual, writes, trouble, output):
    programmed, *violations, interrupted = actual
    assert violations == [0, 0, 0] and interrupted == (trouble == "cut"), actual
    assert re.findall(r"^CUT\s+(\w+)", output, re.M) == ["True"] * (trouble == "cut"), "no write was under way at the cut"
    assert programmed > writes if trouble == "cut" else programmed == writes, (programmed, writes)


PROFILES = {"device": "production ADC, clock reference and EEPROM driver on register fixtures",
            "device-test": "scripted STORE and clock reference, EEPROM as plain memory"}
OUTCOMES = {None: "", "low": ", and a key pressed on a low STORE is told once it recovers",
            "cut": ", although the supply went away inside a word of the next save",
            "fail": ", although the first word failed"}


def verify_restart(result, speed, real, trouble):
    low = trouble == "low"
    actual = list(words(result.stdout))
    try:
        assert not result.returncode
        if real:
            eeprom, actual = actual[-len(EEPROM_COUNTERS):], actual[:-len(EEPROM_COUNTERS)]
        writes, commits, errors = actual[:3]
        if low:
            assert actual[3] < TX_GATE_MV and actual[4] == 0, actual
            del actual[3:5]
        assert writes and commits and errors == (trouble == "fail") and actual[3:] == [0, 0, 0], actual
        script = SAVE + (CHANGE if trouble == "cut" else []) + RESTORED
        rest = [frames for _, frames, _ in verify_script(heard(result.stdout, speed), script)]
        assert rest == ([[], [(LOW_KEY_EVENT, 24)]] if low else []), rest
        if real:
            verify_store(result.stdout)
            verify_eeprom(eeprom, writes - errors, trouble, result.stdout)
    except AssertionError as error:
        raise SystemExit(f"FAIL {speed} restart: {error!r} {actual}\n{result.stdout[-4000:]}") from error
    print(f"PASS {speed}: {writes} EEPROM words in {commits} commits; after a reset the address, priority 5 "
          f"and scheme 2 are back{OUTCOMES[trouble]}", flush=True)


def update_frames(content):
    for number, block in enumerate(content):
        yield from [0xCB000000 | number] * 2
        for at in range(0, len(block), 3):
            yield 0xBD000000 | int.from_bytes(block[at:at + 3].ljust(3, b"\0"), "big")


def new_firmware(key):
    raw = bytearray(0x100)
    struct.pack_into("<II", raw, 0, 0x20005000, SLOT + 0xE1)
    raw[HEADER_OFFSET:HEADER_OFFSET + len(MAGIC)] = MAGIC
    return signed_image(finalise(bytes(raw), NEW_FIRMWARE, (HARDWARE, HARDWARE)), key)


def verify_stack(output):
    dump = output[output.index("\n[", output.index("STACK")):]
    unused = next(at for at, byte in enumerate(re.findall(r"0x[0-9A-Fa-f]{2}\b", dump)) if int(byte, 16))
    assert unused >= STACK_SPARE_BYTES, unused
    return STACK_BYTES - unused


def update(work, platform, speed, keys, authentic):
    (work / "platform.repl").write_text(platform_text(platform, speed, PLATFORM_FIXTURE))
    signed = new_firmware(keys.own if authentic else keys.stranger)
    content = blocks(signed, GTIN, (HARDWARE, HARDWARE), (bytes(2), b"\xff\xff"), bytes(range(8)))
    data = [(frame, SILENCE) for frame in update_frames(content)]
    commands = ["include @EmulatorEcho.cs", *board("db4b-device-test.elf"), END_OF_PROGRAM, *prepare_bus(speed, False),
                *play(speed, ASSIGN_ADDRESS_7), *play(speed, [START], 32, 0.06),
                *play(speed, [STARTED], 32, TRANSFER_READY_SECONDS), *play(speed, data, 32, DATA_SECONDS),
                *play(speed, AFTER_DATA, 32, 0.06), *play(speed, RESTART, 32, 0.05), *COARSE_TIME, speed.run_for(CHECK_SECONDS)]
    commands += [f"sysbus ReadDoubleWord 0x{OTHER_SLOT + at:x}" for at in range(0, len(signed), 4)]
    commands += [f"sysbus ReadDoubleWord 0x{BOOT_STATE_HIGH + 4 * at:x}" for at in range(BOOT_STATE_WORDS)]
    commands += ['echo "STACK"', f"sysbus ReadBytes 0x{STACK_TOP - STACK_BYTES:x} {STACK_BYTES}"]
    result = renode(work, commands)
    (work / f"update-{authentic}.log").write_text(result.stdout)
    verify_update(result, speed, data, signed, authentic)


def verify_update(result, speed, data, signed, authentic):
    script = [*ASSIGN_ADDRESS_7, START, STARTED, *data, *AFTER_DATA, *RESTART]
    actual = words(result.stdout)
    slot = struct.pack(f"<{len(signed) // 4}I", *actual[:len(signed) // 4])
    state = actual[len(signed) // 4:]
    try:
        assert not result.returncode
        assert not verify_script(heard(result.stdout, speed), script)
        assert any(state) == authentic, state
        assert slot == (signed if authentic else bytes(128) + signed[128:]), slot.hex()
        stack = verify_stack(result.stdout)
    except (AssertionError, StopIteration) as error:
        raise SystemExit(f"FAIL {speed} update: {error!r}\n{result.stdout[-3000:]}") from error
    outcome = "is tried after the restart" if authentic else "loses its first page and is never tried"
    print(f"PASS {speed}: {len(data)} data frames; an image signed by "
          f"{'the owner' if authentic else 'a stranger'} {outcome}; "
          f"the stack took {stack} of {STACK_BYTES} bytes", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", type=Path)
    parser.add_argument("--persistent", action="store_true", help="check the EEPROM across a reset")
    parser.add_argument("--update", choices=("own", "stranger"), help="transfer a small signed image")
    parser.add_argument("--real", action="store_true", help="run the bench image with its ADC and clock drivers")
    parser.add_argument("--margin", action="store_true", help="run at 3.7888 MHz and 1.804 MIPS")
    parser.add_argument("--save", choices=("low", "cut", "fail"),
                        help="drop the measured STORE after a save, cut the supply inside the next one, or fail its first word")
    parser.add_argument("--trace", type=Path, help="write device-talk.trace at the first speed for cycle_budget.py")
    parser.add_argument("--edges", type=Path, help="also write the PA1 edges of one answer")
    parser.add_argument("--nfc", action="store_true", help="build with the NFC option, no tag fitted")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if (args.real or args.margin or args.save) and not args.persistent:
        parser.error("--real, --margin and --save need --persistent")
    if (args.margin or args.save) and not args.real:
        parser.error("--margin and --save need --real")
    if args.trace and (args.persistent or args.update):
        parser.error("--trace needs the default conversation")
    if args.edges and args.real:
        parser.error("--edges needs the test image")
    if args.trace:
        args.trace.mkdir(parents=True, exist_ok=True)
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
    with (nullcontext(args.out) if args.out else tempfile.TemporaryDirectory()) as folder:
        work = Path(folder).resolve()
        for source in ("EmulatorEcho.cs", "load_fixture.cs"):
            shutil.copyfile(HERE / source, work / source)
        profile = "device" if args.real else "device-test"
        keys = build(work, profile, args.nfc)
        print(f"IMAGE {profile}: {PROFILES[profile]}", flush=True)
        chosen = [Speed(MARGIN_HZ, MARGIN_MIPS)] if args.margin else speeds(MSI_HZ)[:1 if args.persistent or args.update else None]
        traces = [args.trace.resolve() / "device-talk.trace"] if args.trace else []
        if args.edges:
            write_edges(args.edges, ask(work, args.platform, chosen[0]), chosen[0])
        for speed in chosen:
            verify_speed(work, args.platform, speed)
            if args.persistent:
                restart(work, args.platform, speed, args.real, args.save)
            elif args.update:
                update(work, args.platform, speed, keys, args.update == "own")
            else:
                talk(work, args.platform, speed, traces.pop() if traces else None)


if __name__ == "__main__":
    main()

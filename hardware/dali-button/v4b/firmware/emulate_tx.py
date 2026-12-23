import argparse
import bisect
import shutil
import tempfile
import re
from dataclasses import dataclass
from pathlib import Path

from emulate import HERE, MSI_HZ, board, build, honest_mips, platform_text, renode, speeds, verify_speed, words

ECHO_DELAY_US = 40
FILTER_US = {False: 21, True: 25.3}
HALF_US = 417
FRAME_GAP_US = 2000
VIOLATION_US = 1200
VIOLATION = "violation"
SHORT_PRESS = (0x828002, 24)
RETRY_GAP_US = 3900
BREAK_MIN_US = 1000
FOREIGN_HALF_US = 333.4
RECOVERY_FRAME_AFTER_BREAK_US = 3000
RECHARGE_FRAMES_AFTER_BREAK_US = (10000, 25000)
STORE_DIP_AFTER_BREAK_US = 200
STORE_RESTORE_AFTER_BREAK_US = 100000
SHORT_FRAME = (0x01A0, 16)
LONG_FRAME = (0x123456, 24)
COLLISION_US = 624
LATER_COLLISIONS = ((2636, 1), (3904, 1), (5172, 1), (8131, 1), (9108, 0), (11062, 1), (15947, 0), (19855, 1))
PLATFORM_FIXTURE = """
db4bEcho: Miscellaneous.Db4bEcho @ sysbus
    Rx -> gpioPortA@0
    Capture -> timer2@0
    StoreDip -> gpioPortB@0
gpioPortA:
    1 -> db4bEcho@0
"""


@dataclass
class Scenario:
    name: str
    description: str = ""
    collision: bool = False
    collision_us: int = COLLISION_US
    slow_too: bool = True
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
    Scenario("busy-recovery-16", ", a 16-bit frame at 333.4 us half bits received during recovery, then the retry",
             collision=True, recovery_frame=SHORT_FRAME, expected=(1, 1, 0, 0, 0)),
    Scenario("busy-recovery-24", ", a 24-bit frame at 333.4 us half bits received during recovery, then the retry",
             collision=True, recovery_frame=LONG_FRAME, expected=(1, 1, 0, 0, 0)),
    Scenario("busy-recharge", ", 16- and 24-bit frames at 333.4 us half bits received during the recharge wait, "
             "retry only after the store recovers", collision=True, recharge_frames=(SHORT_FRAME, LONG_FRAME),
             expected=(1, 1, 0, 0, 0), run_s=0.2),
    *(Scenario(f"tx-collision-{at}", f" after a collision {at} us into the frame", collision=True, collision_us=at,
               expected=(1, 1, recovered, 0, 0), slow_too=False) for at, recovered in LATER_COLLISIONS),
)


def foreign(frame, after_break_us):
    data, bits = frame
    return f"sysbus.db4bEcho QueueForeignFrame 0x{data:x} {bits} {FOREIGN_HALF_US} {after_break_us}"


def echo(speed):
    slowest = speed.mips < honest_mips(speed.clock_hz)
    yield f"sysbus.db4bEcho FilterMicroseconds {FILTER_US[slowest]}"
    yield f"sysbus.db4bEcho EchoDelayMicroseconds {ECHO_DELAY_US}"


def monitor(image, speed, scenario, trace):
    yield "include @EmulatorEcho.cs"
    yield from board(image.name, trace)
    yield f"sysbus.db4bEcho Dilation {speed.dilation!r}"
    yield from echo(speed)
    for pin in range(12, 16):
        yield f"sysbus.gpioPortB OnGPIO {pin} true"
    yield speed.run_for(0.05)
    yield "sysbus.db4bEcho Peer true"
    yield speed.run_for(0.001)
    yield "sysbus.db4bEcho Peer false"
    yield speed.run_for(0.01)
    yield f"sysbus.db4bEcho CollisionStartMicroseconds {scenario.collision_us}"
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


def checked(image, count):
    frames = image.fields("db4b_app", ("frames",))
    return [*image.transmission, image.status[0], *frames, *image.last, *image.reception, *image.history(count)]


def verify_registers(scenario, actual):
    frames = scenario.frames
    last = frames[-1] if frames else (0, 0)
    history = (len(frames), 0, 0) + tuple(word for frame in frames for word in frame)
    expected = scenario.expected + (len(frames),) + last + history
    if actual != expected:
        raise ValueError(f"expected TX counters, RX count, last frame, written, overwritten, overruns "
                         f"and ordered history {expected}, read {actual}")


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


def verify_press(edges):
    sent = [decode(frame) for frame in split_frames(edges)]
    if sent != [SHORT_PRESS]:
        raise ValueError(f"expected one short press {SHORT_PRESS}, sent {sent}")


def device_edges(stdout, speed):
    return [(speed.bus_us(float(at)), value == "True")
            for at, value in re.findall(r"^EDGE ([0-9.Ee-]+) (True|False)$", stdout, re.M)]


def break_release(edges):
    return next(b[0] for a, b in zip(edges, edges[1:]) if a[1] and not b[1] and b[0] - a[0] >= BREAK_MIN_US)


def verify_retry_edges(edges, scenario, speed):
    restored = break_release(edges) + STORE_RESTORE_AFTER_BREAK_US if scenario.recharge_frames else None
    if scenario.collision:
        i = next(i for i, (a, b) in enumerate(zip(edges, edges[1:])) if b[0] - a[0] > RETRY_GAP_US)
        edges = edges[i + 1:]
    if restored is not None and edges[0][0] < restored:
        raise SystemExit(f"FAIL at {speed} {scenario.name}: retry at {edges[0][0]:.0f} us, "
                         f"before the store recovered at {restored:.0f} us")
    verify_press(edges)


def verify(work, image, speed, scenario, trace):
    trace_file = trace / f"{scenario.name}.trace" if trace else None
    commands = list(monitor(image, speed, scenario, trace_file))
    commands += image.read(checked(image, len(scenario.frames)))
    if trace_file:
        shutil.copyfile(work / image.name, trace_file.with_suffix(".elf"))
    result = renode(work, commands)
    if result.returncode:
        raise SystemExit(f"Renode failed at {speed} {scenario.name}\n{result.stdout}")
    try:
        verify_registers(scenario, words(result.stdout))
    except ValueError as error:
        raise SystemExit(f"FAIL at {speed} {scenario.name}: {error}\n{result.stdout}") from error
    verify_retry_edges(device_edges(result.stdout, speed), scenario, speed)
    print(f"PASS at {speed} {scenario.name}: ARM TIM2 PA1 0x828002 and virtual PA0 echo"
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
        print("IMAGE device-test: scripted STORE and clock reference", flush=True)
        image = build(work, "device-test")
        for index, speed in enumerate(speeds(MSI_HZ)):
            verify_speed(work, args.platform, speed)
            (work / "platform.repl").write_text(platform_text(args.platform, speed, PLATFORM_FIXTURE))
            for scenario in SCENARIOS:
                if index == 0 or scenario.slow_too:
                    verify(work, image, speed, scenario, trace if index == 0 else None)

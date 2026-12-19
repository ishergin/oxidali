from analog import timestamps, replay, sampled
from pathlib import Path
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
HOST = (
    subprocess.check_output(["rustc", "-vV"], text=True)
    .split("host: ")[1]
    .splitlines()[0]
)
TICK = 104
START = """mach create
machine LoadPlatformDescription @platforms/cpus/stm32l071.repl
sysbus LoadBinary @stm32.bin 0x20000000
sysbus.cpu VectorTableOffset 0x20000000
sysbus.cpu PerformanceInMips 8
logLevel 3
sysbus WriteDoubleWord 0x50000000 0xEBFFFCFF
sysbus WriteDoubleWord 0x50000400 0xFFFFFFFF
emulation RunFor "0.0005"
sysbus.gpioPortA OnGPIO 0 true
sysbus.gpioPortB OnGPIO 12 true
sysbus.gpioPortB OnGPIO 13 true
sysbus.gpioPortB OnGPIO 14 true
sysbus.gpioPortB OnGPIO 15 true
emulation RunFor "0.001"
sysbus ReadDoubleWord 0x50000000
sysbus ReadDoubleWord 0x50000400
sysbus ReadDoubleWord 0x50000410
sysbus ReadDoubleWord 0x50000010
"""


def delay(us):
    return f'emulation RunFor "{us / 1e6:.6f}"\n'


def toggle(key):
    pin = f"sysbus.gpioPortB OnGPIO {12 + key} "
    return pin + "false\n" + delay(10000) + pin + "true\n"


def levels(changes):
    last = 0
    for t, state in changes:
        if t > last:
            yield delay(t - last)
        yield "sysbus.gpioPortA OnGPIO 0 " + ("true" if state else "false") + "\n"
        last = t
    yield delay(3000)


def capture(work, tx):
    script = START
    for key in range(4):
        script += toggle(key) + delay(31660)
        script += "".join(
            f"sysbus ReadDoubleWord 0x{0x20004100 + 4 * i:08x}\n" for i in range(51)
        )
        script += "".join(levels(tx[key])) + "sysbus ReadDoubleWord 0x20004000\n"
        script += "sysbus WriteDoubleWord 0x20004000 0\n"
    (work / "capture.resc").write_text(script)
    (work / "cfg").write_text(f"[general]\nhistory-path = {work}/history\n")
    log = subprocess.run(
        [
            "renode",
            "--console",
            "--disable-gui",
            "--plain",
            "--config",
            str(work / "cfg"),
            "-e",
            "include @capture.resc; quit",
        ],
        cwd=work,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=180,
        check=True,
    ).stdout
    vals = [int(v, 16) for v in re.findall(r"^0x[0-9a-fA-F]+$", log, re.M)]
    print("MODER A/B, IDR B/A", list(map(hex, vals[:4])), len(vals))
    assert len(vals) == 4 + 4 * 52, log[-800:]
    assert vals[:4] == [0xEBFFFFF4, 0xFFFFFF, 0xF000, 1], vals[:4]
    return vals[4:]


def run(work):
    subprocess.run(["sh", str(HERE / "build.sh"), str(work)], check=True)
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--offline",
            "--target",
            HOST,
            "--target-dir",
            str(work / "target"),
        ],
        cwd=HERE,
        check=True,
    )
    wire = work / "target" / HOST / "debug/wire"
    tx = subprocess.check_output([wire], text=True).strip()
    supplies = [16, 10, 20.5, 22.5]
    driver = [(i * TICK + 1, int(v == "0")) for i, v in enumerate(tx)]
    changes = [replay(driver, len(tx) * TICK, work, True, v) for v in supplies]
    vals = capture(work, changes)
    for k in range(4):
        v = vals[k * 52 : (k + 1) * 52]
        events = timestamps(v[:-1])
        print(
            "pin",
            k + 12,
            "command supply",
            supplies[k],
            "RX word",
            hex(v[-1]),
            flush=True,
        )
        for supply in supplies:
            edges = replay(events, 290 * TICK, work, False, supply)
            for phase in [0, 26, 52, 78]:
                (work / "rx").write_text(sampled(edges, TICK, phase))
                subprocess.run([wire, work / "rx", str(k)], check=True)
        assert v[-1] == 0x101A0
    print("Oxidali TX -> PA0 -> CPU Manchester check passed 4 times")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(folder))

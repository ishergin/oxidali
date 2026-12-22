from itertools import product
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from h100_traffic import HALF_US, packets, schedule
from plug import compile_decoder, firmware
from release_h100 import as_table


def encode(frames, half):
    samples = bytearray()
    high = b"1"
    for _, _, changes in schedule(frames, half):
        for t, low in changes:
            samples.extend(high * (4000 + round(t) - len(samples)))
            high = b"0" if low else b"1"
    samples.extend(b"1" * 5000)
    return bytes(samples)


def exercise(binary, name, half):
    frames = packets(name, 256)
    expected = [(f.bits, f.word) for f in frames]
    samples = encode(frames, half)
    data = firmware(binary, samples)
    if [(bits, word) for _, bits, word in data.frames] != expected or any(data.result[1:]):
        raise ValueError((name, half, data.result))
    return dict(profile=name, half_us=round(half,5), frames=len(data.frames),
                errors=data.result[1], seconds=len(samples)*1e-6)


if __name__ == "__main__":
    profiles = ("minimum","transaction","p2","p3","p4","p5","query16","query24")
    with TemporaryDirectory() as folder:
        binary = Path(folder)/"decoder"
        compile_decoder(binary)
        cases = product(profiles,(400, HALF_US, 433.3))
        as_table(Path(sys.argv[1]), [exercise(binary, name, half) for name, half in cases])

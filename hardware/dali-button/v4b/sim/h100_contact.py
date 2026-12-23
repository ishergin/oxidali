from itertools import product
from pathlib import Path

from plug import Line, START, WORDS, frames, times
from release_h100 import stage_guard


def scenarios(binary):
    for bits, voltage in product(WORDS,(9.5,9.52,10)):
        line = Line(f"source_{voltage}",v=voltage,ma=50,profile="upper",temp=-20)
        yield binary, line, bits, "open", START, 1e-6
        for instant in (5,8):
            yield binary, line, bits, "bounce", times(bits)[instant], 1e-6


if __name__ == "__main__":
    stage_guard(Path(__file__).parent)
    frames(2, scenarios, "low_contact")

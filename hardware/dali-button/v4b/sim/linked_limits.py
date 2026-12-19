import argparse
from dataclasses import replace, asdict
from itertools import product
import random

from linked_tx import CORNERS, Trial, evaluate, save, sweep


def spread():
    rng = random.Random(0xDB4B)
    for i in range(128):
        pick = rng.uniform
        p = replace(
            CORNERS[0],
            label=f"draw{i}",
            vt25=pick(1.5, 2.5),
            ron=pick(0.036, 0.051),
            ro=pick(8, 22),
            ldo=pick(4.9, 5.1),
            dropout=pick(3, 10),
            cdrive=pick(3, 9),
            coupling=pick(100, 210),
            scale=pick(0.85, 1.15),
            bias=pick(-1, 1),
            store=pick(88, 132),
            eff=pick(0.5, 0.75),
            boost=pick(0.85, 1.2),
        )
        yield Trial(
            p,
            rng.choice(["fixed", "adj"]),
            rng.randint(-20, 85),
            rng.choice([10, 16, 20.5, 22.5]),
            6.10,
            line=rng.choice([1, 10, 47, 100]),
            source=rng.choice([0.05, 0.125, 0.25]),
            word=rng.choice([0x8002, 0xAAAAAA, 0x555555, 0, 0xFFFFFF]),
            tag="spread",
        )


def limits():
    for p, b, t, v in product(CORNERS, ["fixed", "adj"], [-20, 25, 85], [9.5, 10, 16, 22.5]):
        yield Trial(p, b, t, v, 6.10, tag="budget")
    for t, v, leak in product([25, 70, 85], [9.5, 10, 16, 22.5], [0.05, 0.1, 0.25, 0.5, 1, 2]):
        yield Trial(CORNERS[0], "adj", t, v, 6.5, leakage=leak, tag=f"leak{leak}")
    for p, t, v in product([CORNERS[1], CORNERS[3]], [-20, 85], [9.5, 10, 22.5]):
        for load in [0.3, 3, 5]:
            yield Trial(p, "adj", t, v, 6.10, load=load, tag="load")
        for step in [1e-6, 0.25e-6]:
            yield Trial(p, "adj", t, v, 6.10, step=step, tag="refine")
    for p, t, v, a, c in product([CORNERS[0], CORNERS[3]], [-20, 85], [9.5, 10, 16, 22.5], [0.05, 0.25], [1, 10, 100]):
        yield Trial(p, "adj", t, v, 6.5, source=a, line=c, tag="line")
    for p, t, b, a, delay in product(CORNERS, [-20, 85], [9.5, 10, 16, 22.5], [0.05, 0.25], [17, 27]):
        yield Trial(p, "adj", t, b, 5.75, source=a, capture_us=delay, tag=f"filter{delay}")
    for t, b, leak in product([-20, 25, 85], [9.5, 10, 16, 22.5], [10, 160, 320]):
        yield Trial(CORNERS[0], "adj", t, b, 6.1, d8_na=leak, tag=f"d8_{leak}")
    yield from spread()


def run_case(x):
    row = evaluate(x)
    return (
        row
        | dict(
            group="d8" if x.tag.startswith("d8_") else "".join(c for c in x.tag if c.isalpha()),
            word=f"{x.word:06x}",
            step_us=x.step * 1e6,
        )
        | asdict(x.part)
    )


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--jobs", type=int, default=5)
    save("linked_limits", sweep(run_case, list(limits()), cli.parse_args().jobs))

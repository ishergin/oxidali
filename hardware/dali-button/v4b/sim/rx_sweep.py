from itertools import product

from receiver_margin import divider
from transient import save, sweep


def cases():
    for top, bottom in ((330, 91), (316, 91), (330, 95.3)):
        for item in product([-20, 25, 85], [-1, 1], [6.5, 9.5], [-1, 1], [-1, 1], [0, 160, 320]):
            yield item, top, bottom


def evaluate(case):
    item, top, bottom = case
    row = divider(item, top, bottom)
    return dict(row, case=f"{top}_{bottom}_{row['case']}", r12_k=top, r13_k=bottom)


if __name__ == "__main__":
    save("rx_sweep", sweep(evaluate, cases(), 2))

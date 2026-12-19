from dataclasses import replace

import matplotlib as mpl

mpl.use("Agg")
import matplotlib.pyplot as plt
from transient import cross

from linked_tx import CORNERS, Trial, TX, waveform
from plug import Line, TAP, J1, trace, SOURCES
from plug_start import cold
import run

TEAL = "#00796e"
NAVY = "#163c63"
RED = "#ba4226"
GRAY = "#708196"
mpl.rcParams.update(
    {
        "svg.hashsalt": "DB4B",
        "svg.fonttype": "none",
        "font.size": 10,
        "font.family": "DejaVu Sans",
        "axes.spines.top": False,
        "axes.spines.right": False,
        "axes.edgecolor": "#a8b9c8",
        "axes.titleweight": "bold",
        "axes.labelcolor": NAVY,
        "axes.titlecolor": NAVY,
        "legend.frameon": False,
        "lines.linewidth": 1.7,
        "axes.titlelocation": "left",
        "axes.titlepad": 12,
        "xtick.color": NAVY,
        "ytick.color": NAVY,
    }
)


def canvas(title):
    fig, axs = plt.subplots(2, 2, figsize=(12.5, 7.2))
    fig.subplots_adjust(hspace=0.57, wspace=0.23, top=0.84, bottom=0.095, left=0.075, right=0.975)
    fig.suptitle(title, x=0.075, y=0.96, ha="left", color=NAVY, fontweight="bold", fontsize=17)
    for ax in axs.flat:
        ax.grid(axis="y", color="#e6ecf1")
        ax.set_axisbelow(True)
    return fig, axs.flat


def export(fig, name):
    fig.savefig(run.HERE / (name + ".svg"), metadata={"Date": None})
    plt.close(fig)


def edge(volt, current):
    w = trace(Line(), step=0.25e-9)
    ns = (w["time"] - 1e-6) * 1e9
    for ax in (volt, current):
        ax.set(xlim=(-10, 250), xlabel="Time after contact (ns)")
    volt.plot(ns, w[J1], color=TEAL, label="J1")
    volt.plot(ns, w[TAP], color=NAVY, label="Existing tap")
    volt.axhline(8, color=GRAY, ls="--", lw=1)
    volt.set(title="A    First crossing   ·   34 ns from 10% to 90%", ylabel="Voltage (V)", ylim=(-1, 22))
    volt.legend(loc="lower right")
    current.plot(ns, w["v(draw)"] * 1000, color=RED)
    current.set(title="B    Current into J1   ·   local capacitance discharges", ylabel="Positive current (mA)")
    current.annotate(
        "660 mA peak", xy=(37, 660), xytext=(90, 560), color=RED, arrowprops={"arrowstyle": "->", "color": RED}
    )


def compare(normal, weak):
    for ax, line, title in [
        (normal, SOURCES[0], "C    250 mA source   ·   10 nF at tap"),
        (weak, SOURCES[5], "D    2.25 mA source   ·   0.1 nF at tap"),
    ]:
        for kind, color in [("open", GRAY), ("once", TEAL if ax == normal else RED)]:
            w = trace(line, kind, at=3896, bits=24)
            ax.plot(
                w["time"] * 1000 - 3.896,
                w[TAP],
                color=color,
                lw=1.3,
                label="Before" if kind == "open" else "With button",
                ls="--" if kind == "open" else "-",
            )
        ax.axhline(8, color=GRAY, ls=":", lw=1)
        ax.set(title=title, xlim=(6, 14), ylim=(0, 25), xlabel="Time after contact (ms)", ylabel="Tap voltage (V)")
        ax.legend(loc="upper right", ncol=2)


def startup(ax):
    for c, color in [(88, TEAL), (176, NAVY)]:
        x = Trial(replace(CORNERS[0], store=c), "adj", 25, 16, 0, 0.3, step=40e-6)
        w = cold(x)
        ax.plot(w["time"] * 1e3, w["v(store)"], color=color, label=f"STORE {c} µF")
        ax.plot(w["time"] * 1e3, w["v(rail)"], color=color, ls="--")
    ax.axhline(6.0, color=RED, ls=":")
    ax.set(
        title="A    Cold start   ·   AP63200, 16 V, 25 °C",
        xlim=(0, 1150),
        ylim=(0, 14),
        ylabel="Voltage (V)",
        xlabel="Time (ms)     ·     dashed traces show 3V3",
    )
    ax.legend(loc="upper left")


def gate(ax):
    w = waveform(Trial(CORNERS[0], "adj", 25, 16, 6.1, step=0.25e-6))
    for name, desc, col in [("vdrive", "U5", NAVY), ("s1", "U6", TEAL), ("g", "Q1 gate", RED)]:
        ax.plot((w["time"] - TX) * 1e6, w["v(" + name + ")"], color=col, label=desc)
    ax.set(
        xlim=(-10, 70),
        ylim=(-0.3, 6.5),
        title="B    First TX edge   ·   16 V, 25 °C",
        xlabel="Time after TX command (µs)",
        ylabel="Voltage (V)",
    )
    ax.legend(loc="upper right", ncol=3)


def drain(ax):
    for start, col in [(6.0, TEAL), (6.5, NAVY)]:
        w = waveform(Trial(CORNERS[3], "adj", 85, 10, start))
        ax.plot((w["time"] - TX) * 1000, w["v(store)"], color=col, label=f"{start:.1f} V start")
    ax.axhline(4.95, color=GRAY, ls="--", label="Hold")
    ax.set(
        xlim=(0, 22),
        ylim=(4.85, 6.85),
        title="C    24-bit TX   ·   72 µF stress, 10 V, 85 °C",
        xlabel="Frame time (ms)",
        ylabel="STORE (V)",
    )
    ax.legend(loc="upper right", ncol=3, fontsize=9)


def interval(ax):
    w = waveform(Trial(CORNERS[0], "adj", 85, 10, 6.5, source=0.05, step=0.25e-6))
    t = (w["time"] - TX) * 1e6
    edges = cross(t[t >= 0], w["v(vbus)"][t >= 0], 8)[0]
    t -= edges[0]
    ax.axvspan(400, 433.3, color="#d3ece6", label="Timing window")
    ax.axhline(8, color=GRAY, ls="--")
    ax.plot(t, w["v(vbus)"], color=RED)
    ax.axvline(417 + w["offset"] - edges[0], color=NAVY, ls=":", label="Release command")
    ax.set(
        xlim=(396, 465),
        ylim=(0, 12),
        title="D    Adaptive release   ·   50 mA, 100 nF, 10 V",
        xlabel="Time after falling 8 V crossing (µs)",
        ylabel="J1 (V)",
    )
    ax.legend(loc="upper left", fontsize=9)


if __name__ == "__main__":
    fig, (a, b, c, d) = canvas("DB4B   /   Live connection at 16 V     •     10 m cable, 2 mA background load")
    edge(a, b)
    compare(c, d)
    export(fig, "plug")
    fig, (a, b, c, d) = canvas("DB4B   /   Driver supply, gate voltage and bus timing")
    startup(a)
    gate(b)
    drain(c)
    interval(d)
    export(fig, "linked")

import argparse
import csv
import hashlib
import json
from pathlib import Path
import shutil

from netlist import swap

HERE = Path(__file__).resolve().parent
FIRMWARE = HERE.parent / "firmware"
REPOSITORY = HERE.parents[3]
CRATES = "../../../../crates"
BUDGET_ROOT = "HERE.parents[3]"
SHORT_PRESS_EDGES = 44


def stage_workspace(target):
    for part in ("src", "host"):
        shutil.copytree(FIRMWARE / part, target / part)
    shutil.copy2(REPOSITORY / "rust-toolchain.toml", target)
    manifest = target / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace(CRATES, str(REPOSITORY / "crates")))
    budget = target / "cycle_budget.py"
    budget.write_text(budget.read_text().replace(BUDGET_ROOT, f"Path({str(REPOSITORY)!r})"))


def stage(folder):
    target = folder / "sim"
    target.mkdir(parents=True)
    for parent, suffixes in ((HERE, (".py", ".inc")), (FIRMWARE, (".rs", ".toml", ".lock", ".py", ".sh", ".ld", ".cs"))):
        dest = folder / parent.name
        dest.mkdir(exist_ok=True)
        for path in parent.iterdir():
            if path.suffix in suffixes and path.is_file():
                shutil.copy2(path, dest)
    stage_workspace(folder / FIRMWARE.name)
    shutil.copyfile(target / "board_h100.inc", target / "board.inc")
    script = target / "run.py"
    script.write_text(swap(script.read_text(), "v_u1_pk max par('v(rect)-v(chg)')", "v_u1_pk max par('v(uin)-v(chg)')"))
    return target


MODEL_GROUPS = (
    ("SPICE", "input", "BR1 F1 RV1 C1 R28 Q2 Q3 Q4 Q5 R32 R33 C35 C36 R37 D1 D3 D4 D5 D6"),
    ("aggregate", "series resistance", "R29 R30 R31 R34 R35 R36 R38 R39 R40 R41 R42 R43"),
    ("SPICE", "charge clamp", "R47 D10 D2 D7"),
    ("behavioral", "current regulator", "U1 R1 R2"),
    ("aggregate", "STORE and ESR", "C2 C6 C10 C34"),
    ("behavioral", "supervisor", "U2 C3 R3 R4 R5 R6"),
    ("averaged", "AP63200 and DC feedback", "U4 R45 R46"),
    ("omitted", "buck switch node and phase compensation", "C7 C41 L1"),
    ("aggregate", "effective 3V3 capacitance", "C8 C9 C12 C15 C19 C20 C21 C22 C23 C24 C32"),
    ("aggregate", "effective VDRV capacitance", "C11 C13"),
    ("behavioral", "VDRV and logic translator", "U5 U6"),
    ("SPICE", "TX and pulldown", "Q1 C14 C33 R7 R8 R9 R44 D9"),
    ("aggregate", "AC coupling", "C37 C38"),
    ("SPICE", "RX ADC and key 1", "R10 R11 D8 R12 R13 C16 C17 R14 R15 C18 R17 C26"),
    ("behavioral", "comparator", "U7"),
    ("ARM", "processor and interrupt execution", "U8"),
    ("digital", "reference clock and captures", "Y1"),
    ("omitted", "crystal startup and reset network", "C39 C40 C25 R16"),
    ("digital", "host tests for keys 2 to 4", "C27 C28 C29 R18 R19 R20"),
    ("digital", "NFC I2C peripheral", "U9"),
    ("omitted", "NFC rail and pullups", "R25 R26 R27 C31"),
    ("DNP", "external antenna tuning", "C30"),
    ("omitted", "optional indicators", "R21 R22 R23 R24"),
    ("port", "external access", "J1 J2 J3 J4 J5 TP1 TP2 TP3 TP4 TP5 TP6 TP7 TP8"),
)


def positions(parts):
    result = {}
    for mode, block, refs in MODEL_GROUPS:
        for key in refs.split():
            if key in result or key not in parts:
                raise ValueError(f"unexpected or duplicate {key}")
            result[key] = dict(ref=key, resolution=mode, block=block, value=parts[key]["value"],
                               variant=parts[key]["variant"], easyeda_bom_flag=parts[key]["bom"])
    missing = set(parts)-set(result)
    if missing:
        raise ValueError(f"missing model assignments: {missing}")
    return list(result.values())


def validate_record(rows, expected):
    import math
    seen, failures = set(), []
    for row in rows:
        if not row["verdict"]:
            continue
        lo, hi = float(row["min"]), float(row["max"])
        key = row["case"], row["quantity"], lo, hi
        if key in seen or key not in expected:
            raise ValueError(f"invalid limit or duplicate {key}")
        seen.add(key)
        val = float(row["value"])
        if not math.isfinite(val) or row["verdict"] != ("ok" if lo <= val <= hi else "FAIL"):
            raise ValueError(f"unverifiable result {key}")
        if row["verdict"] == "FAIL":
            failures.append(row)
    if seen != set(expected):
        raise ValueError("incomplete regression")
    return failures


def as_table(path, rows):
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def table(path, count):
    with path.open() as stream:
        rows = list(csv.DictReader(stream))
    if len(rows) != count:
        raise ValueError(f"{path.name}: {len(rows)} of {count} rows")
    return rows


def read_regression(target):
    import run
    limits = {(c["name"], k, float(f"{a:g}"),float(f"{b:g}")) for c in run.cases() for k,a,b in c["checks"]}
    with (target/"results.csv").open() as stream:
        failures = validate_record(csv.DictReader(stream),limits)
    return len(limits), failures


def fingerprint(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stage_guard(target):
    if (target/"board.inc").read_bytes() != (HERE/"board_h100.inc").read_bytes():
        raise ValueError("wrong board revision")
    if "v_u1_pk max par('v(uin)-v(chg)')" not in (target/"run.py").read_text():
        raise ValueError("wrong U1 probe")
    for source in (target/"out").glob("*.cir"):
        if ".include ../board.inc" not in source.read_text():
            raise ValueError(f"wrong deck {source}")


def numbers(rows, key):
    import math
    values = [float(row[key]) for row in rows]
    if not values or not all(map(math.isfinite, values)):
        raise ValueError(f"missing or nonfinite {key}")
    return values


def start_checks(folder):
    from itertools import product
    import pulse_review as p
    from transient import sweep

    cases = product(["H100"], [-20,25,85], [30,50], ["cold","warm5ms"], [-1,1], [9.5,16,22.5])
    as_table(folder/"start.csv", sweep(p.startup, cases, 2))
    as_table(folder/"edge.csv", sweep(p.precise, (c for c in p.narrow_edges() if c[0]=="H100"), 2))


def counts(root):
    staged = dict(results=953, tx_guard=60, tx_timer=32, receiver_margin=144, rx_sweep=432,
                  hotplug_guard=168, contact_phase=108, plug_edges=107, low_contact=27)
    separate = dict(schedule=50, active=12, start=72, edge=11, compensated=72, uncompensated=36, stream=24, gaps=11, minute=4, reply_phases=16, boot=24, discharge=8)
    return {**{root/"batch/sim"/f"{k}.csv": v for k,v in staged.items()},
            **{root/f"{k}.csv": v for k,v in separate.items()}}


def screen(tables):
    guard = [r for r in tables["tx_guard"] if float(r["initial_v"]) >= 6]
    if len(guard) != 52 or min(numbers(guard, "pass")) != 1:
        raise ValueError("TX start guard")
    for name in ("rx_sweep","receiver_margin"):
        if min(numbers(tables[name],"correct")) != 1:
            raise ValueError(name)
    for name,key in (("tx_timer","margin_us"),("compensated","strict_us"),("reply_phases","strict_us")):
        if min(numbers(tables[name],key)) <= 0:
            raise ValueError(f"{name} outside timing")
    for row in tables["hotplug_guard"]:
        valid = row["contact"] != "short"
        if int(row["decoded_ok"]) != valid or int(row["lost_decoded_ok"]) == valid:
            raise ValueError("hotplug control")
    if any(int(r["lost_decoded_ok"]) or int(r["lost_ok_6v5"]) or int(r["lost_ok_9v5"]) for r in tables["low_contact"]):
        raise ValueError("new contact loss on weak source")
    if min(numbers(tables["contact_phase"], "decoded")) != 16:
        raise ValueError("hotplug phases")


def arm_checks(root, dest):
    images = set()
    for profile in ("normal", "low"):
        folder = root/"arm2"/profile
        record = json.loads((folder/"result.json").read_text())
        if record["case"] != profile or record["rx_hex"] != "01A0" or record["tx_hex"] != "828002":
            raise ValueError(f"{profile} word mismatch")
        if not (record["edges"] == SHORT_PRESS_EDGES and record["rail_full_min_v"] >= 3 and record["margin_us"] > 0):
            raise ValueError(f"{profile} not qualified")
        numbers(table(folder/"edges.csv",SHORT_PRESS_EDGES),"analog_filtered_echo_delay_us")
        images.add(fingerprint(folder/"application.bin"))
        for name in ("edges.csv", "result.json"):
            shutil.copyfile(folder/name, dest/f"arm_{profile}_{name}")
    if len(images) != 1:
        raise ValueError("different firmware images")
    return images.pop()


def supplementary(root, dest):
    replies = table(root/"device-trace/reply_arm.csv", 8)
    if min(numbers(replies, "strict_us")) <= 0 or any(not 5500 <= x <= 10500 for x in numbers(replies,"virtual_gap_us")):
        raise ValueError("backward reply")
    as_table(dest/"reply_arm.csv", replies)
    for clock in (4194304, 3788800):
        folder = root/f"dali-{clock}"
        summary = json.loads((folder/"cycle_summary.json").read_text())
        if summary["clock_hz"] != clock or summary["i2c_byte_accesses"] or not summary["adc_freshness_ok"]:
            raise ValueError("standalone DALI coverage")
        if min(numbers(table(folder/"power.csv",4),"rail_min")) < 3:
            raise ValueError("standalone DALI power")
        (dest/folder.name).mkdir()
        for name in ("cycle_summary.json","monitor.log","load_bins.csv","pa1_edges.csv","power.csv"):
            shutil.copyfile(folder/name,dest/folder.name/name)


def recovery_checks(rows):
    import hvcheck
    expected = {(hvcheck.recovery_deck(c, 60, "60u")[1].label, c.temp, c.mov) for c in hvcheck.RECOVERIES}
    actual = {(row["case"], float(row["temp_c"]), float(row["mov_v"])) for row in rows}
    if len(rows) != len(expected) or expected != actual:
        raise ValueError("incomplete 60 s recovery coverage")
    for key in ("vds2", "p2", "p_q2", "late_vgs", "gate_recovered", "store_pk", *hvcheck.RECOVERY_EXTRA):
        numbers(rows, key)
    if any(numbers(rows, "rx_errors")) or min(numbers(rows, "released")) < 1.65:
        raise ValueError("recovery receive or release failure")
    if min(numbers(rows, "rail_recovered")) < 3:
        raise ValueError("recovery power")
    if min(numbers(rows, "tx_high")) < 9.5 or max(numbers(rows, "tx_low")) > 4.5:
        raise ValueError("recovery bus levels")


def audit(root):
    import pulse_check
    target, dest = root/"batch/sim", root/"evidence"
    stage_guard(target)
    tables = {p.stem:table(p,n) for p,n in counts(root).items()}
    screen(tables)
    recovery = table(root/"hvcheck-recovery.csv", 2)
    recovery_checks(recovery)
    total, failures = read_regression(target)
    pulse_check.comparison("H100", root/"loop")
    dest.mkdir()
    supplementary(root, dest)
    as_table(dest/"hvcheck-recovery.csv", recovery)
    for path in counts(root):
        shutil.copyfile(path, dest/path.name)
    (dest/"loop").mkdir()
    for path in (root/"loop").glob("*.csv"):
        shutil.copyfile(path, dest/"loop"/path.name)
    parts = HERE.parent/"checks/netlist.json"
    as_table(dest/"positions.csv", positions(json.loads(parts.read_text())))
    if failures:
        as_table(dest/"holds.csv", failures)
    return dict(decision="HOLD", recovery_60s=len(recovery), board=fingerprint(target/"board.inc"), netlist=fingerprint(parts),
                binary=arm_checks(root,dest), raw_checks=total, raw_failed=len(failures),
                rows={k:len(v) for k,v in tables.items()})


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("directory", type=Path)
    cli.add_argument("--mode", choices=("stage","starts","audit"), default="stage")
    args = cli.parse_args()
    root = args.directory.resolve()
    if args.mode == "audit":
        record = json.dumps(audit(root), indent=2)
        (root/"evidence/index.json").write_text(record+"\n")
        print(record)
    elif args.mode == "starts":
        start_checks(root)
    else:
        print(stage(root))

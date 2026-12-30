#!/usr/bin/env python3
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CASES = ROOT / "documentation" / "product-design" / "runtime-modules" / "rooms" / "cases.md"
STATUS = ROOT / "documentation" / "product-design" / "status.md"
FEATURES = ROOT / "tests" / "dali2rust-bdd" / "features"
CRATES = ROOT / "crates"
CASE = re.compile(r"^\| (\d+)\.(\d+) \| ([^|]+) \| [^|]+ \| [^|]+ \| ([^|]+) \| ([^|]+) \|$")
CASE_START = re.compile(r"^\| \d")
STAGE_ROW = re.compile(r"^\| (R20-[A-Z]) [^|]*\| ([^|]+?) \|", re.M)
LATER_STAGE = re.compile(r"этап [234]")
KINDS = ("обычный", "сбой")
DONE = "готово"
NOT_BUILT = "—"
SCENARIO_ID = re.compile(r"(?:ROOM|NIGHT|MASTER)-\d{3}")
SCENARIO_TAG = re.compile(r"@id:((?:ROOM|NIGHT|MASTER)-\d{3})\b")
CRATE_TEST = re.compile(r"`(\w+)`")
TEST_FUNCTION = re.compile(r"#\[test\]\s+fn (\w+)\(")


def tagged_scenarios():
    return {tag for path in FEATURES.rglob("*.feature") for tag in SCENARIO_TAG.findall(path.read_text(encoding="utf-8"))}


def crate_tests():
    return {name for path in CRATES.rglob("*.rs") for name in TEST_FUNCTION.findall(path.read_text(encoding="utf-8"))}


def cases():
    for number, line in enumerate(CASES.read_text(encoding="utf-8").splitlines(), 1):
        if CASE_START.match(line):
            yield number, CASE.match(line)


def out_of_order(section, item, last):
    follows_in_section = section == last[0] and item == last[1] + 1
    return not follows_in_section and (section, item) != (last[0] + 1, 1)


def proof_errors(proof, scenarios, tests):
    if proof == NOT_BUILT:
        return []
    named = [part.strip() for part in proof.split(",")]
    unknown = []
    for part in named:
        test = CRATE_TEST.fullmatch(part)
        if test.group(1) not in tests if test else not (SCENARIO_ID.fullmatch(part) and part in scenarios):
            unknown.append(f"{part} is neither a scenario nor a crate test")
    return unknown


def case_errors(case, stages, scenarios, tests):
    _, _, kind, stage, proof = case.groups()
    errors = proof_errors(proof, scenarios, tests)
    if kind not in KINDS:
        errors.append(f"unknown kind '{kind}'")
    if stage not in stages and not LATER_STAGE.fullmatch(stage):
        errors.append(f"stage '{stage}' has no row in status.md")
    if proof == NOT_BUILT and stages.get(stage) == DONE:
        errors.append(f"{stage} is finished and this case has no proof")
    return errors


def main():
    stages = dict(STAGE_ROW.findall(STATUS.read_text(encoding="utf-8")))
    scenarios, tests = tagged_scenarios(), crate_tests()
    errors, cited, last, count = [], set(), (0, 0), 0
    for number, case in cases():
        where = f"{CASES.relative_to(ROOT)}:{number}"
        if not case:
            errors.append(f"{where}: not a row of a case")
            continue
        at = (int(case.group(1)), int(case.group(2)))
        if out_of_order(*at, last):
            errors.append(f"{where}: {at[0]}.{at[1]} does not follow {last[0]}.{last[1]}")
        last, count = at, count + 1
        cited.update(SCENARIO_ID.findall(case.group(5)))
        errors.extend(f"{where}: {error}" for error in case_errors(case, stages, scenarios, tests))
    errors.extend(f"{ident} proves no case of {CASES.relative_to(ROOT)}" for ident in sorted(scenarios - cited))
    if not count:
        errors.append(f"{CASES.relative_to(ROOT)}: no case found")
    for error in errors:
        print(f"  {error}", file=sys.stderr)
    if errors:
        print(f"verify_room_cases: {len(errors)} problem(s)", file=sys.stderr)
        return 1
    print(f"verify_room_cases: OK ({count} cases, {len(scenarios)} scenarios)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

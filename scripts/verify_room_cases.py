#!/usr/bin/env python3
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROOMS = ROOT / "documentation" / "product-design" / "runtime-modules" / "rooms"
CASES = (ROOMS / "cases.md", ROOMS / "cases-together.md", ROOMS / "cases-masters.md", ROOMS / "cases-house.md", ROOMS / "cases-hcl.md")
FEWEST_CASES = 481
STATUS = ROOT / "documentation" / "product-design" / "status.md"
FEATURES = ROOT / "tests" / "dali2rust-bdd" / "features"
CRATES = ROOT / "crates"
CASE = re.compile(r"^\| (\d+)\.(\d+) \| ([^|]+) \| [^|]+ \| [^|]+ \| ([^|]+) \| ([^|]+) \|$")
CASE_START = re.compile(r"^\| \d")
STAGE_ROW = re.compile(r"^\| (R20-[A-Z]) [^|]*\| ([^|]+?) \|", re.M)
LATER_STAGE = re.compile(r"этап [234]")
KINDS = ("обычный", "сбой")
DONE = "готово"
UNFINISHED = "@wip"
NOT_BUILT = "—"
SCENARIO_ID = re.compile(r"(?:ROOM|NIGHT|MASTER)-\d{3}")
SCENARIO_TAG = re.compile(r"@id:((?:ROOM|NIGHT|MASTER)-\d{3})\b")
CRATE_TEST = re.compile(r"`([\w-]+)::(\w+)`")
TEST_FUNCTION = re.compile(r"#\[test\]\s+fn (\w+)\(")


def tag_blocks(text):
    block = []
    for line in map(str.strip, text.splitlines()):
        if line.startswith("@"):
            block.append(line)
        elif line:
            if block:
                yield line, " ".join(block)
            block = []


def tagged_scenarios():
    finished = set()
    for path in FEATURES.rglob("*.feature"):
        blocks = list(tag_blocks(path.read_text(encoding="utf-8")))
        if any(line.startswith("Feature") and UNFINISHED in tags for line, tags in blocks):
            continue
        finished.update(tag for _, tags in blocks if UNFINISHED not in tags for tag in SCENARIO_TAG.findall(tags))
    return finished


def crate_tests():
    return {
        (path.relative_to(CRATES).parts[0], name)
        for path in CRATES.rglob("*.rs")
        for name in TEST_FUNCTION.findall(path.read_text(encoding="utf-8"))
    }


def cases():
    for path in CASES:
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if CASE_START.match(line):
                yield f"{path.relative_to(ROOT)}:{number}", CASE.match(line)


def proof_errors(proof, scenarios, tests):
    if proof == NOT_BUILT:
        return []
    named = [part.strip() for part in proof.split(",")]
    unknown = []
    for part in named:
        test = CRATE_TEST.fullmatch(part)
        if test.groups() not in tests if test else not (SCENARIO_ID.fullmatch(part) and part in scenarios):
            unknown.append(f"{part} is neither a finished scenario nor a test of the named crate")
    return unknown


def case_errors(case, stages, scenarios, tests):
    _, _, kind, stage, proof = case.groups()
    errors = proof_errors(proof, scenarios, tests)
    if kind not in KINDS:
        errors.append(f"unknown kind '{kind}'")
    if stage not in stages and not LATER_STAGE.fullmatch(stage):
        errors.append(f"stage '{stage}' has no row in status.md")
    if proof == NOT_BUILT and stages.get(stage, "").startswith(DONE):
        errors.append(f"{stage} is finished and this case has no proof")
    return errors


def main():
    stages = dict(STAGE_ROW.findall(STATUS.read_text(encoding="utf-8")))
    scenarios, tests = tagged_scenarios(), crate_tests()
    errors, cited, last, count = [], set(), {}, 0
    for where, case in cases():
        if not case:
            errors.append(f"{where}: not a row of a case")
            continue
        section, item = int(case.group(1)), int(case.group(2))
        if item != last.get(section, 0) + 1:
            errors.append(f"{where}: {section}.{item} does not follow {section}.{last.get(section, 0)}")
        last[section], count = item, count + 1
        cited.update(SCENARIO_ID.findall(case.group(5)))
        errors.extend(f"{where}: {error}" for error in case_errors(case, stages, scenarios, tests))
    errors.extend(f"{ident} proves no case of {ROOMS.relative_to(ROOT)}" for ident in sorted(scenarios - cited))
    if sorted(last) != list(range(1, len(last) + 1)):
        errors.append(f"{ROOMS.relative_to(ROOT)}: a section of cases is missing among {sorted(last)}")
    if count < FEWEST_CASES:
        errors.append(f"{ROOMS.relative_to(ROOT)}: {count} cases, and there were {FEWEST_CASES}")
    for error in errors:
        print(f"  {error}", file=sys.stderr)
    if errors:
        print(f"verify_room_cases: {len(errors)} problem(s)", file=sys.stderr)
        return 1
    print(f"verify_room_cases: OK ({count} cases, {len(scenarios)} scenarios)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

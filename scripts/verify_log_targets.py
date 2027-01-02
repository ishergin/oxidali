#!/usr/bin/env python3
import argparse
import re
import sys
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))
from verify_spawn_sites import analyse, device_closure, host_scope

TARGET_LIST = "crates/dali2rust-firmware/src/composition/esp_idf.rs"
SILENT = "scripts/log_targets_silent.txt"
LIST_BODY = re.compile(r"const PROJECT_LOG_TARGETS: &\[&str\] = &\[(.*?)\];", re.S)
LITERAL = re.compile(r'"([^"]+)"')
CALL = re.compile(r"(?<!\w)(info|debug|trace)!\s*[({\[]\s*(?:target:\s*([^,]+),)?")
NAMED_TARGET = r"\b{}: &(?:'static )?str = \"([^\"]+)\""
ROOT_FILES = ("lib.rs", "main.rs")
OTHER_IMAGES = "bin"


def module_path(crate, inside):
    parts = list(inside.parts[:-1])
    if inside.name != "mod.rs" and inside.name not in ROOT_FILES:
        parts.append(inside.stem)
    return "::".join([crate.replace("-", "_"), *parts])


def target_of(written, path, sources):
    if written.startswith('"'):
        return written.strip('"')
    named = re.compile(NAMED_TARGET.format(re.escape(written.split("::")[-1])))
    found = next((hit for text in sources for hit in [named.search(text)] if hit), None)
    if found is None:
        raise SystemExit(f"verify_log_targets: {path}: the log target `{written}` has no string literal")
    return found.group(1)


def logging_modules(root):
    production, on_device = analyse(root), device_closure(root)
    host, sources = host_scope(root, production), [text for text, _ in production.values()]
    levels = {}
    for path, (text, code) in production.items():
        parts = path.relative_to(root).parts
        if parts[0] != "crates" or parts[1] not in on_device or parts[3] == OTHER_IMAGES:
            continue
        for call in CALL.finditer(code):
            if host.holds(path, call.start()):
                continue
            written = text[slice(*call.span(2))].strip() if call.group(2) else ""
            named = target_of(written, path, sources) if written else module_path(parts[1], Path(*parts[3:]))
            levels.setdefault(named, set()).add(call.group(1))
    return levels


def listed_targets(root):
    body = LIST_BODY.search((root / TARGET_LIST).read_text(encoding="utf-8"))
    if body is None:
        raise SystemExit(f"verify_log_targets: no PROJECT_LOG_TARGETS in {TARGET_LIST}")
    return LITERAL.findall(body.group(1))


def silent_targets(root):
    lines = (root / SILENT).read_text(encoding="utf-8").splitlines()
    rows = [line.split(None, 1) for line in lines if line.strip() and not line.startswith("#")]
    unreasoned = [row[0] for row in rows if len(row) < 2]
    return [row[0] for row in rows], [f"{SILENT}: {name} has no reason" for name in unreasoned]


def problems(levels, listed, silent):
    informing = {name for name, used in levels.items() if "info" in used}
    found = [
        f"{name} logs at info, and neither {TARGET_LIST} nor {SILENT} names it: its lines never reach the serial log"
        for name in sorted(informing - set(listed) - set(silent))
    ]
    found += [f"{TARGET_LIST}: {name} logs nothing below a warning; drop it" for name in listed if name not in levels]
    found += [f"{SILENT}: {name} logs nothing at info; drop it" for name in silent if name not in informing]
    found += [f"{name} is both a project target and a silent one" for name in sorted(set(listed) & set(silent))]
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=SCRIPTS.parent)
    root = parser.parse_args().root.resolve()
    levels, listed = logging_modules(root), listed_targets(root)
    silent, found = silent_targets(root)
    found += problems(levels, listed, silent)
    if found:
        print("\n".join(found), file=sys.stderr)
        print(f"verify_log_targets: FAIL ({len(found)} problem(s))", file=sys.stderr)
        return 1
    print(f"verify_log_targets: OK ({len(listed)} project targets, {len(silent)} silent ones)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

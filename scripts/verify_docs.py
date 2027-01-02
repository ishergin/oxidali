#!/usr/bin/env python3
import re
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parent.parent
CAPS_FILE = ROOT / "scripts" / "doc_size_caps.txt"
DEFAULT_CAP_KB = 40
SHINGLE_WORDS = 40
LINK = re.compile(r"(?:\[[^\]]*\]\(\s*|^\[[^\]]+\]:\s+)([^)\s]+)", re.M)
CODE_SPAN = re.compile(r"`[^`\n]*`")
HEADING = re.compile(r"^#{1,6}\s+(.+?)[\s#]*$")
BACKTICKED = re.compile(r"`([^`]+)`")
TEST_NAME = re.compile(r"\b[a-z][a-z0-9]*(?:_[a-z0-9]+){4,}\b")
CODE_SUFFIXES = (".c", ".feature", ".h", ".js", ".json", ".mjs", ".py", ".rs", ".sh", ".toml", ".ts", ".tsx", ".txt", ".yml")
ESP_IDF_PREFIXES = ("esp_", "heap_caps_", "httpd_")
MARKDOWN_SUFFIXES = (".md", ".mdc")
ISO_DATE = re.compile(r"\b20\d\d-\d\d-\d\d\b")
FENCE = re.compile(r"^\s*(```|~~~)")
KNOWN_ISSUES = "documentation/product-design/known-issues.md"
OPENING_DATE = re.compile(r"^- \*\*Статус:\*\* (открыт|ждёт стенда) с 20\d\d-\d\d-\d\d")
EXCLUDED = ("web/design-system/", "crates/dali2rust-firmware/assets/")
SHINGLE_EXCLUDED = ("AGENTS.md",)


def tracked_markdown():
    res = subprocess.run(["git", "ls-files", "*.md", "*.mdc"], cwd=ROOT, capture_output=True, text=True, check=True)
    files = [f for f in res.stdout.splitlines() if f and not f.startswith(EXCLUDED)]
    return [f for f in files if (ROOT / f).exists()]


def untracked_markdown():
    res = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard", "*.md"], cwd=ROOT, capture_output=True, text=True
    )
    return [f for f in res.stdout.splitlines() if f and not f.startswith(EXCLUDED)]


def prose_lines(text):
    in_fence = False
    for number, line in enumerate(text.splitlines(), 1):
        if FENCE.match(line):
            in_fence = not in_fence
            continue
        if not in_fence:
            yield number, line


def slug(title):
    plain = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", title).replace("*", "").lower()
    return re.sub(r"[^\w\- ]", "", plain).replace(" ", "-")


def anchors_of(text):
    anchors, seen = set(), Counter()
    for _, line in prose_lines(text):
        heading = HEADING.match(line)
        if heading:
            name = slug(heading.group(1))
            anchors.add(f"{name}-{seen[name]}" if seen[name] else name)
            seen[name] += 1
    return anchors


def link_problem(rel, target):
    path, _, anchor = target.partition("#")
    dest = (ROOT / rel).parent / path if path else ROOT / rel
    if not dest.exists():
        return "broken link"
    if not anchor or dest.suffix not in MARKDOWN_SUFFIXES:
        return None
    return None if unquote(anchor) in anchors_of(dest.read_text(encoding="utf-8")) else "no such heading"


def links_of(text):
    lines = [""] * len(text.splitlines())
    for number, line in prose_lines(text):
        lines[number - 1] = CODE_SPAN.sub(lambda span: "" if "](" in span.group() else span.group(), line)
    prose = "\n".join(lines)
    for m in LINK.finditer(prose):
        yield prose.count("\n", 0, m.start(1)) + 1, m.group(1)


def check_links(rel, text, errors):
    for number, target in links_of(text):
        if target.startswith(("http://", "https://", "mailto:")):
            continue
        problem = link_problem(rel, target)
        if problem:
            errors.append(f"{rel}:{number}: {problem} -> {target}")


def code_files():
    command = ["git", "ls-files", "--cached", "--others", "--exclude-standard"]
    res = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True)
    return [ROOT / f for f in res.stdout.splitlines() if f.endswith(CODE_SUFFIXES) and (ROOT / f).is_file()]


def names_in(files):
    names = set()
    for path in files:
        names.update(re.findall(r"[A-Za-z_]\w*", path.read_text(encoding="utf-8", errors="ignore")))
        names.add(path.stem)
    return names


def cited_test_names(line):
    for span in BACKTICKED.findall(line):
        for name in TEST_NAME.findall(span):
            if not name.startswith(ESP_IDF_PREFIXES):
                yield name


def check_test_names(rel, text, known, errors):
    for number, line in prose_lines(text):
        for name in cited_test_names(line):
            if name not in known:
                errors.append(f"{rel}:{number}: no such test or name in the code -> {name}")


def read_caps():
    caps = {}
    if CAPS_FILE.exists():
        for line in CAPS_FILE.read_text().splitlines():
            parts = line.split(None, 2)
            if len(parts) >= 3 and not line.startswith("#"):
                caps[parts[0]] = int(parts[1])
    return caps


def check_size(rel, text, caps, errors):
    size_kb = len(text.encode("utf-8")) / 1024
    cap = caps.get(rel, DEFAULT_CAP_KB)
    if size_kb > cap:
        errors.append(f"{rel}: {size_kb:.1f} KB exceeds the {cap} KB cap")


def date_allowed(rel, line):
    if rel == KNOWN_ISSUES and OPENING_DATE.match(line) and len(ISO_DATE.findall(line)) == 1:
        return True
    if "/decisions/" in rel and line.startswith("Date:"):
        return True
    return rel == "tools/hil/STRATEGY.md" and line.startswith("| ISSUE-")


def check_dates(rel, text, errors):
    for number, line in prose_lines(text):
        if ISO_DATE.search(line) and not date_allowed(rel, line):
            errors.append(f"{rel}:{number}: dated text ({ISO_DATE.search(line).group(0)}) — state what is, not when")


def words_of(text):
    out = []
    for number, line in prose_lines(text):
        cleaned = re.sub(r"\]\([^)]*\)", "]", line)
        for word in re.findall(r"[\w§.%-]+", cleaned.lower()):
            out.append((word, number))
    return out


def check_duplicates(texts, errors):
    seen = {}
    hits = defaultdict(set)
    for rel, text in texts.items():
        if rel.startswith(SHINGLE_EXCLUDED):
            continue
        words = words_of(text)
        last_end = {}
        for i in range(len(words) - SHINGLE_WORDS + 1):
            key = " ".join(w for w, _ in words[i:i + SHINGLE_WORDS])
            origin = seen.get(key)
            if origin is None:
                seen[key] = (rel, i, words[i][1])
                continue
            other, j, line = origin
            if other == rel and i - j < SHINGLE_WORDS:
                continue
            pair = (other, line, rel)
            if last_end.get(pair, -1) >= i:
                continue
            hits[(other, rel)].add((line, words[i][1]))
            last_end[pair] = i + SHINGLE_WORDS
    for (a, b), spots in sorted(hits.items()):
        first = sorted(spots)[0]
        errors.append(f"{b}:{first[1]}: repeats {a}:{first[0]} ({len(spots)} passage(s) of ≥{SHINGLE_WORDS} words)")


def main():
    errors = []
    caps = read_caps()
    files = tracked_markdown() + untracked_markdown()
    texts = {rel: (ROOT / rel).read_text(encoding="utf-8") for rel in files}
    known = names_in(code_files())
    for rel, text in texts.items():
        check_links(rel, text, errors)
        check_test_names(rel, text, known, errors)
        check_size(rel, text, caps, errors)
        check_dates(rel, text, errors)
    check_duplicates(texts, errors)
    stale_caps = [p for p in caps if p not in texts]
    for p in stale_caps:
        errors.append(f"scripts/doc_size_caps.txt: {p} no longer exists — remove the line")
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        print(f"verify_docs: {len(errors)} problem(s) in {len(texts)} documents", file=sys.stderr)
        return 1
    print(f"verify_docs: OK ({len(texts)} documents: links and anchors resolve, long names are spelled in the code, sizes within caps, no dated text, no repeats)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

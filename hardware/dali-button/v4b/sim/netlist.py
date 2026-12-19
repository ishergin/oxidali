import re


def swap(text, old, new, count=1):
    found = text.count(old)
    if found != count:
        raise ValueError(f"{found} matches of {old!r}, expected {count}")
    return text.replace(old, new)


def resub(pattern, new, text, count=1, flags=re.M):
    result, found = re.subn(pattern, new, text, flags=flags)
    if found != count:
        raise ValueError(f"{found} matches of {pattern!r}, expected {count}")
    return result


RELTOL_STEPS = ("1m", "0.9m", "0.8m", "1.2m", "0.7m", "1.5m")


def tolerance_variants(text):
    for reltol in RELTOL_STEPS:
        yield reltol, text.replace("reltol=1m", f"reltol={reltol}")

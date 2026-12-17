"""Executable product examples, independent of the embedded implementation."""

from dataclasses import dataclass
from itertools import product

EVENT, LOCAL = "event", "local"


def owner(profile, lease_valid, bus_ok):
    if not bus_ok:
        return "inhibit"
    if profile == "events" or (profile == "failsafe" and lease_valid):
        return EVENT
    return LOCAL


@dataclass(frozen=True)
class Reading:
    level: int | None
    age_ms: int = 0
    moving: bool = False


def toggle(members, cache, unchanged=True, membership_valid=True, max_age_ms=500):
    if not (members and membership_valid and unchanged):
        return "defer"
    levels = []
    for address in members:
        value = cache.get(address)
        if (
            value is None
            or value.level is None
            or value.moving
            or not 0 <= value.age_ms <= max_age_ms
            or not 0 <= value.level <= 254
        ):
            return "defer"
        levels.append(value.level)
    return "off" if any(levels) else "on"


def scenarios():
    count = 0
    for mode, valid, powered in product(
        ("events", "local", "failsafe"), (True, False), (True, False)
    ):
        expected = {
            "events": EVENT,
            "local": LOCAL,
            "failsafe": (EVENT if valid else LOCAL),
        }[mode]
        assert owner(mode, valid, powered) == (expected if powered else "inhibit")
        count += 1
    # A loss of lease after press must not turn the same release into a command.
    latched = owner("failsafe", True, True)
    next_owner = owner("failsafe", False, True)
    assert latched == EVENT and next_owner == LOCAL
    values = (0, 1, 128, 254, 255, None)
    for pair in product(values, repeat=2):
        readings = {n: Reading(v) for n, v in zip((3, 8), pair)}
        expected = (
            "defer" if set(pair) & {None, 255} else ("on" if pair == (0, 0) else "off")
        )
        assert toggle([3, 8], readings) == expected
        assert toggle([3, 8], readings, unchanged=False) == "defer"
        assert toggle([3, 8], readings, membership_valid=False) == "defer"
        count += 3
    for invalid in (Reading(0, 501), Reading(1, 0, True), Reading(None), Reading(-1)):
        assert toggle([3, 8], {3: Reading(0), 8: invalid}) == "defer"
        count += 1
    assert toggle([3, 8], {3: Reading(122)}) == "defer"
    assert toggle([], {}) == "defer"
    print(count + 3, "reference checks passed. No DALI frames or firmware executed.")


if __name__ == "__main__":
    scenarios()

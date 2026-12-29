import pytest

from hil.foreign import frame_hex
from hil.validity import counter_moved
from hil.wait import wait_until

pytestmark = [pytest.mark.foreign, pytest.mark.light]

LEVEL_A, LEVEL_B = 180, 220
COMMAND_SELECTOR = 0x01


def _dapc_on_wire(short, level):
    return frame_hex({"bytes": [short << 1, level]})


@pytest.mark.hil_id("HIL-FAN-01")
@pytest.mark.virtual_gear
def test_foreign_dapc_projects_with_sniffer_source(api, foreign,
                                                   fanout_supported, drivable,
                                                   sniffer, wait_state,
                                                   state_snapshot,
                                                   test_artifacts):
    short = drivable.first()
    with sniffer.window() as win:
        foreign.dapc(short, LEVEL_A)
        win.expect_monitor(_dapc_on_wire(short, LEVEL_A), direction="tx", ours=True)
    last = wait_state(short, lambda s: s.get("level") == LEVEL_A)
    test_artifacts.attach_json("state", last)
    assert last.get("level") == LEVEL_A, last
    assert last.get("value_source") == "sniffer", last
    assert last.get("last_dapc_source") == "sniffer", last
    api.off(short)


@pytest.mark.hil_id("HIL-FAN-02")
@pytest.mark.virtual_gear
def test_own_then_foreign_source_flip(api, foreign, fanout_supported, drivable,
                                      wait_state, state_snapshot,
                                      test_artifacts):
    short = drivable.first()
    api.ts(short, {"power": "on", "level": 100})
    own = wait_state(short, lambda s: s.get("level") == 100)
    test_artifacts.attach_json("own", own)
    assert own.get("value_source") == "api", own
    assert own.get("last_dapc_source") is None, own

    foreign.dapc(short, LEVEL_B)
    theirs = wait_state(short, lambda s: s.get("level") == LEVEL_B)
    test_artifacts.attach_json("foreign", theirs)
    assert theirs.get("value_source") == "sniffer", theirs
    assert theirs.get("last_dapc_source") == "sniffer", theirs
    api.off(short)


@pytest.mark.hil_id("HIL-FAN-05")
@pytest.mark.virtual_gear
def test_own_group_ts_attributes_group_source(api, fanout_supported, drivable,
                                              vl_bindings, free_group,
                                              group_matrix_guard, ops_quiesce,
                                              wait_state, state_snapshot,
                                              test_artifacts, op_check):
    short = drivable.first()
    lid = drivable.vl(short)
    api.groups.join([lid], free_group, check=op_check)

    api.group_ts(free_group, {"power": "on", "level": 200})
    last = wait_state(short, lambda s: s.get("level") == 200)
    test_artifacts.attach_json("member_state", last)
    assert last.get("level") == 200, last
    assert last.get("value_source") == "api", last
    assert last.get("last_dapc_source") == "group", last
    api.off(short)


@pytest.mark.hil_id("HIL-FAN-03")
@pytest.mark.virtual_gear
def test_foreign_group_dapc_fans_out(api, foreign, fanout_supported, drivable,
                                     vl_bindings, free_group,
                                     group_matrix_guard, ops_quiesce,
                                     wait_state, state_snapshot,
                                     test_artifacts, op_check):
    member_short, other_short = drivable.two("a group fan-out")
    member_lid = drivable.vl(member_short)

    api.groups.join([member_lid], free_group, check=op_check)
    api.ts(other_short, {"power": "on", "level": 55})
    assert wait_state(other_short,
                      lambda s: s.get("level") == 55).get("level") == 55

    foreign.group_dapc(free_group, 200)
    member = wait_state(member_short, lambda s: s.get("level") == 200)
    test_artifacts.attach_json("member", member)
    assert member.get("level") == 200, member
    assert member.get("value_source") == "sniffer", member
    assert member.get("last_dapc_source") == "group", member
    untouched = api.state(other_short).get("state") or {}
    assert untouched.get("level") == 55, untouched
    api.off(member_short)
    api.off(other_short)


@pytest.mark.hil_id("HIL-FAN-04")
@pytest.mark.virtual_gear
def test_foreign_cct_write_projects_color(api, foreign, fanout_supported, drivable,
                                          capabilities, needs_capability,
                                          wait_state, state_snapshot,
                                          test_artifacts):
    short = drivable.kind_first("cct") or capabilities.any_lamp_with("cct")
    if short is None:
        pytest.skip("no cct-capable gear in %s" % drivable.where)
    api.ts(short, {"power": "on", "level": 120})
    before = wait_state(short, lambda s: s.get("level") == 120)

    foreign.set_cct(short, 2700)
    after = wait_state(
        short,
        lambda s: s.get("color_temperature_kelvin") not in
        (None, before.get("color_temperature_kelvin")),
        timeout_s=6.0)
    test_artifacts.attach_json("cct", {"before": before, "after": after})
    kelvin = after.get("color_temperature_kelvin")
    assert kelvin is not None and abs(kelvin - 2700) <= 40, after
    assert after.get("value_source") == "sniffer", after
    assert after.get("last_dapc_source") == before.get("last_dapc_source"), \
        after
    api.off(short)


@pytest.mark.hil_id("HIL-FAN-06")
@pytest.mark.virtual_gear
def test_foreign_scene_recall_projects(api, foreign, fanout_supported,
                                       scenes_supported, vl_bindings, drivable,
                                       scene_matrix_guard, ops_quiesce,
                                       wait_state, state_snapshot,
                                       test_artifacts, op_check):
    scene_id = 12
    scene_matrix_guard(scene_id)
    short = drivable.first()
    lid = drivable.vl(short)
    api.scenes.matrix_patch(scene_id, [
        {"virtual_lamp_id": lid,
         "desired": {"included": True, "power": "on", "level": 150}}])
    res = api.scenes.apply(scene_id)
    if "operation_id" in res:
        op_check(api.wait_op(res, timeout_s=60))

    foreign.goto_scene(scene_id, addr_byte=(short << 1) | COMMAND_SELECTOR)
    last = wait_state(short, lambda s: s.get("level") == 150)
    test_artifacts.attach_json("state", last)
    assert last.get("level") == 150, last
    assert last.get("last_dapc_source") == "scene", last
    assert last.get("value_source") == "sniffer", last
    api.off(short)


@pytest.mark.hil_id("HIL-FAN-07")
@pytest.mark.virtual_gear
def test_foreign_dapc_keeps_runtime_status(api, foreign, fanout_supported,
                                           drivable, sniffer, wait_state,
                                           state_snapshot, test_artifacts):
    short = drivable.first()
    api.ts(short, {"power": "on", "level": 100})
    wait_state(short, lambda s: s.get("level") == 100)
    api.attr_read_checked(short, groups="runtime_status")
    before = wait_state(short, lambda s: s.get("status") is not None)
    test_artifacts.attach_json("before", before)
    assert before.get("status") is not None, \
        "the read must have committed a status for this test to mean anything"
    raw = before["status"].get("raw")

    with sniffer.window() as win:
        foreign.dapc(short, LEVEL_A)
        win.expect_monitor(_dapc_on_wire(short, LEVEL_A), direction="tx", ours=True)
    after = wait_state(short, lambda s: s.get("level") == LEVEL_A)
    test_artifacts.attach_json("after", after)
    assert after.get("level") == LEVEL_A, after
    assert after.get("value_source") == "sniffer", after
    assert after.get("status") is not None, \
        "a DAPC frame observes no status and must not clear one: %r" % (after,)
    assert after["status"].get("raw") == raw, after
    api.off(short)


STEP_UP, UP = 0x03, 0x01
STEP_FROM = 150
PROJECTED = "foreign_verbs_projected_total"
UNPROJECTED = "foreign_dimming_unprojected_total"
COUNTER_WAIT_S = 10.0
FADE_SETTLE_S = 15.0


def _dali_counters(api):
    return api.stats()["dali"]


@pytest.mark.hil_id("HIL-FAN-08")
@pytest.mark.virtual_gear
def test_a_foreign_step_up_moves_the_level_and_up_makes_it_unknown(api, foreign,
                                                                   fanout_supported,
                                                                   drivable, wait_state,
                                                                   state_snapshot,
                                                                   test_artifacts):
    short = drivable.first()
    api.attr_read_checked(short, groups="common_102")
    api.ts(short, {"power": "on", "level": STEP_FROM})
    lit = wait_state(short, lambda s: s.get("level") == STEP_FROM)
    assert lit.get("level") == STEP_FROM, lit
    assert wait_until(lambda: api.actual_level(short) == STEP_FROM, FADE_SETTLE_S,
                      interval_s=0.5), (
        "SA%d's gear never reached level %d, so a STEP UP would step from elsewhere"
        % (short, STEP_FROM))

    before = _dali_counters(api)
    foreign.cmd(short, STEP_UP)
    stepped = wait_state(short, lambda s: s.get("level") == STEP_FROM + 1,
                         timeout_s=COUNTER_WAIT_S)
    gear = api.actual_level(short)
    middle = _dali_counters(api)
    foreign.cmd(short, UP)
    wait_until(lambda: counter_moved(middle, _dali_counters(api), UNPROJECTED) >= 1,
               COUNTER_WAIT_S, interval_s=0.5)
    after = _dali_counters(api)
    held = api.state(short).get("state") or {}
    test_artifacts.attach_json("step", {
        "lit": lit, "stepped": stepped, "gear": gear, "held": held,
        "projected": counter_moved(before, middle, PROJECTED),
        "unprojected_by_step": counter_moved(before, middle, UNPROJECTED),
        "projected_by_up": counter_moved(middle, after, PROJECTED),
        "unprojected_by_up": counter_moved(middle, after, UNPROJECTED)})

    assert stepped.get("level") == STEP_FROM + 1, (
        "a foreign STEP UP did not move the registry one step: %r" % (stepped,))
    assert stepped.get("value_source") == "sniffer", stepped
    assert gear == STEP_FROM + 1, (
        "the gear answers %r after the STEP UP, so the registry's %d is not what it holds"
        % (gear, STEP_FROM + 1))
    assert counter_moved(before, middle, PROJECTED) == 1, (before, middle)
    assert counter_moved(before, middle, UNPROJECTED) == 0, (before, middle)
    assert counter_moved(middle, after, UNPROJECTED) == 1, (
        "a foreign UP was not counted as dimming the registry cannot follow: %r"
        % ((middle, after),))
    assert counter_moved(middle, after, PROJECTED) == 1, (middle, after)
    assert held.get("power") == "on" and held.get("level") is None, (
        "UP fades at the gear's own rate for 200 ms, which the registry cannot "
        "compute; it must keep the gear lit at an unknown level: %r" % (held,))
    api.off(short)

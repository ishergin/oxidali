@stage-R20
Feature: Rooms — a rule asks for a room

  A rule names a room by its name or by its number, and the room takes its
  brightness from its table, in one step: the pauses belong to a key. The room is
  looked for when the command runs, so a rule that names a deleted room stays in
  the document.

  @id:ROOM-090
  Scenario: A rule lights a room and puts it out in one step
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
    When I PUT JSON {"base_revision":0,"source":"rule \"come\" cooldown 0ms {\n  when http trigger\n  do room(\"Hall\").on()\n}\nrule \"leave\" cooldown 0ms {\n  when http trigger\n  do room(1).off()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/leave/run"
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"

  @id:ROOM-091
  Scenario: A rule that names a deleted room does the rest of its work, and the other rules go on
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"base_revision":0,"source":"rule \"come\" cooldown 0ms {\n  when http trigger\n  do room(\"Hall\").on()\n     lamp(2).level(50)\n}\nrule \"other\" cooldown 0ms {\n  when http trigger\n  do lamp(2).level(60)\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I delete room 1
    Then the response status should be 200
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the DALI mock transport forward trace should eventually be exactly "0232"
    And the rule "come" should have the last outcome "partial"
    When I POST JSON {} to "/api/v1/rules/other/run"
    Then the DALI mock transport forward trace should eventually be exactly "0232, 023C"

  @id:ROOM-092
  Scenario: A rule that runs when the controller starts finds the room already there
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"base_revision":0,"source":"rule \"hello\" cooldown 0ms {\n  when controller starts\n  do room(\"Hall\").on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When key 1 leads room 1: toggle
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I restart the host stack
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    And the rule "hello" should have the last outcome "ok"

@stage-R20
Feature: Night — a rule hears it, asks for it and turns it

  A rule hears the night begin and end in the whole house or in one room, and
  judges by it. Without a room it is the whole house: the night is on once every
  room has it. Lamp 1 answers at short address 0 and lamp 2 at 1, so 0003 is
  lamp 1 lit at 3.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | -     |
    And it is 23:30 on a Wednesday

  @id:NIGHT-044
  Scenario: A rule lights the hall when the night begins, and another puts it out when the night ends
    When I PUT JSON {"base_revision":0,"source":"rule \"lantern\" cooldown 0ms {\n  when night starts\n  if night is on\n  do room(\"Hall\").on()\n}\nrule \"never\" cooldown 0ms {\n  when night starts\n  if night is off\n  do lamp(3).on(level=50)\n}\nrule \"morning\" cooldown 0ms {\n  when night ends\n  if night is off\n  do room(\"Hall\").off()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I begin the night in the house
    Then the DALI mock transport forward trace should eventually be exactly "0003"
    And the rule "lantern" should have the last outcome "ok"
    When I end the night in the house
    Then the DALI mock transport forward trace should eventually be exactly "0003, 0000, 0200"

  @id:NIGHT-045
  Scenario: A rule about one room hears its night alone, and a rule about the house waits for the last room
    Given room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    When I PUT JSON {"base_revision":0,"source":"rule \"bedroom\" cooldown 0ms {\n  when night starts in room(\"Bedroom\")\n  if night is on in room(2) and night is off\n  do room(\"Bedroom\").on()\n}\nrule \"house\" cooldown 0ms {\n  when night starts\n  do room(1).on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I begin the night in room 2
    Then the DALI mock transport forward trace should eventually be exactly "0402"
    When I begin the night in room 1
    Then the DALI mock transport forward trace should eventually be exactly "0402, 0003"

  @id:NIGHT-046
  Scenario: A rule begins and ends the night of a room or of the house, and a room that is gone refuses its own command alone
    Given room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    When I PUT JSON {"base_revision":0,"source":"rule \"nap\" cooldown 0ms {\n  when http trigger\n  do night.start(room(\"Attic\"))\n     night.start(room(\"Bedroom\"))\n}\nrule \"sleep\" cooldown 0ms {\n  when http trigger\n  do night.start()\n}\nrule \"wake\" cooldown 0ms {\n  when http trigger\n  do night.end()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/nap/run"
    Then it should be night in room 2
    And the night of room 2 should say {"begun":{"at":"23:30","by":"rule"}}
    And the rule "nap" should have the last outcome "partial"
    When I POST JSON {} to "/api/v1/rules/sleep/run"
    Then it should be night everywhere
    When I POST JSON {} to "/api/v1/rules/wake/run"
    Then it should be night nowhere
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-047
  Scenario: A controller switched on in the middle of the night finds it, and no rule takes that for its beginning
    Given the night has begun in the house
    When I PUT JSON {"base_revision":0,"source":"rule \"lantern\" cooldown 0ms {\n  when night starts\n  do room(\"Hall\").on()\n}\nrule \"asked\" cooldown 0ms {\n  when http trigger\n  if night is on\n  do lamp(3).on(level=50)\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When it gets 02:00
    And I restart the host stack
    Then it should be night everywhere
    When I POST JSON {} to "/api/v1/rules/asked/run"
    Then the DALI mock transport forward trace should eventually be exactly "0432"

  @id:NIGHT-048
  Scenario: Two rules that begin and end the night against each other stop at the chain depth
    When I PUT JSON {"base_revision":0,"source":"rule \"to sleep\" cooldown 0ms {\n  when night ends\n  do night.start()\n}\nrule \"to wake\" cooldown 0ms {\n  when night starts\n  do night.end()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I begin the night in the house
    Then the stats pointer "/rules/chain_depth_exceeded" eventually reads 1
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-049
  Scenario: A room deleted or made at night neither begins nor ends the night for a rule
    Given room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    When I PUT JSON {"base_revision":0,"source":"rule \"house\" cooldown 0ms {\n  when night starts\n  do lamp(3).on(level=50)\n}\nrule \"morning\" cooldown 0ms {\n  when night ends\n  do lamp(3).on(level=60)\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I begin the night in room 1
    And I delete room 2
    Then it should be night everywhere
    Given room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    Then it should be night in room 1
    When I begin the night in the house
    Then the DALI mock transport forward trace should eventually be exactly "0432"

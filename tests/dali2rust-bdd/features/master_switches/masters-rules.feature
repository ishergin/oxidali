@stage-R20
Feature: Master switches — a rule turns one

  A rule names a master switch by its name or by its number and says one of the
  three words of a key. The list goes on in its order with its pauses, and the
  rule does not wait for it. The switch is looked for when the command runs, so
  a rule that names a deleted one stays in the document.

  Background:
    Given lamps 1 to 3 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And master 1 "Whole house" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |

  @id:MASTER-092
  Scenario: A rule puts the list out in its order by its name and lights it by its number
    Given another master has set lamps 1, 2 to level 200
    When I PUT JSON {"base_revision":0,"source":"rule \"leave\" cooldown 0ms {\n  when http trigger\n  do master(\"Whole house\").off()\n     lamp(3).level(50)\n}\nrule \"come\" cooldown 0ms {\n  when http trigger\n  do master(1).on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/leave/run"
    Then the lamps should end on "0000, 0432"
    When 30 s pass
    Then the lamps should end on "0000, 0200, 0432"
    Given the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the lamps should be told "0250" and nothing more
    When 30 s pass
    Then the lamps should be told "0250, 0064" and nothing more

  @id:MASTER-093
  Scenario: A rule that turns the list twice turns it back on the way
    Given another master has set lamps 1, 2 to level 200
    When I PUT JSON {"base_revision":0,"source":"rule \"turn\" cooldown 0ms {\n  when http trigger\n  do master(1).toggle()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/turn/run"
    Then the lamps should be told "0000" and nothing more
    When I POST JSON {} to "/api/v1/rules/turn/run"
    Then the lamps should be told "0000, 00C8" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 00C8" and nothing more

  @id:MASTER-094
  Scenario: A rule that names a deleted master switch does the rest of its work
    Given another master has set lamps 1, 2, 3 to level 0
    When I PUT JSON {"base_revision":0,"source":"rule \"come\" cooldown 0ms {\n  when http trigger\n  do master(\"Whole house\").on()\n     lamp(3).level(50)\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I delete master 1
    Then the response status should be 200
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the lamps should be told "0432" and nothing more
    And the rule "come" should have the last outcome "partial"

  @id:MASTER-095
  Scenario Outline: A word a master switch does not have is refused with its place
    When I PUT JSON {"base_revision":0,"source":"rule \"r\" {\n  when http trigger\n  do <verb>\n}\n"} to "/api/v1/rules"
    Then the response status should be 400
    And the JSON pointer "/line" should be 3
    And the response body should contain "unknown master action"

    Examples:
      | verb                   |
      | master(1).dim_up()     |
      | master(1).good_night() |

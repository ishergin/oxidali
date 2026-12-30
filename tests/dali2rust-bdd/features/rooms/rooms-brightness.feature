@stage-R20
Feature: Rooms — a lamp switched on without a level

  Whoever switches a dark lamp on without naming a level gets the usual
  brightness its room keeps for it. A named level is the one that is set, a lit
  lamp keeps the brightness it has, and a lamp of no room goes back to its last
  level: 010A is lamp 1 told to do that.

  @id:ROOM-080
  Scenario: A dark lamp switched on without a level takes the brightness of its room
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 100
    Given the DALI mock transport trace is cleared
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/virtual-lamps/2/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "030A"

  @id:ROOM-081
  Scenario: A lit lamp told to be on keeps the brightness it has
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 10
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "010A"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 10

  @id:ROOM-082
  Scenario: Home Assistant that names no brightness gets the brightness of the room, and one it names is set
    Given lamps 1 to 1 and a panel are on the line
    And the Home Assistant bridge is enabled with controller id "ctl1"
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When Home Assistant publishes {"state":"ON"} on "dali/ctl1/a0/vl/1/set"
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given another master has set lamp 1 to level 0
    When Home Assistant publishes {"state":"ON","brightness":200} on "dali/ctl1/a0/vl/1/set"
    Then the DALI mock transport forward trace should eventually be exactly "00C8"

  @id:ROOM-083
  Scenario: A group whose lamps take different brightness is lit lamp by lamp, and the rest of it goes back to its last level
    Given lamps 1 to 3 and a panel are on the line
    And lamps 1 to 3 are in group 3
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/groups/3/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 870A"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 100
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 80

  @id:ROOM-084
  Scenario: A group whose lamps all take one brightness is lit by one command
    Given lamps 1 to 2 and a panel are on the line
    And lamps 1 to 2 are in group 3
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/groups/3/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "8664"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 100

  @id:ROOM-085
  Scenario: An ordinary key and a rule that name no brightness get it from the room, and one that names it keeps it
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":null}} to key 0 of button 5 for a short_press
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":30}} to key 1 of button 5 for a short_press
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given another master has set lamp 1 to level 0
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "001E"
    Given another master has set lamp 1 to level 0
    When I PUT JSON {"base_revision":0,"source":"rule \"light\" cooldown 0ms {\n  when http trigger\n  do lamp(1).on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/light/run"
    Then the DALI mock transport forward trace should eventually be exactly "0064"

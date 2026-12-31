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
  Scenario: A group whose lamps take different brightness is lit lamp by lamp, the lamps of no room at their last level
    Given lamps 1 to 3 and a panel are on the line
    And lamps 1 to 3 are in group 3
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/groups/3/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 050A"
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

  @id:ROOM-086
  Scenario: A group with a lit lamp in it keeps that lamp as it is and gives the dark ones their brightness
    Given lamps 1 to 3 and a panel are on the line
    And lamps 1 to 3 are in group 3
    And another master has set lamps 1, 3 to level 0
    And another master has set lamp 2 to level 10
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/groups/3/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064, 030A, 0464"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 10
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should eventually be 100

  @id:ROOM-087
  Scenario: The whole line switched on by a rule lights every lamp as its table says
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I PUT JSON {"base_revision":0,"source":"rule \"light\" cooldown 0ms {\n  when http trigger\n  do broadcast.on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/light/run"
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 050A"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 80

  @id:ROOM-088
  Scenario: A physical device switched on without a level takes the brightness of the lamp it is bound to
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064"

  @id:ROOM-089
  Scenario: A lamp whose light nobody knows counts as dark and takes the brightness of its room
    Given lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the DALI mock transport trace is cleared
    When I send a GET request to "/api/v1/adapters/0/virtual-lamps/1"
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be null
    When I PUT JSON {"power":"on"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "0064"

  @id:ROOM-093
  Scenario: Two rules that switch a line of unequal lamps against each other stop at the chain depth
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I PUT JSON {"base_revision":0,"source":"rule \"dark\" cooldown 0ms {\n  when lamp(1) turns on\n  do broadcast.off()\n}\nrule \"light\" cooldown 0ms {\n  when lamp(1) turns off\n  do broadcast.on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When another master sets the whole line to level 200
    Then the DALI mock transport forward trace should eventually be exactly "FE00, 0064, 0250, FE00, 0064, 0250, FE00"
    And the stats pointer "/rules/chain_depth_exceeded" eventually reads 1

  @id:ROOM-095
  Scenario: A group switched on with a colour takes the colour once and the brightness lamp by lamp
    Given lamps 1 to 3 and a panel are on the line
    And lamps 1 to 3 are in group 3
    And another master has set lamps 1, 3 to level 0
    And another master has set lamp 2 to level 10
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    When I PUT JSON {"power":"on","color_mode":"cct","color_temperature_kelvin":4000} to "/api/v1/adapters/0/groups/3/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "A3FA, C300, C108, 87E7, 0064, C108, 03E2, 030A, 0464"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should eventually be 100

  @id:ROOM-094
  Scenario: A group switched on here takes this node's brightness, and the neighbours are told no level
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And lamps 1 to 1 and a panel are on the line
    And lamps 1 to 1 are in group 7
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the cluster hub sets aside what this controller has sent so far
    And I PUT JSON {"power":"on"} to "/api/v1/adapters/0/groups/7/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "8E64"
    And the cluster hub should carry from this controller the command {"channel":[16,1,5],"power":"on","executed_on_wire":0} twice with one sequence number

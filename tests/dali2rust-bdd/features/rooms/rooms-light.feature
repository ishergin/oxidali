@stage-R20
Feature: Rooms — a key that leads the light of a room

  A press lights the rows of the table one after another with the pauses the
  room keeps, and the next one puts them out. Lamp 1 answers at short address 0
  and lamp 2 at 1, so 0064 is lamp 1 lit at 100 and 0200 is lamp 2 put out.

  @id:ROOM-030
  Scenario: A press lights the lamps from top to bottom and the next one puts them out from bottom to top
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0400"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0400, 0200"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0400, 0200, 0000"

  @id:ROOM-031
  Scenario: A room that goes out in the same order starts with the lamp it lit first
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When I change room 1 to {"off_order":"same","pause_ms":30000}
    And key 1 leads room 1: toggle
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0000"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0000, 0200"

  @id:ROOM-032
  Scenario: Without a pause the lamps light and go out in a row
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0400, 0200, 0000"

  @id:ROOM-033
  Scenario: The pause of a row stands in for the pause of the room between it and the next one, both ways
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 0     |
      | lamp 2 | 80    | 3     | -     |
      | lamp 3 | 60    | 3     | -     |
    When I change room 1 to {"pause_ms":30000}
    And key 1 leads room 1: toggle
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0400"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0400, 0200, 0000"

  @id:ROOM-034
  Scenario: A room with one lamp lit by another master goes out
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamp 1 to level 0
    And another master has set lamp 2 to level 200
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200"

  @id:ROOM-035
  Scenario: A press on the way turns the room back
    Given lamps 1 to 5 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4, 5 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
      | lamp 4 | 60    | 3     | 30000 |
      | lamp 5 | 60    | 3     | 30000 |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"

  @id:ROOM-036
  Scenario: A key that only lights gives a dimmed room the brightness of its table back
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 2 leads room 1: on
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When another master sets lamps 1, 2 to level 10
    And key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"

  @id:ROOM-037
  Scenario: A key that only puts out goes on the same way when it is pressed again, and speaks to a dark room too
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
    And key 3 leads room 1: off
    When key 3 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200"
    When key 3 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"
    Given the DALI mock transport trace is cleared
    When key 3 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"

  @id:ROOM-038
  Scenario: A held key lights a dark room, then changes what is lit, and the next hold goes the other way
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 3     |
    And key 4 leads room 1: dim
    When key 4 is held down
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When key 4 is held on
    Then the lamps should be told "0101, 0301" and nothing more
    When key 4 is let go
    And another master sets lamp 1 to level 0
    And key 4 is held down
    Then the lamps should be told "0302" and nothing more

  @id:ROOM-039
  Scenario: A key held while the room is still lighting lights the rest at once
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 1 leads room 1: toggle
    And key 4 leads room 1: dim
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When key 4 is held down
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 043C"
    Given the DALI mock transport trace is cleared
    When key 4 is held on
    Then the lamps should be told "0101, 0301, 0501" and nothing more

  @id:ROOM-040
  Scenario: A key held while the room is going out stops it and changes what is still lit
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 1 leads room 1: toggle
    And key 4 leads room 1: dim
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0400"
    Given the DALI mock transport trace is cleared
    When key 4 is held down
    Then the lamps should be told "0101, 0301" and nothing more
    When 30 s pass
    Then the lamps should end on "0101, 0301"

  @id:ROOM-041
  Scenario: Five quick presses leave the room lit
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
      | lamp 3 | 60    | 3     |
    And key 1 leads room 1: toggle
    When key 1 is pressed 5 times in a row
    Then the lamps should end on "0064, 0250, 043C"

  @id:ROOM-042
  Scenario: A lamp the line does not carry a command to does not hold up the others
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given the line does not carry the next frame, lamp 2 lit at 80
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 043C"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should eventually be 60
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 0

  @id:ROOM-043
  Scenario: A command another master runs into is sent again whole
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And another master runs into the next 3 frames, lamp 1 lit at 100
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0064, 0064, 0064"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 100

  @id:ROOM-044
  Scenario: A lamp of a group with a row of its own waits for its turn
    Given lamps 1 to 3 and a panel are on the line
    And adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    And adapter 0 desired membership includes virtual lamp 3 in group 3
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light   | usual | night | pause |
      | group 3 | 100   | 3     | 30000 |
      | lamp 2  | 80    | 3     | -     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0464"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0464, 0250"

  @id:ROOM-045
  Scenario: A lamp the room does not light is passed over with its pause, and goes out when it is lit
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 0     |
      | lamp 2 | -     | 3     | 30000 |
      | lamp 3 | 60    | 3     | -     |
    And key 1 leads room 1: toggle
    And key 2 leads room 1: on
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 043C"
    When another master sets lamp 2 to level 50
    And another master sets lamp 3 to level 0
    And key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0064, 043C"

  @id:ROOM-046
  Scenario: After a restart the first press lights the room and the second puts it out
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    When key 1 leads room 1: toggle
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I restart the host stack
    Then the JSON pointer "/room/verb" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 0200, 0000"

  @id:ROOM-047
  Scenario: The table saved between two presses is the one that acts
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0000"
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 40    | 3     |
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0000, 0028"

  @id:ROOM-048
  Scenario: The standby of a pair lights no room until it takes the bus over
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And the mock bus answers 24-bit query "FF FE 3D" with "FF"
    And this controller has stood down
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then no lamp should be spoken to for 400 ms
    When the mock bus no longer answers 24-bit query "FF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"

  @id:ROOM-049
  Scenario: While the rooms cannot be read their keys do what the key itself keeps
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | -     |
    When key 1 leads room 1: toggle
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    Given reads of the stored "rooms" slice fail
    When I restart the host stack
    Then the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be "unreadable"
    Given another master has set lamps 1, 2 to level 0
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When I PUT JSON {"room":{"room_id":1,"verb":"on"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 503
    And the JSON pointer "/room/verb" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    Given reads of the stored slices succeed again
    Then the rooms should eventually be "1 Hall"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250, 0200"

  @id:ROOM-050
  Scenario: A row that is a group is told by one frame, and by a frame a lamp until the lamps hold the group
    Given lamps 1 to 4 and a panel are on the line
    And lamps 1 to 2 are in group 3
    And adapter 0 desired membership includes virtual lamp 3 in group 4
    And adapter 0 desired membership includes virtual lamp 4 in group 4
    And another master has set lamps 1, 2, 3, 4 to level 0
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
      | group 4 | 80    | 3     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "8664, 0450, 0650"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0400, 0600, 8600"

  @id:ROOM-051
  Scenario: A room whose only command never reached the lamp is lit by the next press
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And the line does not carry the next frame, lamp 1 lit at 100
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given the DALI mock transport trace is cleared
    Then no lamp should be spoken to for 400 ms
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 100

  @id:ROOM-052
  Scenario: A key that only lights goes on the same way when it is pressed again on the way
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 2 leads room 1: on
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When key 2 is pressed
    Then no lamp but lamp 1 should be spoken to for 400 ms
    When 30 s pass
    Then the lamps should end on "0064, 0250"
    When 30 s pass
    Then the lamps should end on "0064, 0250, 043C"

  @id:ROOM-053
  Scenario: A controller that stands down on the way lights the room no further, and not after it is back
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | -     |
    And key 1 leads room 1: toggle
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    Given this controller has stood down
    And the DALI mock transport trace is cleared
    Then no lamp should be spoken to for 1500 ms
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    And 30 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-056
  Scenario: A room edited while it is lighting stays where it is, and the next press lights it as it is now
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | -     |
    And key 2 leads room 1: on
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064"
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 3 | 60    | 3     |
    Given the DALI mock transport trace is cleared
    When 30 s pass
    Then no lamp should be spoken to for 1500 ms
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 043C"

  @id:ROOM-054
  Scenario: A key held on whose first message was lost changes the room all the same
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 4 leads room 1: dim
    When key 4 is held on
    Then the lamps should be told "0101, 0301" and nothing more

  @id:ROOM-055
  Scenario: A key lights a room of the cluster's channel on every node with one command
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And lamps 1 to 1 and a panel are on the line
    And lamps 1 to 1 are in group 7
    And another master has set lamp 1 to level 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"}]
    Then the JSON pointer "/name" at "/api/v1/cluster/channels/16" should eventually be "Hall"
    When room 1 "Hall" is lit by
      | light      | usual | night |
      | channel 16 | 100   | 3     |
    And key 1 leads room 1: toggle
    And the cluster hub sets aside what this controller has sent so far
    And key 1 is pressed
    Then the cluster hub should carry from this controller the command {"channel":[16,1,5],"level":100,"source":"rules","executed_on_wire":0} twice with one sequence number
    And the DALI mock transport forward trace should eventually be exactly "8E64"
    When key 1 is pressed
    Then the cluster hub should carry from this controller the command {"channel":[16,1,5],"power":"off","source":"rules","executed_on_wire":0} twice with one sequence number
    And the DALI mock transport forward trace should eventually be exactly "8E64, 8E00"

  @id:ROOM-214
  Scenario: A lamp put out from its own page before its turn came stays dark, and the others go on
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
      | lamp 3 | 60    | 3     | 30000 |
    And key 2 leads room 1: on
    When key 2 is pressed
    Then the lamps should be told "0064" and nothing more
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/2/target-state"
    Then the lamps should be told "0064, 0200" and nothing more
    When 60 s pass
    Then the lamps should be told "0064, 0200, 043C" and nothing more

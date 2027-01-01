@stage-R20
Feature: Rooms — a burning light goes on with its schedule

  Once a minute a light that was lit at the number of its schedule takes the new
  one. Any other brightness, the dark or a night of its room ends that until the
  light is lit again. Lamp 1 answers at short address 0, lamp 2 at 1 and lamp 3
  at 2; the schedule says 150 (96), at 18:10 120 (78) and at 18:20 90 (5A).

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 18:05 on a Wednesday
    And lamps 1 to 3 are in group 1
    And room 1 "Hall" is lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 3     |
    And key 1 leads room 1: toggle
    And schedule "evening" leads group 1 by
      | at    | level | kelvin |
      | 18:00 | 150   | -      |
      | 18:10 | 120   | -      |
      | 18:20 | 90    | -      |
    And the DALI mock transport trace is cleared

  @id:ROOM-265
  Scenario: Each new number reaches the burning lamp once
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When it gets 18:10
    Then the lamps should be told "0096, 0250, 0078" and nothing more
    When it gets 18:15
    Then the lamps should be told "0096, 0250, 0078" and nothing more
    When it gets 18:20
    Then the lamps should be told "0096, 0250, 0078, 005A" and nothing more

  @id:ROOM-266
  Scenario: A dark lamp is not lit by a new number
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When key 1 is pressed
    Then the lamps should end on "0000, 0200"
    Given the DALI mock transport trace is cleared
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-267
  Scenario: Of a row of a group only the lamps that burn take the new number
    When I delete room 2
    And room 1 is now lit by
      | light   | usual | night | hcl |
      | group 1 | 100   | 3     | yes |
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "8296" and nothing more
    Given another master has set lamp 2 to level 0
    And the DALI mock transport trace is cleared
    When it gets 18:10
    Then the lamps should end on "0078, 0478"

  @id:ROOM-268
  Scenario: A lamp set by hand stays at it till it is lit again
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    Given another master has set lamp 1 to level 40
    And the DALI mock transport trace is cleared
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then no lamp should be spoken to for 1500 ms
    When key 1 is pressed
    Then the lamps should end on "0000, 0200"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0078, 0250" and nothing more
    When it gets 18:20
    Then the lamps should be told "0078, 0250, 005A" and nothing more

  @id:ROOM-269
  Scenario: The curve that later passes the brightness set by hand does not take the lamp along
    Given key 2 leads room 2: on
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    Given another master has set lamp 1 to level 120
    When key 2 is pressed
    Then the lamps should be told "043C" and nothing more
    Given the DALI mock transport trace is cleared
    When it gets 18:10
    And the scheduler has run 3 more ticks
    And it gets 18:20
    And the scheduler has run 3 more ticks
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-270
  Scenario: A hand on a lamp outside the rooms stands the schedule down for it, and the lamp of the room goes on
    When I delete room 2
    And key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When it gets 18:10
    Then the lamps should end on "0078, 0250, 0478"
    Given another master has set lamp 3 to level 40
    Then HCL schedule "evening" eventually reports group 1 suspended
    Given the DALI mock transport trace is cleared
    When it gets 18:20
    Then the lamps should be told "005A" and nothing more

  @id:ROOM-271
  Scenario: Light that burns into the night keeps its brightness at night and in the morning
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When I begin the night in the house
    And it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more
    When I end the night in the house
    And it gets 18:20
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-272
  Scenario: Half the light is left alone, and the light that comes back is the number of that minute
    Given room 1 listens to motion sensor 6
    And room 1 does by its sensors {"usual":"always","night":"always","half_light_s":60}
    When schedule "evening" goes on by
      | at    | level |
      | 18:00 | 150   |
      | 18:36 | 120   |
      | 18:40 | 90    |
    And sensor 6 sees somebody
    Then the lamps should be told "0096, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When 20 s pass
    And sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "007D, 0237"
    Given the DALI mock transport trace is cleared
    When it gets 18:36
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees somebody
    Then the lamps should be told "0078, 0250" and nothing more
    When it gets 18:40
    Then the lamps should be told "0078, 0250, 005A" and nothing more

  @id:ROOM-273
  Scenario: A master switch that lights what burned brings back the brightness of that hour
    Given master 1 "House" is
      | row    | on        |
      | room 1 | as it was |
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When I turn master 1: off
    Then the lamps should end on "0000, 0200"
    When it gets 18:20
    Given the DALI mock transport trace is cleared
    When I turn master 1: on
    Then the lamps should be told "0096, 0250" and nothing more
    When 120 s pass
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-274
  Scenario: A number the line did not carry is told again the next minute
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    Given the line does not carry the next frame, lamp 1 lit at 120
    When it gets 18:10
    Then the lamps should be told "0096, 0250, 0078" and nothing more
    When 60 s pass
    Then the lamps should be told "0096, 0250, 0078, 0078" and nothing more
    Given the DALI mock transport trace is cleared
    When 60 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-275
  Scenario: After a restart the burning lamp stays as it is till it is lit again
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When I restart the host stack
    Then the rooms should eventually be "1 Hall, 2 Bath"
    Given the DALI mock transport trace is cleared
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-276
  Scenario: A rule holds the brightness where it is and lets it go on
    When I PUT JSON {"base_revision":0,"source":"rule \"hold\" cooldown 0ms {\n  when http trigger\n  do hcl.hold(group(1))\n}\nrule \"resume\" cooldown 0ms {\n  when http trigger\n  do hcl.resume(group(1))\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When I POST JSON {} to "/api/v1/rules/hold/run"
    Then HCL schedule "evening" eventually reports group 1 suspended
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more
    When I POST JSON {} to "/api/v1/rules/resume/run"
    Then HCL schedule "evening" eventually reports itself running
    When 60 s pass
    Then the lamps should be told "0096, 0250, 0078" and nothing more

  @id:ROOM-277
  Scenario Outline: A schedule that is gone leaves the burning lamp as it is
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When schedule "evening" is <gone>
    And it gets 18:10
    And 60 s pass
    Then no lamp should be spoken to for 1500 ms

    Examples:
      | gone         |
      | deleted      |
      | switched off |

  @id:ROOM-278
  Scenario: A changed curve reaches the burning lamp the next minute, however far the number is
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When schedule "evening" goes on by
      | at    | level |
      | 18:00 | 10    |
    Then the lamps should be told "0096, 0250" and nothing more
    When 60 s pass
    Then the lamps should be told "0096, 0250, 000A" and nothing more

  @id:ROOM-279
  Scenario: An edit of the table does not change the light, and a row that got a number goes on with nothing
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When room 1 is now lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | -   |
      | lamp 2 | 80    | 3     | yes |
    And it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more

@stage-R20
Feature: Rooms — a light whose usual brightness is the number of a schedule

  In the usual column a light may go by HCL: it comes on at what its schedule
  says at this minute, whoever asks for the light, and at the number of its own
  row while the schedule says nothing. The night column is always a number.
  Lamp 1 answers at short address 0, lamp 2 at 1 and lamp 3 at 2: 0096 is lamp 1
  lit at 150, 0250 is lamp 2 lit at 80.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 18:05 on a Wednesday
    And lamps 1 to 2 are in group 1
    And room 1 "Hall" is lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | 3     | yes |
      | lamp 2 | 80    | 3     | -   |
    And key 1 leads room 1: toggle
    And the DALI mock transport trace is cleared

  @id:ROOM-250
  Scenario: A press lights the lamp at the number of this minute
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
      | 18:10 | 120   |
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-251
  Scenario: At night the lamp takes the number of the night, and the schedule does not move it
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
      | 18:10 | 120   |
      | 18:20 | 90    |
    And the night has begun in the house
    When key 1 is pressed
    Then the lamps should be told "0003, 0203" and nothing more
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0003, 0203" and nothing more
    When key 1 is pressed
    Then the lamps should end on "0000, 0200"
    When it gets 18:20
    And the scheduler has run 3 more ticks
    Then the lamps should end on "0000, 0200"

  @id:ROOM-252
  Scenario: Switched on without a level the lamp comes on at the number of the schedule and goes on with it
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
      | 18:10 | 120   |
    When I switch on lamp 1 without a level
    Then the lamps should be told "0096" and nothing more
    When it gets 18:10
    Then the lamps should be told "0096, 0078" and nothing more

  @id:ROOM-253
  Scenario: Home Assistant and a rule that name no brightness light it at the same number
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    When Home Assistant publishes {"state":"ON"} on "dali/ctl1/a0/vl/1/set"
    Then the lamps should be told "0096" and nothing more
    When I switch off lamp 1 without a level
    Then the lamps should be told "0096, 0000" and nothing more
    When I PUT JSON {"base_revision":0,"source":"rule \"come\" cooldown 0ms {\n  when http trigger\n  do lamp(1).on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the lamps should be told "0096, 0000, 0096" and nothing more

  @id:ROOM-254
  Scenario: A sensor lights the room at the number of the schedule
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And room 1 listens to motion sensor 6
    When sensor 6 sees somebody
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-255
  Scenario: A rule that asks for the room and a master switch that lights by the table give the same number
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And master 1 "House" is
      | row    |
      | room 1 |
    When I PUT JSON {"base_revision":0,"source":"rule \"come\" cooldown 0ms {\n  when http trigger\n  do room(\"Hall\").on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/come/run"
    Then the lamps should be told "0096, 0250" and nothing more
    When I turn master 1: off
    Then the lamps should end on "0000, 0200"
    Given the DALI mock transport trace is cleared
    When I turn master 1: on
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-256
  Scenario: Of two schedules that lead the lamp the last by name gives the number
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And schedule "dim" leads every lamp by
      | at    | level |
      | 18:00 | 90    |
    Then the lamps should be told "045A" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-257
  Scenario: In a row of a group each lamp comes on at the number of its own schedule
    Given lamp 2 of group 1 is in group 2 too
    And room 1 is now lit by
      | light   | usual | night | hcl |
      | group 1 | 100   | 3     | yes |
    And schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
      | 18:10 | 120   |
    And schedule "shelf" leads group 2 by
      | at    | level |
      | 18:00 | 60    |
    And the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0096, 023C" and nothing more
    When it gets 18:10
    Then the lamps should be told "0096, 023C, 0078" and nothing more

  @id:ROOM-258
  Scenario: At night a room without a brightness for the night is lit by the schedule and stays at it
    Given room 1 is now lit by
      | light  | usual | night | hcl |
      | lamp 1 | 100   | -     | yes |
      | lamp 2 | 80    | -     | -   |
    And schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
      | 18:10 | 120   |
    And the night has begun in the house
    When key 1 is pressed
    Then the lamps should be told "0096, 0250" and nothing more
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should be told "0096, 0250" and nothing more

  @id:ROOM-259
  Scenario: A light that comes on with a neighbour takes the number of its schedule and goes on with it
    Given room 2 "Balcony" is lit by
      | light  | usual | night | hcl | with   |
      | lamp 3 | 60    | 4     | yes | room 1 |
    And lamps 3 to 3 are in group 3
    And schedule "balcony" leads group 3 by
      | at    | level |
      | 18:00 | 200   |
      | 18:10 | 180   |
    And the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should end on "0064, 0250, 04C8"
    When it gets 18:10
    Then the lamps should end on "0064, 0250, 04B4"

  @id:ROOM-260
  Scenario Outline: While the schedule is silent the lamp comes on at the number of its own row
    Given schedule "evening" leads group 1 by
      | at    | level   |
      | <at>  | <level> |
    When key 1 is pressed
    Then the lamps should be told "0064, 0250" and nothing more

    Examples:
      | at    | level       |
      | 19:00 | 150         |
      | 18:00 | 0           |
      | 18:00 | last active |
      | 18:00 | -           |

  @id:ROOM-261
  Scenario: A schedule switched off gives no number
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And schedule "evening" is switched off
    When key 1 is pressed
    Then the lamps should be told "0064, 0250" and nothing more

  @id:ROOM-262
  Scenario: A controller that does not know the time lights the lamp at the number of its own row
    Given schedule "evening" leads group 1 by
      | at    | level |
      | 18:00 | 150   |
    And nobody tells the controller the time
    When I restart the host stack
    Then the rooms should eventually be "1 Hall"
    When key 1 is pressed
    Then the lamps should be told "0064, 0250" and nothing more

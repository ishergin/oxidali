@stage-R20
Feature: Rooms — a schedule gives the lamps of a room only the colour

  A schedule that leads brightness leads it for the lamps outside the rooms, day
  and night. A lamp of a room takes from it only the colour: it is neither lit
  nor dimmed nor put out by it. Lamp 1 answers at short address 0, lamp 2 at 1
  and lamp 3 at 2: 0496 is lamp 3 lit at 150.

  Background:
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 18:05 on a Wednesday
    And lamps 1 to 2 are in group 1
    And lamps 3 to 3 are in group 3
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 3     |
    And key 1 leads room 1: toggle
    And the DALI mock transport trace is cleared

  @id:ROOM-295
  Scenario: The lamps of a room take the colour of the schedule and the brightness of the table
    When schedule "evening" leads group 1 by
      | at    | level | kelvin |
      | 18:00 | 150   | 2700   |
      | 18:10 | 0     | 3000   |
    And the scheduler has run 3 more ticks
    Then some DALI frames should have reached the bus
    And no arc power level should have been driven
    When key 1 is pressed
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "100"
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be "80"
    And the virtual lamp 1 runtime color temperature should eventually be 2700K

  @id:ROOM-296
  Scenario: Lamps outside the rooms take the colour and the brightness in one command, by day and by night
    When schedule "yard" leads group 3 by
      | at    | level | kelvin |
      | 18:00 | 150   | 2700   |
      | 18:10 | 120   | 3000   |
    Then the scheduler should drive group 3 to level 150
    And exactly 1 arc power level should have been driven
    And the virtual lamp 3 runtime color temperature should eventually be 2700K
    Given the night has begun in the house
    And the DALI mock transport trace is cleared
    When it gets 18:10
    Then the scheduler should drive group 3 to level 120
    And exactly 1 arc power level should have been driven
    And the virtual lamp 3 runtime color temperature should eventually be 3000K

  @id:ROOM-297
  Scenario: Of the whole line everybody takes the colour, and only the lamps outside the rooms the level
    When schedule "house" leads every lamp by
      | at    | level | kelvin |
      | 18:00 | 150   | 2700   |
      | 18:10 | 0     | 2700   |
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/3" should eventually be "150"
    And exactly 1 arc power level should have been driven
    When key 1 is pressed
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "100"
    And the virtual lamp 1 runtime color temperature should eventually be 2700K
    When it gets 18:10
    Then lamps 3 should be dark
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should stay "100" for 500 ms

  @id:ROOM-298
  Scenario: The key of a room leaves the colour to the schedule till the end of the day
    When schedule "evening" leads group 1 by
      | at    | level | kelvin |
      | 18:00 | 150   | 2700   |
      | 18:10 | 120   | 4000   |
    And key 1 is pressed
    Then the virtual lamp 1 runtime color temperature should eventually be 2700K
    When the scheduler has run 3 more ticks
    Then HCL schedule "evening" should not report group 1 suspended
    When it gets 18:10
    Then the virtual lamp 1 runtime color temperature should eventually be 4000K
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "100"

  @id:ROOM-299
  Scenario Outline: A schedule that served as a timer no longer puts out or lights the lamps of a room
    When key 1 is pressed
    Then the lamps should be told "0064, 0250" and nothing more
    When schedule "timer" leads every lamp by
      | at    | level   |
      | 18:00 | <level> |
      | 18:10 | <next>  |
    And the scheduler has run 3 more ticks
    Then the lamps should end on "0064, 0250, <outside>"
    And room 1 should say {"only_colour_from":["timer"]}
    When key 1 is pressed
    Then the lamps should end on "0000, 0200, <outside>"
    When it gets 18:10
    And the scheduler has run 3 more ticks
    Then the lamps should end on "0000, 0200, <then>"

    Examples:
      | level       | outside | next        | then       |
      | 0           | 0400    | last active | 0400, 050A |
      | last active | 050A    | 40          | 050A, 0428 |

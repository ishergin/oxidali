@stage-R20
Feature: Master switches — several of them in one house

  A master switch may stand as a row in another one: then its own order and
  pauses hold inside it. Each one decides by its own rows whether it puts out or
  lights. A light that two of them lead goes to the one pressed last. Room 1 is
  the hall downstairs, rooms 2 and 3 are upstairs.

  Background:
    Given lamps 1 to 4 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And room 3 "Study" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 3     |
    And master 1 "Downstairs" is
      | row    | on        |
      | room 1 | as it was |
    And master 2 "Upstairs" with {"pause_ms":30000} is
      | row    | on        |
      | room 2 | as it was |
      | room 3 | as it was |
    And master 3 "House" with {"pause_ms":10000} is
      | row      | pause |
      | master 2 | 60000 |
      | master 1 | -     |
    And key 1 leads master 1: toggle
    And key 2 leads master 2: toggle
    And key 3 leads master 3: toggle

  @id:MASTER-050
  Scenario: The key of one floor changes the rows of that floor alone
    Given another master has set lamps 1, 2, 3 to level 200
    When key 2 is pressed
    Then the lamps should be told "0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0400" and nothing more
    When 60 s pass
    Then the lamps should be told "0200, 0400" and nothing more

  @id:MASTER-051
  Scenario: The house goes out floor by floor, each by its own pauses, and the pause of the house comes after the last row of a floor
    Given another master has set lamps 1, 2, 3 to level 200
    When key 3 is pressed
    Then the lamps should be told "0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0400" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0400" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0400, 0000" and nothing more

  @id:MASTER-052
  Scenario: Over a dark floor of a lit house the key of the floor lights and the key of the house puts out
    Given another master has set lamps 2, 3 to level 0
    And another master has set lamp 1 to level 200
    When key 3 is pressed
    Then the lamps should be told "0000" and nothing more
    Given another master has set lamp 1 to level 200
    When key 2 is pressed
    Then the lamps should be told "043C" and nothing more
    When 30 s pass
    Then the lamps should be told "043C, 0250" and nothing more

  @id:MASTER-053
  Scenario: The key of a floor lights what burned there before the house was put out
    Given another master has set lamp 2 to level 150
    And another master has set lamp 3 to level 0
    And another master has set lamp 1 to level 200
    When key 3 is pressed
    Then the lamps should be told "0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0000" and nothing more
    Given the DALI mock transport trace is cleared
    When key 2 is pressed
    Then the lamps should be told "0296" and nothing more
    When 30 s pass
    Then the lamps should be told "0296" and nothing more

  @id:MASTER-054
  Scenario: A floor that was dark before the house went out stays dark when the house comes on
    Given another master has set lamps 2, 3 to level 150
    And another master has set lamp 1 to level 200
    When key 2 is pressed
    Then the lamps should be told "0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0400" and nothing more
    When key 3 is pressed
    Then the lamps should be told "0200, 0400, 0000" and nothing more
    Given the DALI mock transport trace is cleared
    When key 3 is pressed
    Then the lamps should be told "00C8" and nothing more
    When 60 s pass
    And 30 s pass
    Then the lamps should be told "00C8" and nothing more

  @id:MASTER-055
  Scenario: One key leads the floor by a press and the house by holding it
    Given another master has set lamps 1, 2, 3 to level 200
    And key 1 held down leads master 3: off
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When key 1 is held down
    Then the lamps should be told "0000, 0200" and nothing more

  @id:MASTER-056
  Scenario: The house is pressed while a floor is on its way, and the lights they share go with the house
    Given another master has set lamps 1, 2, 3 to level 0
    When key 2 is pressed
    Then the lamps should be told "043C" and nothing more
    When key 3 is pressed
    Then the lamps should be told "043C, 0400" and nothing more
    When 30 s pass
    Then the lamps should be told "043C, 0400" and nothing more

  @id:MASTER-057
  Scenario: Two floors pressed at once both get to their end
    Given another master has set lamps 1, 2, 3 to level 200
    When key 2 is pressed
    And key 1 is pressed
    Then the lamps should be told "0200, 0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0200, 0000, 0400" and nothing more

  @id:MASTER-059
  Scenario: A room at its light for the way comes back as it burnt by another master switch
    Given another master has set lamp 1 to level 150
    And master 4 "Way out" is
      | row    | off                  |
      | room 1 | night light for 20 s |
    And key 4 leads master 4: toggle
    When key 4 is pressed
    Then the lamps should be told "0003" and nothing more
    When I turn master 1: on
    Then the lamps should be told "0003, 0096" and nothing more
    When 30 s pass
    Then the lamps should be told "0003, 0096" and nothing more

  @id:MASTER-068
  Scenario: A room at its light for the way is taken over by another master switch, which is turned back before the room had its turn
    Given another master has set lamp 1 to level 150
    And another master has set lamp 3 to level 200
    And master 4 "Way out" is
      | row    | off                  |
      | room 1 | night light for 20 s |
    And master 5 "All" with {"pause_ms":10000} is
      | row    | on        |
      | room 3 | as it was |
      | room 1 | as it was |
    When I turn master 4: toggle
    Then the lamps should be told "0003" and nothing more
    When I turn master 5: toggle
    Then the lamps should be told "0003, 0400" and nothing more
    When I turn master 5: toggle
    Then the lamps should be told "0003, 0400, 0096" and nothing more
    When 10 s pass
    Then the lamps should be told "0003, 0400, 0096, 04C8" and nothing more
    When 30 s pass
    Then the lamps should be told "0003, 0400, 0096, 04C8" and nothing more

  @id:MASTER-069
  Scenario: Another master switch puts out one lamp of a room that still waits, and the rest of the room keeps its turn
    Given another master has set lamps 1, 3, 4 to level 200
    And master 4 "Both rooms" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 3 |
    And master 5 "One lamp" is
      | row    |
      | lamp 4 |
    When room 3 is now lit by
      | light  | usual | night |
      | lamp 3 | 60    | 3     |
      | lamp 4 | 60    | 3     |
    And I turn master 4: toggle
    Then the lamps should be told "0000" and nothing more
    When I turn master 5: toggle
    Then the lamps should be told "0000, 0600" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0600, 0400" and nothing more

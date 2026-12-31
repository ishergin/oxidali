@stage-R20
Feature: Master switches — with the sensors and the shared lights of a room

  For a sensor a master switch is a hand. A light that a room of another floor
  asks for is not put out by the switch of this floor.

  @id:MASTER-035
  Scenario: A room a master put out stays dark for its sensor until it has been empty
    Given motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamp 1 to level 0
    And it is 21:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 1 listens to motion sensor 6
    And master 1 "Floor" is
      | row    |
      | room 1 |
    And key 1 leads master 1: off
    When sensor 6 sees somebody
    Then the lamps should be told "0064" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 60 s pass
    And sensor 6 sees somebody
    Then the lamps should be told "0000" and nothing more
    When sensor 6 sees nobody
    And 1800 s pass
    And sensor 6 sees somebody
    Then the lamps should be told "0000, 0064" and nothing more

  @id:MASTER-058
  Scenario: A lamp that a room of another floor asks for burns on
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 4 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Landing" is lit by
      | light  | usual | night | with   |
      | lamp 2 | 80    | 3     | -      |
      | lamp 4 | 50    | 3     | room 1 |
    And master 1 "Upstairs" is
      | row    |
      | room 2 |
    And key 1 leads master 1: toggle
    And key 4 leads room 1: toggle
    When key 4 is pressed
    Then the lamps should be told "0064, 0632" and nothing more
    Given another master has set lamp 2 to level 200
    When key 1 is pressed
    Then the lamps should be told "0200" and nothing more
    When key 4 is pressed
    Then the lamps should be told "0200, 0000, 0600" and nothing more

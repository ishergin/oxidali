@stage-R20
Feature: Rooms — half the light before a sensor puts the room out

  A room that is about to go out says so: every lamp goes down by the same
  number of steps, half the light, and the room goes out some seconds later.
  Whoever moves in time gets the light back as it was, and so does whoever
  comes back within a minute of the dark. Lamp 1 answers at short address 0
  and lamp 2 at 1, so 0064 is lamp 1 at 100, and 004B is lamp 1 at 75.

  Background:
    Given motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 12:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | -     |
    And key 1 leads room 1: toggle
    And room 1 listens to motion sensor 6
    And room 1 does by its sensors {"usual":"always","night":"always","half_light_s":20}

  @id:ROOM-200
  Scenario: The room is at half its light for twenty seconds and then dark
    Given another master has set lamps 1, 2 to level 90
    And the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0041, 0241" and nothing more
    Given the DALI mock transport trace is cleared
    When 15 s pass
    Then no lamp should be spoken to for 1500 ms
    When 10 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-201
  Scenario: Somebody moved in the half light, and the light is what it was
    Given another master has set lamp 1 to level 90
    And another master has set lamp 2 to level 40
    And the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0041, 020F" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees somebody
    Then the lamps should be told "005A, 0228" and nothing more
    Given the DALI mock transport trace is cleared
    When 3600 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-202
  Scenario: A press in the half light brings the light back, and the next press puts it out
    When sensor 6 sees somebody
    And sensor 6 sees nobody
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When 1800 s pass
    Then the lamps should be told "004B, 0237" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-203
  Scenario: Whoever comes back within a minute of the dark gets the light that burnt
    Given another master has set lamps 1, 2 to level 90
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0041, 0241"
    When 25 s pass
    Then lamps 1, 2 should be dark
    Given the DALI mock transport trace is cleared
    Then no lamp should be spoken to for 1500 ms
    When 30 s pass
    And sensor 6 sees somebody
    Then the lamps should be told "005A, 025A" and nothing more

  @id:ROOM-204
  Scenario: Whoever comes back later gets the light of the table
    Given another master has set lamps 1, 2 to level 90
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0041, 0241"
    When 25 s pass
    Then lamps 1, 2 should be dark
    Given the DALI mock transport trace is cleared
    Then no lamp should be spoken to for 1500 ms
    When 90 s pass
    And sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more

  @id:ROOM-205
  Scenario: No half light at all is the dark at once
    Given room 1 does by its sensors {"usual":"always","night":"always","half_light_s":0}
    And another master has set lamps 1, 2 to level 90
    And the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-206
  Scenario: The seconds of the half light begin when the slowest lamp has faded
    Given the lamps hold
      | lamp | time | extended | rate |
      | 1    | 0    | 0        | 7    |
      | 2    | 0    | 0        | 7    |
    When I POST JSON {"fade_time_ms":8000} to "/api/v1/rooms/1/fade"
    Then the last operation eventually succeeds
    Given another master has set lamps 1, 2 to level 90
    And the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0041, 0241" and nothing more
    Given the DALI mock transport trace is cleared
    When 24 s pass
    Then no lamp should be spoken to for 1500 ms
    When 10 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-207
  Scenario: A level given to a lamp in the half light stays, and the rest of the room comes back
    Given another master has set lamps 1, 2 to level 90
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0041, 0241"
    Given the DALI mock transport trace is cleared
    When another master sets lamp 2 to level 20
    And 5 s pass
    Then the lamps should be told "005A" and nothing more
    Given the DALI mock transport trace is cleared
    When 1500 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-208
  Scenario: A room saved in the half light gets its light back
    Given another master has set lamps 1, 2 to level 90
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0041, 0241"
    Given the DALI mock transport trace is cleared
    When I change room 1 to {"sensors":[]}
    Then the lamps should be told "005A, 025A" and nothing more
    Given the DALI mock transport trace is cleared
    When 3600 s pass
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-213
  Scenario: A press just after the light came back leaves it as it was, and the next one puts it out
    Given another master has set lamps 1, 2 to level 90
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0041, 0241"
    Given the DALI mock transport trace is cleared
    When sensor 6 sees somebody
    And key 1 is pressed
    Then the lamps should be told "005A, 025A" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0200, 0000" and nothing more

@stage-R20
Feature: Night — the keys that begin and end it, and what lights at night

  "Good night" puts out every room it covers in one step and begins the night
  there; "good morning" ends the night and speaks to no lamp. Lamp 1 answers at
  short address 0, so 0000 puts it out and 0003 lights it at 3.

  @id:NIGHT-030
  Scenario: Good night for the house puts out the rooms at once, leaves the nightlights, and begins the night
    Given lamps 1 to 5 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4, 5 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 3     | 30000 |
    And room 2 "Bedroom" is lit by
      | light  | usual | night | nightlight |
      | lamp 3 | 60    | 3     | -          |
      | lamp 4 | 60    | 3     | yes        |
    And key 4 leads the house: good_night
    And it is 21:00 on a Wednesday
    When key 4 is pressed
    Then the lamps should end on "0000, 0200, 0400"
    And it should be night everywhere
    And the night of the house should say {"begun":{"at":"21:00","by":"key","key":{"adapter_id":0,"short_address":5,"instance":3,"gesture":"short_press"}}}

  @id:NIGHT-031
  Scenario: Good night for one room puts it out and begins the night there and in the rooms it takes along
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And room 3 "Corridor" is lit by
      | light  | usual | night |
      | lamp 3 | 100   | 3     |
    And room 2 begins the night by itself with {"takes_along":[3]}
    And key 4 leads room 2: good_night
    And key 3 leads room 2: good_morning
    And it is 21:00 on a Wednesday
    When key 4 is pressed
    Then the lamps should be told "0200" and nothing more
    And it should be night in rooms 2, 3
    Given the DALI mock transport trace is cleared
    When key 3 is pressed
    Then it should be night nowhere
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-032
  Scenario: Good morning ends the night before its hour, and what is lit stays as it is
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 1 leads room 1: toggle
    And key 3 leads the house: good_morning
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When it gets 06:30
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"
    When key 3 is pressed
    Then it should be night nowhere
    And the night should say {"house_ended":{"at":"06:30","by":"key","key":{"adapter_id":0,"short_address":5,"instance":2,"gesture":"short_press"}}}
    And the DALI mock transport forward trace should eventually be exactly "0003"

  @id:NIGHT-033
  Scenario: The screen begins and ends the night and speaks to no lamp
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And it is 21:00 on a Wednesday
    When I begin the night in the house
    Then it should be night everywhere
    When I end the night in rooms 2
    Then it should be night in room 1
    When I end the night in the house
    Then it should be night nowhere
    When I begin the night in rooms 1, 2
    Then it should be night everywhere
    And the night of the house should say {"begun":null}
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-034
  Scenario: The key of a room puts out its nightlight too
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamp 1 to level 0
    And another master has set lamp 2 to level 3
    And room 1 "Bedroom" is lit by
      | light  | usual | night | nightlight |
      | lamp 1 | 100   | -     | -          |
      | lamp 2 | 60    | 3     | yes        |
    And key 1 leads room 1: toggle
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When key 1 is pressed
    Then the lamps should be told "0200" and nothing more

  @id:NIGHT-035
  Scenario: A room whose night column is empty gives its usual light at night
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Cellar" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | -     |
      | lamp 2 | 80    | -     |
    And key 1 leads room 1: toggle
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"

  @id:NIGHT-036
  Scenario: A lamp switched on without a level takes the night column at night, and the usual one where that is empty
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | -     |
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When I switch on lamp 1 without a level
    Then the lamps should end on "0003"
    When I switch on lamp 2 without a level
    Then the lamps should end on "0003, 0250"
    When I end the night in the house
    Then it should be night nowhere
    When another master sets lamp 1 to level 0
    And I switch on lamp 1 without a level
    Then the lamps should end on "0064"

  @id:NIGHT-037
  Scenario: The usual light over the night one puts out what it leaves dark, changes what is lit at once and lights the rest in turn
    Given lamps 1 to 4 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And another master has set lamps 3, 4 to level 3
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | -     | 30000 |
      | lamp 2 | 80    | -     | 30000 |
      | lamp 3 | 60    | 3     | -     |
      | lamp 4 | -     | 3     | -     |
    And key 2 leads room 1: usual_on
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0600, 043C, 0064"
    When 30 s pass
    Then the DALI mock transport forward trace should eventually be exactly "0600, 043C, 0064, 0250"

  @id:NIGHT-038
  Scenario: A key that only lights brings a room to its night column, and what the column leaves dark goes out first
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 100
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | -     |
    And key 2 leads room 1: on
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0003"

  @id:NIGHT-039
  Scenario: The night lists the keys of the house, and a room lists its own
    Given lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And key 4 leads the house: good_night
    And key 3 leads room 1: good_morning
    Then the house should be led by
      | key | gesture     | verb       |
      | 4   | short_press | good_night |
    And room 1 should be led by
      | key | gesture     | verb         |
      | 3   | short_press | good_morning |

  @id:NIGHT-040
  Scenario Outline: A key can lead the whole house only to the night and to the morning
    Given lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I give key 1 the room action <action> for a <gesture>
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","message":"room.room_id"}

    Examples:
      | action                            | gesture          |
      | {"room_id":null,"verb":"toggle"}  | short_press      |
      | {"room_id":null,"verb":"off"}     | short_press      |
      | {"room_id":null,"verb":"dim"}     | long_press_start |
      | {"verb":"good_night"}             | short_press      |
      | {"room_id":0,"verb":"good_night"} | short_press      |
      | {"room_id":7,"verb":"good_night"} | short_press      |

  @id:NIGHT-041
  Scenario Outline: A night that is told no place, or one that is not there, is refused by the field
    Given lamps 1 to 1 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I POST JSON <body> to "/api/v1/night/<turn>"
    Then the response status should be 422
    And the answer should say {"field":"<field>"}
    And it should be night nowhere

    Examples:
      | turn  | body                               | field    |
      | begin | {"scope":"flat"}                   | scope    |
      | begin | {"scope":"room"}                   | room_id  |
      | begin | {"scope":"room","room_id":7}       | room_id  |
      | begin | {"scope":"rooms","room_ids":[]}    | room_ids |
      | begin | {"scope":"rooms","room_ids":[1,7]} | room_ids |
      | begin | {"scope":"house","room_id":1}      | room_id  |
      | end   | {}                                 | scope    |
      | end   | {"scope":"room","room_id":7}       | room_id  |
      | end   | {"scope":"rooms","room_ids":[0]}   | room_ids |

  @id:NIGHT-042
  Scenario: A house without rooms has its clock but no night, and good night puts out both lines once
    Given lamps 1 to 1 and a panel are on the line
    And another master has set lamp 1 to level 100
    And key 4 leads the house: good_night
    And it is 23:30 on a Wednesday
    Then the night should say {"clock_is_set":true,"rooms":[]}
    When key 4 is pressed
    Then the lamps should be told "FE00, FE00" and nothing more
    When I begin the night in the house
    Then it should stay night nowhere for 1500 ms
    And the night of the house should say {"begun":null}

  @id:NIGHT-043
  Scenario: A room made late at night is not at night by itself
    Given lamps 1 to 1 and a panel are on the line
    And it is 23:30 on a Wednesday
    When it gets 01:30
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    Then it should stay night nowhere for 2500 ms
    When it gets 02:45
    Then it should stay night nowhere for 2500 ms

  @id:NIGHT-091
  Scenario: The usual light asked for while the night one is still coming on takes its place
    Given lamps 1 to 2 and a panel are on the line
    And another master has set lamps 1, 2 to level 0
    And it is 23:30 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | 5     | 30000 |
    And key 1 leads room 1: toggle
    And key 2 leads room 1: usual_on
    And the night has begun in the house
    When key 1 is pressed
    Then the lamps should be told "0003" and nothing more
    When key 2 is pressed
    Then the lamps should be told "0003, 0064, 0250" and nothing more
    When 30 s pass
    Then the lamps should be told "0003, 0064, 0250" and nothing more
    And it should be night everywhere

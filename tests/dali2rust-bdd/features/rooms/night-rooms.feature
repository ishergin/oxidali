@stage-R20
Feature: Night — a room it comes to by itself, and the rooms that room takes along

  The night comes to such a room when its own last lamp was put out by the key
  chosen for it. Lamp 1 lights the hall, lamp 2 the bedroom, lamp 3 the corridor
  and lamp 4 the children's room.

  Background:
    Given lamps 1 to 4 and a panel are on the line
    And another master has set lamps 1, 2, 3, 4 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |
    And room 3 "Corridor" is lit by
      | light  | usual | night |
      | lamp 3 | 100   | 3     |
    And room 4 "Children" is lit by
      | light  | usual | night |
      | lamp 4 | 100   | 3     |
    And key 1 leads room 2: toggle
    And key 2 leads room 2: off
    And key 3 leads room 4: toggle

  @id:NIGHT-050
  Scenario: A bedroom put out by the key at its bed is at night with the rooms it takes along, and the hall is not
    Given it is 22:40 on a Wednesday
    And room 2 begins the night by itself with {"key":{"adapter_id":0,"short_address":5,"instance":1,"gesture":"short_press"},"takes_along":[3]}
    And another master has set lamps 1, 2 to level 100
    When key 2 is pressed
    Then the lamps should end on "0200"
    And the night of room 2 should say {"dark_since":"22:40","comes_at":"22:43"}
    When 180 s pass
    Then it should be night in rooms 2, 3
    And the night of room 2 should say {"begun":{"at":"22:43","by":"dark"},"until":"07:00"}

  @id:NIGHT-051
  Scenario: A bedroom put out by the key at its door, by another master or by a command stays usual
    Given it is 22:40 on a Wednesday
    And room 2 begins the night by itself with {"key":{"adapter_id":0,"short_address":5,"instance":1,"gesture":"short_press"}}
    And another master has set lamps 1, 2 to level 100
    When key 1 is pressed
    Then the lamps should end on "0200"
    And it should stay night nowhere for 1500 ms
    When 600 s pass
    Then it should stay night nowhere for 1500 ms
    When another master sets lamp 2 to level 100
    And another master sets lamp 2 to level 0
    Then it should stay night nowhere for 1500 ms
    When 600 s pass
    Then it should stay night nowhere for 1500 ms
    When another master sets lamp 2 to level 100
    And I switch off lamp 2 without a level
    Then the lamps should end on "0200"
    And it should stay night nowhere for 1500 ms
    When 600 s pass
    Then it should stay night nowhere for 1500 ms

  @id:NIGHT-052
  Scenario: A room with its own hours goes by them, and the rest by the common ones
    Given it is 20:00 on a Wednesday
    And room 4 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00","until_weekend":"08:00"},"dark_minutes":10}
    And another master has set lamps 1, 4 to level 100
    When it gets 20:40
    And key 3 is pressed
    Then the lamps should end on "0600"
    And the night of room 4 should say {"dark_since":"20:40","comes_at":"20:50"}
    When 540 s pass
    Then it should stay night nowhere for 1500 ms
    When 60 s pass
    Then it should be night in room 4
    When it gets 06:00
    Then it should be night in rooms 1, 2, 3

  @id:NIGHT-053
  Scenario: The latest hour of a room waits only for the keys of that room
    Given it is 19:30 on a Wednesday
    And room 4 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00","until_weekend":"08:00"}}
    And another master has set lamps 1, 4 to level 100
    When it gets 20:55
    And key 1 is pressed
    Then the lamps should end on "0264"
    When it gets 21:00
    Then it should be night in room 4
    And the night of room 4 should say {"begun":{"at":"21:00","by":"late"}}

  @id:NIGHT-054
  Scenario: The night of the house comes to a bedroom that begins by itself too, and its morning leaves the bedroom asleep
    Given room 2 begins the night by itself with {"takes_along":[3]}
    And it is 23:30 on a Wednesday
    When I begin the night in the house
    Then it should be night everywhere
    When it gets 06:30
    And I end the night in the house
    Then it should be night in rooms 2, 3
    When I end the night in room 2
    Then it should be night nowhere

  @id:NIGHT-055
  Scenario: A corridor that two bedrooms lead is at night from the first of them until the last
    Given room 2 begins the night by itself with {"takes_along":[3]}
    And room 4 begins the night by itself with {"takes_along":[3]}
    And it is 23:30 on a Wednesday
    When I begin the night in room 2
    Then it should be night in rooms 2, 3
    When I begin the night in room 4
    Then it should be night in rooms 2, 3, 4
    When I end the night in room 2
    Then it should be night in rooms 3, 4
    When I end the night in room 4
    Then it should be night nowhere

  @id:NIGHT-056
  Scenario Outline: A room cannot take along itself, a room that is not there, or one that takes others along
    Given room 2 begins the night by itself with {"takes_along":[3]}
    When I change room <room> to {"night":{"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[<led>]}}
    Then the response status should be <status>
    And the answer should say {"message":"<message>","field":"night.takes_along","room_id":<named>}

    Examples:
      | room | led | status | message                | named |
      | 4    | 4   | 409    | room_cannot_take_along | 4     |
      | 4    | 9   | 409    | room_cannot_take_along | 9     |
      | 4    | 2   | 409    | room_cannot_take_along | 2     |

  @id:NIGHT-057
  Scenario: A room that another one takes along cannot lead rooms itself
    Given room 2 begins the night by itself with {"takes_along":[3]}
    When I change room 3 to {"night":{"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[4]}}
    Then the response status should be 409
    And the answer should say {"message":"room_is_taken_along","room_id":2}

  @id:NIGHT-058
  Scenario: A deleted room leaves the room that took it along, and its night goes on
    Given room 2 begins the night by itself with {"takes_along":[3,4]}
    And it is 23:30 on a Wednesday
    And the night has begun in room 2
    When I delete room 3
    Then it should be night in rooms 2, 4
    And room 2 should say {"night":{"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[4]}}

  @id:NIGHT-059
  Scenario: Once the chosen key is gone any key of the room begins the night, and the room says so
    Given it is 22:40 on a Wednesday
    And room 2 begins the night by itself with {"key":{"adapter_id":0,"short_address":5,"instance":1,"gesture":"short_press"}}
    And another master has set lamps 1, 2 to level 100
    When key 2 of the panel leads nothing any more
    Then room 2 should say {"night":{"begins":"by_itself","key":{"adapter_id":0,"short_address":5,"instance":1,"gesture":"short_press","missing":true},"hours":null,"dark_minutes":null,"takes_along":[]}}
    When key 1 is pressed
    Then the night of room 2 should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night in room 2

  @id:NIGHT-060
  Scenario Outline: The night of a room outside its limits is refused by the field
    When I change room 2 to {"night":<night>}
    Then the response status should be 422
    And the answer should say {"field":"<field>"}

    Examples:
      | night                                                                                                                                             | field                     |
      | {"begins":"never"}                                                                                                                                | night.begins              |
      | {"begins":"with_the_house","takes_along":[3]}                                                                                                     | night.takes_along         |
      | {"begins":"by_itself","key":null,"hours":null,"dark_minutes":31,"takes_along":[]}                                                                 | night.dark_minutes        |
      | {"begins":"by_itself","key":null,"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00"},"dark_minutes":null,"takes_along":[]} | night.hours.until_weekend |
      | {"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[0]}                                                              | night.takes_along         |
      | {"begins":"by_itself","key":null,"hours":null,"dark_minutes":null,"takes_along":[33]}                                                             | night.takes_along         |
      | {"begins":"by_itself","key":null,"hours":null,"dark_minutes":null}                                                                                | night.takes_along         |
      | {"begins":"by_itself","key":{"adapter_id":0,"short_address":5,"instance":1,"gesture":"knock"},"hours":null,"dark_minutes":null,"takes_along":[]}  | night.key.gesture         |

  @id:NIGHT-061
  Scenario: A key of the room puts off the latest hour of that room
    Given it is 19:30 on a Wednesday
    And room 4 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00","until_weekend":"08:00"}}
    And key 4 leads room 4: usual_on
    And another master has set lamps 1, 4 to level 50
    When it gets 20:55
    And key 4 is pressed
    Then the lamps should end on "0664"
    When it gets 21:00
    Then it should stay night nowhere for 1500 ms
    When it gets 21:54
    Then it should stay night nowhere for 1500 ms
    When it gets 21:55
    Then it should be night in room 4

  @id:NIGHT-062
  Scenario: The morning of a bedroom in a house that is at night comes to the bedroom alone
    Given room 2 begins the night by itself with {"takes_along":[3]}
    And it is 23:30 on a Wednesday
    When I begin the night in the house
    Then it should be night everywhere
    When I end the night in room 2
    Then it should be night in rooms 1, 3, 4

  @id:NIGHT-063
  Scenario: A room that takes others along does so again the next evening after the house was woken late
    Given room 4 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00","until_weekend":"08:00"},"takes_along":[3]}
    And it is 23:30 on a Wednesday
    When I begin the night in the house
    Then it should be night everywhere
    When it gets 06:30
    Then it should be night in rooms 1, 2, 3
    When I end the night in the house
    Then it should be night nowhere
    When another master sets lamps 1, 4 to level 100
    And it gets 20:40
    And key 3 is pressed
    Then the lamps should end on "0600"
    And the night of room 4 should say {"dark_since":"20:40","comes_at":"20:43"}
    When 180 s pass
    Then it should be night in rooms 3, 4

  @id:NIGHT-088
  Scenario: The second evening too, a room that falls asleep by itself tells its night before it comes
    Given room 4 begins the night by itself with {}
    And it is 23:30 on a Wednesday
    When I begin the night in the house
    Then it should be night everywhere
    When it gets 07:00
    Then it should be night nowhere
    And the night of room 4 should say {"usual_until_evening":false}
    When another master sets lamps 1, 4 to level 100
    And it gets 22:10
    And key 3 is pressed
    Then the lamps should end on "0600"
    And the night of room 4 should say {"dark_since":"22:10","comes_at":"22:30","usual_until_evening":false}
    When it gets 22:30
    Then it should be night in room 4

  @id:NIGHT-089
  Scenario: The latest hour is told as long as it can bring the night
    Given it is 23:30 on a Wednesday
    And key 4 leads room 4: usual_on
    And another master has set lamp 1 to level 100
    Then the night of the house should say {"latest_at":"01:00"}
    When it gets 00:50
    And key 4 is pressed
    Then the lamps should end on "0664"
    And the night of the house should say {"latest_at":"01:50"}
    When it gets 01:50
    Then it should be night everywhere
    And the night of the house should say {"latest_at":null}
    When I end the night in the house
    Then it should be night nowhere
    And the night of the house should say {"latest_at":null}

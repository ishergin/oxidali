@stage-R20
Feature: Rooms — a sensor that lights a room and puts it out

  A sensor lights the room by the column in force, the whole room at once, and
  puts it out when nobody has been there for the time of that column. What a
  hand did is above the sensor: a room put out by hand stays dark until it has
  been empty, and a room lit by hand burns as long as in the daytime.
  Lamp 1 answers at short address 0 and lamp 2 at 1, so 0064 is lamp 1 lit at
  100 and 0200 is lamp 2 put out.

  Background:
    Given motion sensors 6 and 7 are on the line
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 21:00 on a Wednesday
    And room 1 "Hall" is lit by
      | light  | usual | night | pause |
      | lamp 1 | 100   | 3     | 30000 |
      | lamp 2 | 80    | -     | -     |
    And key 1 leads room 1: toggle
    And key 2 leads room 1: off
    And room 1 listens to motion sensor 6

  @id:ROOM-170
  Scenario: Somebody comes in, and half an hour after they left the room goes out
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When 3600 s pass
    And sensor 6 sees nobody
    And 1740 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-171
  Scenario: At night the room is lit by its night column and burns two minutes
    When I begin the night in the house
    And sensor 6 sees somebody
    Then the lamps should be told "0003" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 60 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-172
  Scenario: Of two sensors the room is empty when both see nobody
    Given room 1 listens to motion sensors 6 and 7
    When sensor 7 sees nobody
    And sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 7 sees somebody
    And sensor 6 sees nobody
    And 3600 s pass
    Then no lamp should be spoken to for 1500 ms
    When sensor 7 sees nobody
    And 1800 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-173
  Scenario: A light made by hand at night burns as long as in the daytime
    When I begin the night in the house
    And sensor 6 sees nobody
    And key 1 is pressed
    Then the lamps should be told "0003" and nothing more
    Given the DALI mock transport trace is cleared
    When 1740 s pass
    Then no lamp should be spoken to for 1500 ms
    When 60 s pass
    Then the lamps should be told "0000" and nothing more

  @id:ROOM-174
  Scenario: A room left to its key in the daytime is lit by the sensor at night alone
    Given room 1 does by its sensors {"usual":"leave_to_key","night":"always"}
    When sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And I begin the night in the house
    And sensor 6 sees somebody
    Then the lamps should be told "0003" and nothing more

  @id:ROOM-175
  Scenario: A room left to its key at night is lit by the sensor in the daytime alone
    Given room 1 does by its sensors {"usual":"always","night":"leave_to_key"}
    And the night has begun in the house
    When sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And I end the night in the house
    And sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more

  @id:ROOM-176
  Scenario: A press just after the sensor leaves the light burning, and the next one puts it out
    When sensor 6 sees somebody
    And key 1 is pressed
    Then the lamps should end on "0064, 0250"
    When key 1 is pressed
    Then the lamps should end on "0064, 0200"
    When 30 s pass
    Then the lamps should end on "0000, 0200"

  @id:ROOM-177
  Scenario: A key that only puts out does so just after the sensor too
    When sensor 6 sees somebody
    And key 2 is pressed
    Then the lamps should end on "0064, 0200"
    When 30 s pass
    Then the lamps should end on "0000, 0200"

  @id:ROOM-178
  Scenario Outline: A room put out by hand stays dark until it has been empty for five minutes
    Given another master has set lamps 1, 2 to level 100
    And sensor 6 has seen somebody
    When <hand>
    Then lamps 2 should be dark
    When 30 s pass
    Then lamps 1, 2 should be dark
    Given the DALI mock transport trace is cleared
    When sensor 6 sees somebody
    And 3600 s pass
    And sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And 240 s pass
    And sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And 300 s pass
    And sensor 6 sees somebody
    Then the lamps should end on "0064, 0250"

    Examples:
      | hand                                      |
      | key 2 is pressed                          |
      | another master sets lamps 1, 2 to level 0 |

  @id:ROOM-179
  Scenario: The night that comes over people changes no light and shortens the time after they leave
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When I begin the night in the house
    And sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And 120 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-180
  Scenario: A room whose night column is empty is not lit at night
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 100   | -     |
    And I begin the night in the house
    And sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms

  @id:ROOM-181
  Scenario: A bedroom the sensor puts out does not begin its night
    Given room 1 begins the night by itself with {"key":{"adapter_id":0,"short_address":5,"instance":0,"gesture":"short_press"}}
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    Given the DALI mock transport trace is cleared
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should be told "0200, 0000" and nothing more
    And it should stay night nowhere for 1500 ms

  @id:ROOM-182
  Scenario: After sunset is while the sun is down, before it rises too
    Given the sun is up from six to six at home
    And room 1 does by its sensors {"usual":"after_sunset","night":"always"}
    When the clock is set to 17:00 on a Wednesday
    And sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And the clock is set to 18:30 on a Wednesday
    And sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    When key 2 is pressed
    Then lamps 2 should be dark
    When 30 s pass
    Then lamps 1, 2 should be dark
    When sensor 6 sees nobody
    And 300 s pass
    And the clock is set to 07:00 on a Wednesday
    Given the DALI mock transport trace is cleared
    When sensor 6 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees nobody
    And the clock is set to 05:30 on a Wednesday
    And sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more

  @id:ROOM-183
  Scenario: Without a place on the map no room waits for the sunset
    When I change room 1 to {"by_sensor":{"usual":"after_sunset","night":"always","usual_hold_s":1800,"night_hold_s":120,"half_light_s":0}}
    Then the response status should be 422
    And the answer should say {"error":"invalid_value","message":"home_place_unknown","field":"by_sensor.usual"}

  @id:ROOM-184
  Scenario Outline: A sensor of the line is taken by what the input device is
    When I change room 1 to {"sensors":[{"source":"dali","adapter_id":0,"short_address":<device>,"instance":<instance>}]}
    Then the response status should be <status>

    Examples:
      | device | instance | status |
      | 7      | 0        | 200    |
      | 7      | 1        | 422    |
      | 5      | 0        | 422    |
      | 9      | 0        | 422    |

  @id:ROOM-185
  Scenario: A room says what each of its sensors told last
    Given room 1 listens to motion sensors 6 and 7
    Then the sensors of room 1 should have told "unknown, unknown"
    When sensor 6 sees somebody
    Then the sensors of room 1 should have told "somebody, unknown"
    When sensor 6 sees nobody
    And sensor 7 still sees somebody
    Then the sensors of room 1 should have told "nobody, somebody"

  @id:ROOM-186
  Scenario: After a good night of the house an empty room is lit for who comes in, and a room with people stays dark
    Given room 2 "Kitchen" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    And room 2 listens to motion sensor 7
    And key 3 leads the house: good_night
    And sensor 6 has seen nobody
    When sensor 7 sees somebody
    And key 3 is pressed
    Then the lamps should end on "0000, 0200, 0400"
    And it should be night everywhere
    Given the DALI mock transport trace is cleared
    When sensor 7 sees somebody
    Then no lamp should be spoken to for 1500 ms
    When sensor 6 sees somebody
    Then the lamps should be told "0003" and nothing more

  @id:ROOM-187
  Scenario: A light somebody changed burns its whole time from then
    When sensor 6 sees somebody
    Then the lamps should be told "0064, 0250" and nothing more
    When sensor 6 sees nobody
    And 1200 s pass
    And another master sets lamp 1 to level 200
    And 1200 s pass
    Then no lamp should be spoken to for 1500 ms
    When 600 s pass
    Then the lamps should be told "0200, 0000" and nothing more

  @id:ROOM-188
  Scenario: A nightlight that burns is no light for the sensor and outlives it, and one the sensor lit goes out with the rest
    When room 1 is now lit by
      | light  | usual | night | nightlight |
      | lamp 1 | 100   | -     | -          |
      | lamp 3 | 5     | 5     | yes        |
    And another master sets lamp 3 to level 5
    And sensor 6 sees somebody
    Then the lamps should end on "0064, 0405"
    When sensor 6 sees nobody
    Given the DALI mock transport trace is cleared
    When 1800 s pass
    Then the lamps should be told "0000" and nothing more
    When another master sets lamp 3 to level 0
    Then lamps 3 should be dark
    And no lamp should be spoken to for 1500 ms
    When 90 s pass
    And sensor 6 sees somebody
    Then the lamps should end on "0064, 0405"
    When sensor 6 sees nobody
    And 1800 s pass
    Then the lamps should end on "0000, 0400"

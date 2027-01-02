@stage-R20
Feature: Night — after a restart, on the screens and in the backup

  The night is kept in memory only. A controller that starts late at night takes
  the night for granted, and one that starts before the latest hour does not.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 2 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Children" is lit by
      | light  | usual | night |
      | lamp 2 | 100   | 3     |

  @id:NIGHT-070
  Scenario: A controller that starts at two in the morning is at night
    Given it is 23:30 on a Wednesday
    And the night has begun in the house
    When it gets 02:00
    And I restart the host stack
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":"02:00","by":"restart"},"until":"07:00"}
    When it gets 07:00
    Then it should be night nowhere

  @id:NIGHT-071
  Scenario: A controller that starts before the latest hour gives the usual light until the next going out
    Given it is 23:30 on a Wednesday
    And the night has begun in the house
    When I restart the host stack
    Then it should stay night nowhere for 1500 ms
    When another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"23:30"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-092
  Scenario Outline: A night begun before a restarted controller knew the time ends when the time comes after its morning
    Given nobody tells the controller the time
    When I restart the host stack
    And I begin the night in the house
    Then it should be night everywhere
    And the night should say {"clock_is_set":false}
    When <slept> s pass
    And the clock is set to 09:00 on a Thursday
    Then the night should say {"clock_is_set":true}
    And it should be night <then>
    And it should stay night <then> for 1500 ms

    Examples:
      | slept | then       |
      | 36000 | nowhere    |
      | 3600  | everywhere |

  @id:NIGHT-072
  Scenario: A controller that starts after the latest hour of one room is at night in that room only
    Given room 2 begins the night by itself with {"hours":{"not_before":"20:30","at_latest":"21:00","until_weekday":"06:00","until_weekend":"08:00"}}
    And it is 22:00 on a Wednesday
    When I restart the host stack
    Then it should be night in room 2

  @id:NIGHT-073
  Scenario: A screen that listens to the rooms hears that the night began and ended
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rooms"
    And it is 23:30 on a Wednesday
    When I begin the night in room 2
    Then the WebSocket client should receive a "NightChangedEvent" frame on channel "rooms" with the payload {"everywhere":false,"rooms":[2]}
    When I begin the night in the house
    Then the WebSocket client should receive a "NightChangedEvent" frame on channel "rooms" with the payload {"everywhere":true,"rooms":[1,2]}
    When I end the night in the house
    Then the WebSocket client should receive a "NightChangedEvent" frame on channel "rooms" with the payload {"everywhere":false,"rooms":[]}

  @id:NIGHT-074
  Scenario: The backup of the rooms carries the hours of the night and the night of a room
    Given the night is set to {"not_before":"21:45","dark_minutes":5}
    And room 2 begins the night by itself with {"dark_minutes":7,"takes_along":[1]}
    When I export "/api/v1/config/slices/rooms" and keep the body
    And I set the night to {"not_before":"23:00","dark_minutes":9}
    And I delete room 2
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rooms should eventually be "1 Hall, 2 Children"
    And the settings of the night should say {"not_before":"21:45","dark_minutes":5}
    And room 2 should say {"night":{"begins":"by_itself","key":null,"hours":null,"dark_minutes":7,"takes_along":[1]}}

  @id:NIGHT-075
  Scenario: A schedule that leads only the colour leaves the brightness to the table, at night too
    Given another master has set lamps 1, 2 to level 0
    And key 1 leads room 1: toggle
    And it is 23:30 on a Wednesday
    And the night has begun in the house
    When I POST JSON {"schedule_id":"colour","enabled":true,"algorithm":"stepped","active_days":["mon","tue","wed","thu","fri","sat","sun"],"location":null,"targets":[{"adapter_id":0,"scope":"broadcast"}],"points":[{"time_ref":"absolute","offset_minutes":540,"level_mode":"none","level":null,"color_temperature_kelvin":2700}]} to "/api/v1/hcl-schedules"
    Then the last operation eventually succeeds
    When the scheduler has run 3 more ticks
    Then some DALI frames should have reached the bus
    And no arc power level should have been driven
    When key 1 is pressed
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 3
    And the virtual lamp 1 runtime color temperature should eventually be 2700K
    When the scheduler has run 3 more ticks
    Then exactly 1 arc power level should have been driven

  @id:NIGHT-076
  Scenario: Hours the flash did not take are not told as saved
    Given writes of the stored rooms fail
    When I set the night to {"dark_minutes":5}
    Then the response status should be 503
    And the JSON error should be "store_failed"
    And the settings of the night should say {"dark_minutes":3}

  @id:NIGHT-077
  Scenario: While the stored rooms cannot be read the night can be neither set nor turned
    Given reads of the stored "rooms" slice fail
    When I restart the host stack
    And I POST JSON {"scope":"house"} to "/api/v1/night/begin"
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When I set the night to {"dark_minutes":5}
    Then the response status should be 503
    And it should be night nowhere
    Given reads of the stored slices succeed again
    Then the rooms should eventually be "1 Hall, 2 Children"
    When I begin the night in the house
    Then it should be night everywhere

  @id:NIGHT-078
  Scenario: The backup of the keys carries the ones that lead the house and the ones that lead a room
    Given key 1 leads room 2: toggle
    And key 4 leads the house: good_night
    When I restart the host stack
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And key 1 of the panel leads nothing any more
    And key 4 of the panel leads nothing any more
    And I PUT the kept body to "/api/v1/config/slices/key_actions"
    Then the response status should be 202
    And the last operation eventually succeeds
    And room 2 should eventually be led by
      | key | gesture     | verb   |
      | 1   | short_press | toggle |
    And the house should eventually be led by
      | key | gesture     | verb       |
      | 4   | short_press | good_night |

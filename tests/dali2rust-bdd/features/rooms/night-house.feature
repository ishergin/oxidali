@stage-R20
Feature: Night — when it begins and ends in the whole house

  It is night in a room once the house has been dark for a few minutes late in
  the evening, and the keys then light the "night" column. Turning the night on
  or off speaks to no lamp. Lamp 1 answers at short address 0 and lamp 2 at 1,
  so 0064 is lamp 1 lit at 100 and 0003 is the same lamp lit at 3.

  Background:
    Given lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | -     |
    And key 1 leads room 1: toggle

  @id:NIGHT-001
  Scenario: Three minutes after the last lamp went out it is night, and the same key lights the night column
    Given it is 22:40 on a Wednesday
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"
    And the night of the house should say {"begun":null,"dark_since":"22:40","comes_at":"22:43"}
    Given the DALI mock transport trace is cleared
    When 120 s pass
    Then it should stay night nowhere for 1500 ms
    When 60 s pass
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":"22:43","by":"dark"},"until":"07:00","comes_at":null}
    And no lamp should be spoken to for 500 ms
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"

  @id:NIGHT-002
  Scenario: At night a key for the usual light gives it in its room, and the night goes on
    Given it is 23:30 on a Wednesday
    And key 2 leads room 1: usual_on
    And the night has begun in the house
    When key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    And it should be night everywhere
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0200, 0000"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"

  @id:NIGHT-003
  Scenario: The night waits as many dark minutes as the settings say
    Given it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100
    And the night is set to {"dark_minutes":10}
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40","comes_at":"22:50"}
    When 540 s pass
    Then it should stay night nowhere for 1500 ms
    When 60 s pass
    Then it should be night everywhere

  @id:NIGHT-004
  Scenario: At the latest hour the night comes with a lamp still lit, once nobody has touched a key for an hour
    Given it is 23:30 on a Wednesday
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    Given the DALI mock transport trace is cleared
    When it gets 00:59
    Then it should stay night nowhere for 1500 ms
    When it gets 01:00
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":"01:00","by":"late"},"dark_since":null}
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-005
  Scenario Outline: A key touched late puts the night off by the minutes the settings give the keys to rest
    Given it is 23:30 on a Wednesday
    And key 2 leads room 1: usual_on
    And another master has set lamp 1 to level 50
    And the night is set to {"quiet_minutes":<minutes>}
    When it gets 00:55
    And key 2 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"
    When it gets 01:00
    Then it should stay night nowhere for 1500 ms
    When it gets <comes>
    Then it should be night everywhere

    Examples:
      | minutes | comes |
      | 60      | 01:55 |
      | 10      | 01:05 |

  @id:NIGHT-006
  Scenario Outline: The night ends at the hour of its morning, and what is lit stays as it is
    Given it is 23:30 on a <evening>
    And the night has begun in the house
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"
    Given the DALI mock transport trace is cleared
    When it gets <before>
    Then it should stay night everywhere for 1500 ms
    When it gets <morning>
    Then it should be night nowhere
    And no lamp should be spoken to for 500 ms
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0000"

    Examples:
      | evening   | before | morning |
      | Wednesday | 06:59  | 07:00   |
      | Friday    | 08:59  | 09:00   |
      | Sunday    | 06:59  | 07:00   |

  @id:NIGHT-007
  Scenario: Light in the middle of the night does not end it, and the second walk is lit like the first
    Given it is 23:30 on a Wednesday
    And the night has begun in the house
    When it gets 02:10
    And key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003, 0000"
    When it gets 04:30
    Then it should stay night everywhere for 1500 ms
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003, 0000, 0003"

  @id:NIGHT-008
  Scenario: Light within the three minutes starts the count again
    Given it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 120 s pass
    And another master sets lamp 2 to level 80
    Then the night of the house should say {"dark_since":null}
    When another master sets lamp 2 to level 0
    Then the night of the house should say {"dark_since":"22:42","comes_at":"22:45"}
    When 120 s pass
    Then it should stay night nowhere for 1500 ms
    When 60 s pass
    Then it should be night everywhere

  @id:NIGHT-009
  Scenario: A house that went dark early in the evening has its usual light when somebody returns to it
    Given it is 21:00 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"21:00","comes_at":null}
    When it gets 23:30
    Then it should stay night nowhere for 1500 ms
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0064, 0250"

  @id:NIGHT-010
  Scenario: A house that went dark within the hour before the evening is at night from its start
    Given it is 21:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"21:40","comes_at":"22:30"}
    When it gets 22:29
    Then it should stay night nowhere for 1500 ms
    When it gets 22:30
    Then it should be night everywhere

  @id:NIGHT-011
  Scenario: A nightlight that is lit does not put the night off
    Given room 2 "Bedroom" is lit by
      | light  | usual | night | nightlight |
      | lamp 3 | 60    | 3     | yes        |
    And it is 22:40 on a Wednesday
    And another master has set lamps 1, 3 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-012
  Scenario: A lamp that does not answer does not put the night off
    Given it is 22:40 on a Wednesday
    And another master has set lamps 1, 2 to level 100
    And lamp 2 answers no more
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-013
  Scenario: A night ended at two comes back with the last lamp, and one ended at five does not until the evening
    Given it is 23:30 on a Wednesday
    And the night has begun in the house
    When it gets 02:00
    And I end the night in the house
    Then it should be night nowhere
    And the night should say {"house_ended":{"at":"02:00","by":"screen"}}
    When another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"02:00","comes_at":"02:03"}
    When 180 s pass
    Then it should be night everywhere
    When it gets 05:00
    And I end the night in the house
    Then it should be night nowhere
    And the night of the house should say {"usual_until_evening":true}
    When another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"05:00","comes_at":null}
    When 600 s pass
    Then it should stay night nowhere for 1500 ms
    When it gets 22:50
    Then it should stay night nowhere for 1500 ms
    When another master sets lamp 1 to level 100
    And another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:50"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-014
  Scenario: Midnight in the middle of the night neither ends it nor begins it again
    Given it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then the night of the house should say {"begun":{"at":"22:43","by":"dark"}}
    When it gets 00:01
    Then it should stay night everywhere for 1500 ms
    When it gets 01:01
    Then it should stay night everywhere for 1500 ms
    And the night of the house should say {"begun":{"at":"22:43","by":"dark"}}
    When it gets 07:00
    Then it should be night nowhere
    When it gets 08:00
    Then it should stay night nowhere for 1500 ms

  @id:NIGHT-015
  Scenario: Without the time the night comes only by hand, and the answer says that the clock is not set
    Given nobody tells the controller the time
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then it should stay night nowhere for 1500 ms
    When 36000 s pass
    Then it should stay night nowhere for 1500 ms
    And the night should say {"clock_is_set":false}
    And the night of the house should say {"until":null,"dark_since":null}
    When I begin the night in the house
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":null,"by":"screen"}}
    When key 1 is pressed
    Then the DALI mock transport forward trace should eventually be exactly "0003"
    When I end the night in the house
    Then it should be night nowhere

  @id:NIGHT-016
  Scenario: A clock that is set again neither skips the night nor repeats it
    Given it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night everywhere
    When it gets 01:59
    And the clock is set to 01:00 on a Thursday
    Then it should stay night everywhere for 1500 ms
    When the clock is set to 03:00 on a Thursday
    Then it should stay night everywhere for 1500 ms
    When the clock is set to 07:10 on a Thursday
    Then it should be night nowhere
    When the clock is set to 06:20 on a Thursday
    Then it should stay night nowhere for 1500 ms

  @id:NIGHT-019
  Scenario: The settings of the night are kept and read back
    Given in-memory slice persistence is enabled for the host stack
    When I set the night to {"not_before":"21:45","at_latest":"00:30","until_weekday":"06:30","until_weekend":"08:15","dark_minutes":5,"quiet_minutes":45,"asks_lamps":true}
    Then the response status should be 200
    And the answer should say {"clock_is_set":true,"everywhere":false,"rooms":[]}
    When I restart the host stack
    Then the settings of the night should say {"not_before":"21:45","at_latest":"00:30","until_weekday":"06:30","until_weekend":"08:15","dark_minutes":5,"quiet_minutes":45,"asks_lamps":true}

  @id:NIGHT-020
  Scenario Outline: A setting of the night outside its limits is refused by its name
    When I set the night to <settings>
    Then the response status should be 422
    And the answer should say {"field":"<field>"}
    And the settings of the night should say {"not_before":"22:30","at_latest":"01:00","dark_minutes":3,"quiet_minutes":60}

    Examples:
      | settings                                   | field         |
      | {"dark_minutes":null}                      | dark_minutes  |
      | {"dark_minutes":0}                         | dark_minutes  |
      | {"dark_minutes":31}                        | dark_minutes  |
      | {"quiet_minutes":9}                        | quiet_minutes |
      | {"quiet_minutes":241}                      | quiet_minutes |
      | {"not_before":"24:00"}                     | not_before    |
      | {"at_latest":"1:00"}                       | at_latest     |
      | {"asks_lamps":"yes"}                       | asks_lamps    |
      | {"not_before":"02:00","at_latest":"01:00"} | at_latest     |
      | {"until_weekend":"00:30"}                  | at_latest     |

  @id:NIGHT-021
  Scenario: Settings that somebody else has changed meanwhile are not overwritten
    When I set the night to {"dark_minutes":5}
    Then the response status should be 200
    When I set the night to {"dark_minutes":7,"revision":0}
    Then the response status should be 409
    And the answer should say {"error":"conflict","message":"night_stale_revision"}
    And the settings of the night should say {"dark_minutes":5}

  @id:NIGHT-023
  Scenario: A lamp in no room does not put the night off
    Given it is 22:40 on a Wednesday
    And another master has set lamps 1, 3 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night everywhere

  @id:NIGHT-024
  Scenario: The hours of the night go by the time of the place, not by that of Greenwich
    When I PUT JSON {"timezone":"CET-1CEST,M3.5.0/2,M10.5.0/3"} to "/api/v1/time"
    Then the response status should be 200
    Given it is 20:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40","comes_at":"22:43","until":"07:00"}
    When 180 s pass
    Then the night of the house should say {"begun":{"at":"22:43","by":"dark"}}
    When it gets 04:59
    Then it should stay night everywhere for 1500 ms
    When it gets 05:00
    Then it should be night nowhere

  @id:NIGHT-025
  Scenario: The night in which the clocks go back is an hour longer and begins once
    When I PUT JSON {"timezone":"CET-1CEST,M3.5.0/2,M10.5.0/3"} to "/api/v1/time"
    Then the response status should be 200
    Given it is 20:40 on the Saturday before the clocks go back
    And the night has begun in the house
    When it gets 00:59
    Then it should stay night everywhere for 1500 ms
    When it gets 01:01
    Then it should stay night everywhere for 1500 ms
    And the night of the house should say {"begun":{"at":"22:40","by":"screen"},"until":"09:00"}
    When it gets 07:59
    Then it should stay night everywhere for 1500 ms
    When it gets 08:00
    Then it should be night nowhere

  @id:NIGHT-026
  Scenario: A clock that jumps over the latest hour does not lose the night
    Given it is 22:31 on a Wednesday
    And another master has set lamp 1 to level 100
    When 3600 s pass
    Then it should stay night nowhere for 1500 ms
    When the clock is set to 01:20 on a Thursday
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":"01:20","by":"late"}}

  @id:NIGHT-027
  Scenario: Settings that are not whole, or that say more than there is, change nothing
    When I PUT JSON {"revision":0,"dark_minutes":5} to "/api/v1/night"
    Then the response status should be 422
    And the answer should say {"field":"not_before"}
    When I set the night to {"moon":true}
    Then the response status should be 400
    And the settings of the night should say {"dark_minutes":3}

  @id:NIGHT-028
  Scenario: Hours changed in the middle of a night neither bring back one that was ended nor lengthen one that runs
    Given it is 22:40 on a Wednesday
    And the night has begun in the house
    When I end the night in the house
    Then it should be night nowhere
    When I set the night to {"not_before":"23:30","at_latest":"01:00"}
    Then the response status should be 200
    When it gets 23:31
    Then it should stay night nowhere for 1500 ms
    When it gets 01:05
    Then it should stay night nowhere for 1500 ms
    When I begin the night in the house
    Then it should be night everywhere
    When it gets 06:50
    And I set the night to {"until_weekday":"06:45"}
    Then the response status should be 200
    And it should be night nowhere

  @id:NIGHT-029
  Scenario: A clock set back before the evening takes back a night that came by itself, and brings it in its time
    Given it is 22:40 on a Wednesday
    And another master has set lamp 1 to level 100
    When another master sets lamp 1 to level 0
    Then the night of the house should say {"dark_since":"22:40"}
    When 180 s pass
    Then it should be night everywhere
    When the clock is set to 22:10 on a Wednesday
    Then it should be night nowhere
    When it gets 22:29
    Then it should stay night nowhere for 1500 ms
    When it gets 22:30
    Then it should be night everywhere

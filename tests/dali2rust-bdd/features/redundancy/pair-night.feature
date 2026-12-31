@stage-R20
Feature: Redundancy — the night of a pair of controllers

  The controller that holds the bus decides when the night begins and ends. The
  other one is told of every change, and a controller that takes the bus back
  asks first. Key 1 of button 5 lights room 1, its column for the night is 3.

  Background:
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    And I save {"room":{"room_id":1,"verb":"toggle"}} to key 0 of button 5 for a short_press
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers

  @id:NIGHT-080
  Scenario: The primary dies at night, and it is night at the standby that takes the bus
    Given it is 23:30 on a Wednesday
    When I begin the night in the house
    And I turn to the standby
    Then it should be night everywhere
    When this controller loses power
    Then the standby should eventually be active
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 3
    When I turn to the standby
    Then it should stay night everywhere for 1500 ms

  @id:NIGHT-081
  Scenario Outline: A primary that takes the bus back goes on with what the standby has of the night
    Given it is <time> on a Wednesday
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I <does> the night in the house
    Then it should be night <place>
    When this controller is switched on again
    Then the standby should eventually be passive
    And it should be night <place>
    And it should stay night <place> for 3000 ms

    Examples:
      | time  | does  | place      |
      | 23:30 | begin | everywhere |
      | 02:00 | end   | nowhere    |

  @id:NIGHT-082
  Scenario: The standby says who decides instead of turning the night itself
    When I turn to the standby
    And I POST JSON {"scope":"house"} to "/api/v1/night/begin"
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    When I POST JSON {"scope":"house"} to "/api/v1/night/end"
    Then the response status should be 409
    When I set the night to {"dark_minutes":5}
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    And it should stay night nowhere for 1500 ms

  @id:NIGHT-083
  Scenario: The standby does not begin the night by its own clock
    Given it is 23:30 on a Wednesday
    When this controller leaves the network
    And it gets 01:00
    And I turn to the standby
    Then it should stay night nowhere for 3000 ms
    When this controller is back on the network
    Then it should be night everywhere within 45 s

  @id:NIGHT-084
  Scenario: Only the controller that holds the bus carries out the key of the night
    When I save {"room":{"room_id":null,"verb":"good_night"}} to key 1 of button 5 for a short_press
    Then the standby should eventually hold the configuration of this controller
    Given it is 23:30 on a Wednesday
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus reach level 100
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And it should be night everywhere
    And this controller has sent the lamp command "86 00" 1 time
    And the standby has sent the lamp command "86 00" 0 times
    When I turn to the standby
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":null,"by":"other_controller"}}

  @id:NIGHT-085
  Scenario: A standby that has not heard of the night since its start says so instead of telling that there is none
    Given it is 02:00 on a Wednesday
    And the night has begun in the house
    When this controller leaves the network
    And the standby loses power
    And the standby is switched on again
    And I turn to the standby
    Then the JSON pointer "/night" at "/api/v1/redundancy/night" should eventually be null
    And it should stay night nowhere for 3000 ms
    When this controller is back on the network
    Then it should be night everywhere within 45 s

  @id:NIGHT-086
  Scenario: A primary that comes back finds the night of the standby, and its rules do not hear it begin
    When I PUT JSON {"base_revision":0,"source":"rule \"lantern\" cooldown 0ms {\n  when night starts\n  do room(\"Hall\").on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    And the standby should eventually hold the configuration of this controller
    Given it is 23:30 on a Wednesday
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I begin the night in the house
    Then lamps 20 and 21 on this bus reach level 3
    And the standby has sent the lamp command "86 03" 1 time
    When this controller is switched on again
    Then the standby should eventually be passive
    And it should stay night everywhere for 3000 ms
    And this controller has sent the lamp command "86 03" 0 times

  @id:NIGHT-087
  Scenario: The rules of both controllers hear the night begin, and only the one that holds the bus lights a lamp
    When I PUT JSON {"base_revision":0,"source":"rule \"lantern\" cooldown 0ms {\n  when night starts\n  do room(\"Hall\").on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    And the standby should eventually hold the configuration of this controller
    Given it is 23:30 on a Wednesday
    When I begin the night in the house
    Then lamps 20 and 21 on this bus reach level 3
    And this controller has sent the lamp command "86 03" 1 time
    When I turn to the standby
    Then it should be night everywhere
    And the rule "lantern" eventually has fired 1 time
    And the standby has sent the lamp command "86 03" 0 times

  @id:NIGHT-090
  Scenario: A controller that takes the bus back knows that everybody has left
    When I save {"action":{"kind":"all_off"}} to key 1 of button 5 for a short_press
    Then the standby should eventually hold the configuration of this controller
    When this controller loses power
    Then the standby should eventually be active
    When a person holds key 2 of button 5 for 200 ms
    And I turn to the standby
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "true"
    When this controller is switched on again
    Then the standby should eventually be passive
    When I turn to this controller
    Then the JSON pointer "/everybody_left" at "/api/v1/night" should eventually be "true"

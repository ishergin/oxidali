@stage-R20
Feature: Night — the switch in Home Assistant

  The night of the whole house is one switch of the controller's device. It is on
  while it is night in every room, and turning it is a good night or a good
  morning of the house. A house without rooms has no night and no switch.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 3 and a panel are on the line
    And another master has set lamps 1, 2, 3 to level 0
    And it is 23:30 on a Wednesday

  @id:NIGHT-064
  Scenario: The switch follows the night of the house, and one room at night does not turn it on
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bedroom" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | 2     |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then the MQTT payload on "homeassistant/switch/ctl1/night/config" should eventually have string field "command_topic" = "dali/ctl1/house/night/set"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    When I begin the night in the house
    Then MQTT should have a retained "ON" on "dali/ctl1/house/night/state"
    When I end the night in room 2
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    And it should be night in room 1

  @id:NIGHT-065
  Scenario: Home Assistant begins and ends the night of the house, and no lamp is spoken to
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    When a broker client publishes "ON" on "dali/ctl1/house/night/set"
    Then it should be night everywhere
    And the night of the house should say {"begun":{"at":"23:30","by":"home_assistant"}}
    And MQTT should have a retained "ON" on "dali/ctl1/house/night/state"
    When a broker client publishes "OFF" on "dali/ctl1/house/night/set"
    Then it should be night nowhere
    And MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    And no lamp should be spoken to for 500 ms

  @id:NIGHT-066
  Scenario Outline: A word the switch does not know leaves the night as it is
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    When a broker client publishes "<word>" on "dali/ctl1/house/night/set"
    Then it should stay night nowhere for 800 ms
    When I begin the night in the house
    And a broker client publishes "<word>" on "dali/ctl1/house/night/set"
    Then it should stay night everywhere for 800 ms

    Examples:
      | word |
      | dusk |
      | on   |
      | 1    |

  @id:NIGHT-067
  Scenario: The switch comes with the first room and goes with the last one
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "" on "homeassistant/switch/ctl1/night/config"
    When a broker client publishes "ON" on "dali/ctl1/house/night/set"
    Then it should stay night nowhere for 800 ms
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    Then the MQTT payload on "homeassistant/switch/ctl1/night/config" should eventually have string field "name" = "Night"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    When I delete room 1
    Then MQTT should have a retained "" on "homeassistant/switch/ctl1/night/config"
    And MQTT should have a retained "" on "dali/ctl1/house/night/state"

  @id:NIGHT-068
  Scenario: A controller switched on again announces its switch without taking it away first
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    When I restart the host stack
    Then the MQTT payload on "homeassistant/switch/ctl1/night/config" should eventually have string field "name" = "Night"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    And MQTT should have exactly 1 publish on "homeassistant/switch/ctl1/night/config"

  @id:NIGHT-069
  Scenario: A night that began while the broker was away is on the switch once the broker is back
    Given room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/night/state"
    When the MQTT broker drops the session and refuses new ones
    And I begin the night in the house
    Then it should be night everywhere
    When the MQTT broker accepts sessions again
    Then the JSON pointer "/mqtt/connected" at "/api/v1/stats" should eventually be "true"
    And MQTT should have a retained "ON" on "dali/ctl1/house/night/state"

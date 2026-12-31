@stage-R20
Feature: Master switches — a switch of each one in Home Assistant

  Every master switch is a switch of the controller's device under its own name.
  It is on while any light of its list that it lights burns. Turning it on lights
  the rows from the bottom to the top by the table, turning it off puts them out
  from the top to the bottom, with the pauses of the list. Unlike a key, the same
  word said twice never turns back.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 3 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And another master has set lamps 1, 2, 3 to level 0

  @id:MASTER-085
  Scenario: Every master switch is a switch with its own name that follows its lamps
    Given master 1 "Floor" is
      | row    |
      | room 1 |
      | room 2 |
    And master 2 "Garden" is
      | row    |
      | lamp 3 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "name" = "Floor"
    And the MQTT payload on "homeassistant/switch/ctl1/master_2/config" should eventually have string field "name" = "Garden"
    And the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "command_topic" = "dali/ctl1/house/master_1/set"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_2/state"
    Given another master has set lamp 2 to level 100
    Then MQTT should have a retained "ON" on "dali/ctl1/house/master_1/state"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_2/state"
    Given another master has set lamp 2 to level 0
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"

  @id:MASTER-086
  Scenario: Home Assistant lights the list from the bottom and puts it out from the top
    Given master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"
    When a broker client publishes "ON" on "dali/ctl1/house/master_1/set"
    Then the lamps should be told "0250" and nothing more
    And MQTT should have a retained "ON" on "dali/ctl1/house/master_1/state"
    When 30 s pass
    Then the lamps should be told "0250, 0064" and nothing more
    When a broker client publishes "OFF" on "dali/ctl1/house/master_1/set"
    Then the lamps should be told "0250, 0064, 0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0250, 0064, 0000, 0200" and nothing more
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"

  @id:MASTER-087
  Scenario: The same word said twice on the way changes nothing
    Given another master has set lamps 1, 2 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "ON" on "dali/ctl1/house/master_1/state"
    When a broker client publishes "OFF" on "dali/ctl1/house/master_1/set"
    Then the lamps should be told "0000" and nothing more
    When a broker client publishes "OFF" on "dali/ctl1/house/master_1/set"
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more

  @id:MASTER-088
  Scenario Outline: A word or a number nobody knows moves no lamp
    Given master 1 "Floor" is
      | row    |
      | room 1 |
      | room 2 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"
    When a broker client publishes "<word>" on "dali/ctl1/house/<topic>/set"
    Then no lamp should be spoken to for 800 ms

    Examples:
      | topic    | word   |
      | master_1 | toggle |
      | master_1 | on     |
      | master_2 | ON     |
      | master_9 | ON     |

  @id:MASTER-089
  Scenario: The switch takes a new name, goes with its list and comes back with another one
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "name" = "Floor"
    When I change master 1 to {"name":"First floor"}
    Then the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "name" = "First floor"
    When I delete master 1
    Then MQTT should have a retained "" on "homeassistant/switch/ctl1/master_1/config"
    And MQTT should have a retained "" on "dali/ctl1/house/master_1/state"
    Given master 1 "Garden" is
      | row    |
      | lamp 3 |
    Then the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "name" = "Garden"
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"

  @id:MASTER-090
  Scenario: A list put out while the broker was away is off once the broker is back
    Given another master has set lamps 1, 2 to level 200
    And master 1 "Floor" is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: toggle
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "ON" on "dali/ctl1/house/master_1/state"
    When the MQTT broker drops the session and refuses new ones
    And key 1 is pressed
    And the MQTT broker accepts sessions again
    Then the lamps should be told "0000, 0200" and nothing more
    And MQTT should have a retained "OFF" on "dali/ctl1/house/master_1/state"

  @id:MASTER-091
  Scenario: A controller switched on again announces its switches without taking them away first
    Given master 1 "Floor" is
      | row    |
      | room 1 |
    And the Home Assistant bridge is enabled with controller id "ctl1"
    When I restart the host stack
    Then the MQTT payload on "homeassistant/switch/ctl1/master_1/config" should eventually have string field "name" = "Floor"
    And MQTT should have exactly 1 publish on "homeassistant/switch/ctl1/master_1/config"

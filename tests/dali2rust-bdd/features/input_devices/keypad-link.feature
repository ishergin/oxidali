@stage-R18
Feature: A DB4B button can find a running controller, and the controller knows the button is there

  A press sends an event, and the controller acts on it. The button then asks a
  device group that holds only controllers whether an application controller is
  enabled, and acts itself only when nobody answers. The controller has to be a
  member of that group. Apart from that it asks every button for its status now
  and then, so the screen can say it answers.

  @id:KEYPAD-010
  Scenario: After a scan group 31 is proved empty and the button alone is asked for its status, once, with polling off
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the 24-bit frames after the scan should be exactly "BF FE 30, BF FE 30, 0B FE 30" at priority 5 and no more for 2000 ms

  @id:KEYPAD-011
  Scenario: A restarted controller asks a button it knows once, without a scan
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I restart the host stack
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30"
    And the mock transport 24-bit trace should stay exactly "0B FE 30" for 2000 ms
    And the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 31

  @id:KEYPAD-012
  Scenario: A controller that finds a button joins the device group its buttons ask
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 31
    And the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31

  @id:KEYPAD-013
  Scenario: An answering button is shown as present with its application controller enabled
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the WebSocket client should receive a "ButtonPresenceChangedEvent" frame on channel "input" whose payload "link" is "present"
    And the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    And the JSON pointer "/presence/fallback_armed" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "true"
    And the JSON pointer "/input_devices/0/link" at "/api/v1/adapters/0/input-devices" should eventually be "present"

  @id:KEYPAD-014
  Scenario: A button that is gone is reported after three unanswered queries
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    When the button at address 5 stops answering
    And I restart the host stack
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "not_answering"
    And the mock transport 24-bit trace should stay exactly "0B FE 30, 0B FE 30, 0B FE 30" for 2000 ms

  @id:KEYPAD-015
  Scenario: A button that may not send commands is present and says so
    Given a DB4B button with its application controller disabled answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    And the JSON pointer "/presence/fallback_armed" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "false"

  @id:KEYPAD-016
  Scenario: A passive controller asks no button, and asks at once when it takes the bus
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    Given this controller has stood down
    Then the JSON pointer "/presence/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "standby"
    When I restart the host stack
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "paused"
    And the mock transport 24-bit trace should stay exactly "" for 2000 ms
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30"

  @id:KEYPAD-017
  Scenario: Quiescent mode pauses the queries, and its end asks the button at once
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    When another controller sends START QUIESCENT MODE to every unit
    Then the JSON pointer "/presence/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "quiescent_mode"
    When the mock transport 24-bit trace is cleared
    And another controller sends STOP QUIESCENT MODE to every unit
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30"

  @id:KEYPAD-018
  Scenario: A group that already has a device in it is left alone, and the next free one is taken
    Given a DB4B button answers at control-device address 5
    And a foreign control device answers in device group 31
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the 24-bit frames after the scan should be exactly "BF FE 30, BD FE 30, BD FE 30, 0B FE 30" at priority 5 and no more for 2000 ms
    And the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 30
    And the JSON pointer "/device_groups/0" at "/api/v1/settings/dali" should eventually be 30

  @id:KEYPAD-019
  Scenario: Another controller's REMOVE FROM DEVICE GROUPS does not take the controller out of the group its buttons ask
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/set_by/device_groups" at "/api/v1/settings/dali" should eventually be "controller"
    When a 24-bit frame C1 31 01 is observed on the bus
    And a 24-bit frame C1 32 80 is observed on the bus
    And a 24-bit frame FF FE 19 is observed on the bus
    And a 24-bit frame FF FE 19 is observed on the bus
    Then the JSON pointer "/set_by/device_groups" at "/api/v1/settings/dali" should eventually be "wire"
    And the JSON pointer "/device_groups/1" at "/api/v1/settings/dali" should eventually be 15
    When a 24-bit frame C1 31 00 is observed on the bus
    And a 24-bit frame C1 32 80 is observed on the bus
    And a 24-bit frame FF FE 1C is observed on the bus
    And a 24-bit frame FF FE 1C is observed on the bus
    Then the JSON pointer "/set_by/device_groups" at "/api/v1/settings/dali" should eventually be "controller"
    And the JSON pointer "/device_groups/1" at "/api/v1/settings/dali" should eventually be 15
    And the JSON pointer "/device_groups/2" at "/api/v1/settings/dali" should eventually be 31

  @id:KEYPAD-020
  Scenario: A disabled adapter pauses the queries, and its return asks the button at once
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    When I PATCH JSON {"enabled":false} to "/api/v1/adapters/0"
    Then the JSON pointer "/presence/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "adapter_disabled"
    And the JSON pointer "/input_devices/0/link" at "/api/v1/adapters/0/input-devices" should eventually be "paused"
    When the mock transport 24-bit trace is cleared
    And I PATCH JSON {"enabled":true} to "/api/v1/adapters/0"
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30"
    And the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"

  @id:KEYPAD-021
  Scenario: A repeated scan asks a button the controller already knows at once
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    When the mock transport 24-bit trace is cleared
    And input devices are scanned on adapter 0 and the scan succeeds
    Then the 24-bit frames after the scan should be exactly "0B FE 30" at priority 5 and no more for 2000 ms

@stage-R18 @wip
Feature: A DB4B button can find a running controller, and the controller knows the button is there

  A press sends an event, and the controller acts on it. The button then asks a
  device group that holds only controllers whether an application controller is
  enabled, and acts itself only when nobody answers. The controller has to be a
  member of that group. Apart from that it asks every button for its status now
  and then, so the screen can say it answers.

  @id:KEYPAD-010
  Scenario: After a scan the button alone is asked for its status, once, with polling off
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then after the scan only button 5 should be asked for its status, 1 time at priority 5 and no more for 2000 ms

  @id:KEYPAD-011
  Scenario: A restarted controller asks a button it knows once, without a scan
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    When I restart the host stack
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30"
    And the mock transport 24-bit trace should stay exactly "0B FE 30" for 2000 ms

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
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    Given this controller has stood down
    Then the JSON pointer "/presence/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "standby"
    When the mock transport 24-bit trace is cleared
    Then the mock transport 24-bit trace should stay exactly "" for 2000 ms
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

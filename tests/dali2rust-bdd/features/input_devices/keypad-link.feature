@stage-R18 @wip
Feature: The controller keeps every DB4B button in normal mode by asking it for its status

  The button drives lamps by itself once nobody has sent it an addressed query
  for its loss timeout, and hands them back after its number of return queries.

  @id:KEYPAD-010
  Scenario: After a scan the button alone is asked until it hands the lamps back, with polling off
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then after the scan only button 5 should be asked for its status, 2 times at priority 5 and no more for 2000 ms

  @id:KEYPAD-011
  Scenario: A restarted controller asks as many times as the button wants before it returns
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5 with a loss timeout of 30 s and 3 return queries
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    When I restart the host stack
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30, 0B FE 30, 0B FE 30"
    And the mock transport 24-bit trace should stay exactly "0B FE 30, 0B FE 30, 0B FE 30" for 2000 ms

  @id:KEYPAD-012
  Scenario: A button that answers is asked again once in a third of its loss timeout
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5 with a loss timeout of 10 s and 2 return queries
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    When I restart the host stack
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30, 0B FE 30"
    And the mock transport 24-bit trace should stay exactly "0B FE 30, 0B FE 30" for 2000 ms
    And the mock transport 24-bit trace should be exactly "0B FE 30, 0B FE 30, 0B FE 30" within 2500 ms

  @id:KEYPAD-013
  Scenario: An answering button is shown with the controller and its fallback armed
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/supervision/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "with_controller"
    And the JSON pointer "/supervision/fallback_armed" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "true"
    And the JSON pointer "/supervision/loss_timeout_s" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 30
    And the JSON pointer "/input_devices/0/link" at "/api/v1/adapters/0/input-devices" should eventually be "with_controller"

  @id:KEYPAD-014
  Scenario: A button that falls silent is reported after three unanswered queries, and again when it is back
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    And a DB4B button answers at control-device address 5 with a loss timeout of 10 s and 2 return queries
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the WebSocket client should receive a "ButtonLinkChangedEvent" frame on channel "input" whose payload "link" is "with_controller"
    When the button at address 5 stops answering
    Then the WebSocket client should receive a "ButtonLinkChangedEvent" frame on channel "input" whose payload "link" is "not_answering"
    And the JSON pointer "/supervision/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "not_answering"
    When a DB4B button answers at control-device address 5 with a loss timeout of 10 s and 2 return queries
    Then the WebSocket client should receive a "ButtonLinkChangedEvent" frame on channel "input" whose payload "link" is "with_controller"

  @id:KEYPAD-015
  Scenario: A button whose fallback is switched off is still asked and says so
    Given a DB4B button with its application controller disabled answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/supervision/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "with_controller"
    And the JSON pointer "/supervision/fallback_armed" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "false"

  @id:KEYPAD-016
  Scenario: A passive controller asks no button, and asks at once when it takes the bus
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/product" at "/api/v1/adapters/0/input-devices/5" should eventually be "db4b"
    Given this controller has stood down
    Then the JSON pointer "/supervision/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "standby"
    When the mock transport 24-bit trace is cleared
    Then the mock transport 24-bit trace should stay exactly "" for 2000 ms
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30, 0B FE 30"

  @id:KEYPAD-017
  Scenario: Quiescent mode pauses the queries, and its end sends the button its return queries
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/supervision/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "with_controller"
    When another controller sends START QUIESCENT MODE to every unit
    Then the JSON pointer "/supervision/paused_by" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "quiescent_mode"
    When the mock transport 24-bit trace is cleared
    And another controller sends STOP QUIESCENT MODE to every unit
    Then the mock transport 24-bit trace should eventually be exactly "0B FE 30, 0B FE 30"

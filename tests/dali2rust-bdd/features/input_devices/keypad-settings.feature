@stage-R18
Feature: The controller keeps a copy of a DB4B button's settings

  A button acts by itself when no controller answers, from a record in its own
  memory bank. The controller reads that record, believes it only when the
  header before and after it agrees and the checksum fits, and shows what the
  button would do. It never guesses: before a reading there is nothing to show.

  @id:KEYPAD-030
  Scenario: Reading the settings on request shows what the button does by itself
    Given a DB4B button that toggles lamp group 3 by itself answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 200
    And the JSON pointer "/generation" should be 7
    And the JSON pointer "/read_at_ms" should be a count
    And the JSON pointer "/settings/port_mode" should be "four_keys"
    And the JSON pointer "/settings/indicators_fitted" should be true
    And the JSON pointer "/settings/controllers_group" should be 31
    And the JSON pointer "/settings/actions/0/instance" should be 0
    And the JSON pointer "/settings/actions/0/gesture" should be "short_press"
    And the JSON pointer "/settings/actions/0/condition/kind" should be "lamp"
    And the JSON pointer "/settings/actions/0/condition/target/address" should be 3
    And the JSON pointer "/settings/actions/0/lit/0/command" should be "off"
    And the JSON pointer "/settings/actions/0/dark/0/command" should be "level"
    And the JSON pointer "/settings/actions/0/dark/0/level" should be 200
    And the JSON pointer "/settings/actions/1" should be absent

  @id:KEYPAD-031
  Scenario: Settings nobody has read are shown as unread, and an ordinary panel has none
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 200
    And the JSON pointer "/read_at_ms" should be null
    And the JSON pointer "/settings" should be null
    When I send a GET request to "/api/v1/adapters/0/input-devices/3/button/settings"
    Then the response status should be 404
    And the JSON pointer "/error" should be "not_a_button"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/3/button/settings/refresh"
    Then the response status should be 404
    And the JSON pointer "/error" should be "not_a_button"

  @id:KEYPAD-032
  Scenario: Settings that did not change cost only their header, and changed ones are read again
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When the mock transport 24-bit trace is cleared
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the button at address 5 should have been read 8 locations since then
    When another tool sets the button at address 5 up for a knob
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 8
    And the JSON pointer "/settings/port_mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "encoder_and_two_keys"
    And the JSON pointer "/port_mode" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "encoder_and_two_keys"

  @id:KEYPAD-033
  Scenario: The copy of the settings survives a restart
    Given in-memory slice persistence is enabled for the host stack
    And a DB4B button that toggles lamp group 3 by itself answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 7
    When I restart the host stack
    Then the JSON pointer "/settings/actions/0/gesture" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "short_press"

  @id:KEYPAD-034
  Scenario: A screen hears that the settings changed
    Given a DB4B button that toggles lamp group 3 by itself answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And another tool sets the button at address 5 up for a knob
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the WebSocket client should receive a "InputDeviceChangedEvent" frame on channel "input"

  @id:KEYPAD-035
  Scenario: Settings another tool is writing are not taken for the button's own
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And another tool is writing the settings of the button at address 5
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually fails
    And the operation error message should be "button_record_in_change"
    And the JSON pointer "/settings" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be null

@stage-R18
Feature: A burnt button is replaced only when it is certain which one goes and which one comes

  @id:KEYPAD-072
  Scenario: A button that still answers keeps its place, and the new one is not touched
    Given a DB4B button answers at control-device address 5
    And a DB4B button with another serial number answers at control-device address 6
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When the mock transport 24-bit trace is cleared
    And I POST JSON {"new_short_address":6} to "/api/v1/adapters/0/input-devices/5/button/replace"
    Then the last operation eventually fails
    And the operation error message should be "button_still_answers"
    And the mock transport should have sent no 24-bit frames to control-device address 6
    And the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "DB4B030405060708"

  @id:KEYPAD-073
  Scenario Outline: A replacement that names no new button is refused before the wire
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON <body> to "/api/v1/adapters/0/input-devices/<short>/button/replace"
    Then the response status should be <status>
    And the JSON error should be "<error>"
    And the mock transport should have sent no 24-bit frames

    Examples:
      | short | body                                | status | error         |
      | 5     | {}                                  | 400    | invalid_json  |
      | 5     | {"new_short_address":6,"name":"x"}  | 400    | unknown_field |
      | 5     | {"new_short_address":5}             | 422    | invalid_value |
      | 5     | {"new_short_address":64}            | 422    | invalid_value |
      | 3     | {"new_short_address":5}             | 404    | not_a_button  |

  @id:KEYPAD-074
  Scenario: A button whose settings were never read cannot hand them over
    Given a DB4B button answers at control-device address 5
    And a DB4B button with another serial number answers at control-device address 6
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {"new_short_address":6} to "/api/v1/adapters/0/input-devices/5/button/replace"
    Then the response status should be 409
    And the JSON pointer "/message" should be "settings_not_read"

  @id:KEYPAD-076
  Scenario: An ordinary panel does not take the place of a DB4B button
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {"new_short_address":3} to "/api/v1/adapters/0/input-devices/5/button/replace"
    Then the response status should be 409
    And the JSON pointer "/message" should be "replacement_not_a_button"

  @id:KEYPAD-075
  Scenario Outline: A factory reset takes no body and is only for a DB4B button
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON <body> to "/api/v1/adapters/0/input-devices/<short>/button/factory-reset"
    Then the response status should be <status>
    And the JSON error should be "<error>"
    And the mock transport should have sent no 24-bit frames

    Examples:
      | short | body           | status | error         |
      | 5     | {"force":true} | 400    | unknown_field |
      | 3     | {}             | 404    | not_a_button  |

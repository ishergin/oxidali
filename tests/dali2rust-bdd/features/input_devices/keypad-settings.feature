@stage-R18
Feature: The controller keeps a copy of a DB4B button's settings

  A button acts by itself when no controller answers, from a record in its own
  memory bank. The controller reads that record, believes it only when the
  header before and after it agrees and the checksum fits, and shows what the
  button would do. It never guesses: before a reading there is nothing to show.
  Saving writes only over the settings the operator saw, and a scan writes nothing.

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
  Scenario: Settings that did not change cost only the identity of the button and their header, and changed ones are read again
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When the mock transport 24-bit trace is cleared
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the button at address 5 should have been read 26 locations since then
    When another tool sets the button at address 5 up for a knob
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 8
    And the JSON pointer "/settings/port_mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "encoder_and_two_keys"
    And the JSON pointer "/port_mode" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "encoder_and_two_keys"

  @id:KEYPAD-147
  Scenario: Reading a button is a reading and not a write that has to settle
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the response status should be 202
    And the JSON pointer "/type" should be "memory_bank_read"
    And the last operation eventually succeeds within the full-segment budget
    When I send a GET request to "/api/v1/adapters/0/input-devices/5"
    Then the JSON pointer "/nvm_settling_until_ms" should be null
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/statistics/refresh"
    Then the response status should be 202
    And the JSON pointer "/type" should be "memory_bank_read"
    And the last operation eventually succeeds within the full-segment budget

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

  @id:KEYPAD-036
  Scenario: Saving puts the new settings in force in the button, gives it the controllers' group and sets its events up
    Given a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    And the keys of the button at address 5 have event scheme 0
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 202
    And the JSON pointer "/type" should be "config_write"
    And the last operation eventually succeeds within the full-segment budget
    And the button at address 5 should hold generation 8, toggle lamp group 3 by itself and be locked
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 8
    And the JSON pointer "/settings/controllers_group" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 31
    And the JSON pointer "/settings/actions/0/dark/0/level" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 200
    And the JSON pointer "/instances/3/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be 2

  @id:KEYPAD-037
  Scenario: Settings another tool changed meanwhile are not overwritten
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When another tool sets the button at address 5 up for a knob
    And I PUT JSON {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 202
    And the last operation eventually fails within the full-segment budget
    And the operation error message should be "settings_changed"
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 8
    And the JSON pointer "/settings/port_mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "encoder_and_two_keys"

  @id:KEYPAD-038
  Scenario Outline: Settings a button could not hold are refused by the name of the field, before the wire
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON <body> to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 422
    And the JSON pointer "/error" should be "invalid_value"
    And the JSON pointer "/message" should be "<field>"

    Examples:
      | body | field |
      | {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":300}]}]}} | settings.actions[0].dark[0].level |
      | {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":3,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} | settings.transitions_per_detent |
      | {"base_generation":70000,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} | base_generation |

  @id:KEYPAD-039
  Scenario: Settings nobody has read cannot be saved, and an ordinary panel has none to save
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PUT JSON {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the response status should be 409
    And the JSON pointer "/message" should be "settings_not_read"
    When I PUT JSON {"base_generation":7,"settings":{"port_mode":"four_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":0,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} to "/api/v1/adapters/0/input-devices/3/button/settings"
    Then the response status should be 404
    And the JSON pointer "/error" should be "not_a_button"

  @id:KEYPAD-040
  Scenario: Another port mode lists the keys anew, sets their events up and switches off the rules of this button only
    Given a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    And an ordinary panel answers at control-device address 3
    When input devices are scanned on adapter 0 and the scan succeeds
    And I PUT JSON {"base_revision":0,"source":"rule \"key\" {\n  when input(dev=5, inst=0) is short_press\n  do broadcast.off()\n}\nrule \"other\" {\n  when input(dev=3, inst=0) is short_press\n  do broadcast.off()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"base_generation":7,"settings":{"port_mode":"encoder_and_two_keys","indicators_fitted":true,"controllers_group":null,"encoder_reversed":false,"transitions_per_detent":4,"actions":[{"instance":1,"gesture":"short_press","repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[{"command":"level","target":{"scope":"group","address":3},"level":200}]}]}} to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/port_mode" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "encoder_and_two_keys"
    And the JSON pointer "/instances/0/instance_type" at "/api/v1/adapters/0/input-devices/5" should eventually be 2
    And the JSON pointer "/instances/0/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be 2
    And the JSON pointer "/instances/2/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be 2
    When I send a GET request to "/api/v1/adapters/0/input-devices/5"
    Then the JSON pointer "/instances/3" should be absent
    When I send a GET request to "/api/v1/rules?format=json"
    Then the JSON pointer "/rules/rules/0/enabled" should be false
    And the JSON pointer "/rules/rules/1/enabled" should be true

  @id:KEYPAD-041
  Scenario: A scan changes nothing in a button, and Set up events gives every key scheme 2
    Given a DB4B button answers at control-device address 5
    And the keys of the button at address 5 have event scheme 0
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the mock transport 24-bit trace should not include "0B 00 67"
    And the JSON pointer "/instances/0/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be null
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the response status should be 202
    And the JSON pointer "/type" should be "config_write"
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/instances/0/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be 2
    And the JSON pointer "/instances/3/event_scheme/value" at "/api/v1/adapters/0/input-devices/5" should eventually be 2

  @id:KEYPAD-042
  Scenario: Set up events writes the scheme of a key that has another and tells when the key kept it
    Given a DB4B button answers at control-device address 5
    And the instances of the button at address 5 report event scheme 0
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually fails
    And the mock transport 24-bit trace should include "C1 30 02"
    And the mock transport 24-bit trace should include "0B 00 67"

  @id:KEYPAD-138
  Scenario: A button with older firmware is said to have no counters, and nothing else changes
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/statistics/refresh"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/supported" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be "false"
    And the JSON pointer "/read_at_ms" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0
    And the JSON pointer "/counted_s" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    And the JSON pointer "/counting_since_ms" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    And the JSON pointer "/counters" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    And the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"

  @id:KEYPAD-139
  Scenario Outline: Counters are asked only of a button and only with an empty request
    Given an ordinary panel answers at control-device address 3
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And the mock transport 24-bit trace is cleared
    And I POST JSON <body> to "/api/v1/adapters/0/input-devices/<short>/button/statistics/refresh"
    Then the response status should be <status>
    And the JSON error should be "<error>"
    And the mock transport should have sent no 24-bit frames

    Examples:
      | short | body           | status | error                  |
      | 5     | {"force":true} | 400    | unknown_field          |
      | 3     | {}             | 404    | not_a_button           |
      | 7     | {}             | 404    | input_device_not_found |

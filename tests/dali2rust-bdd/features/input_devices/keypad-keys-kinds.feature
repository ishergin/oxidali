@stage-R18
Feature: What only the controller can do with a key, and what a button cannot hold

  A light that goes out by itself, a night level and scenes in turn need a clock or
  a memory the button does not have, so they run in the controller. A save that
  stopped half-way says which half is missing and is finished by the same request.

  @id:KEYPAD-080
  Scenario: A press lights the lamp and the controller puts it out after the time asked for
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"on_then_off","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128,"seconds":1}} to key 0 of button 5 for a short_press
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080, 0000"

  @id:KEYPAD-081
  Scenario Outline: The same press has the night level inside the night hours and the day level outside them
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"night","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":200,"night_level":40,"from":"22:00","to":"07:00"}} to key 0 of button 5 for a short_press
    Given virtual lamp 1 has been switched off
    And the controller clock reads <minute> minutes past midnight
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "<frame>"

    Examples:
      | minute | frame |
      | 600    | 00C8  |
      | 1320   | 0028  |
      | 419    | 0028  |
      | 420    | 00C8  |

  @id:KEYPAD-082
  Scenario: Every press calls the next scene and after the last one the first again
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"next_scene","targets":[{"scope":"group","adapter_id":0,"id":3}],"scenes":[4,9]}} to key 0 of button 5 for a short_press
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8714"
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8714, 8719"
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8714, 8719, 8714"

  @id:KEYPAD-083
  Scenario: An action whose event was not set up is kept, says so, and the same request finishes it
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually fails within the full-segment budget
    And the operation error message should be "button_events_not_set_up"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "false"
    Given the keys at address 5 send every event with their address
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"

  @id:KEYPAD-084
  Scenario: A list of the button's own that does not fit into its record is refused before the wire
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}]}}} to key 0 of button 5 for a short_press
    And I save {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}]}}} to key 1 of button 5 for a short_press
    And I save {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}]}}} to key 2 of button 5 for a short_press
    And I save {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}]}}} to key 3 of button 5 for a short_press
    Given the DALI mock transport trace is cleared
    And the mock transport 24-bit trace is cleared
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"group","address":3}},"lit":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":100},{"command":"level","target":{"scope":"short","address":1},"level":101},{"command":"level","target":{"scope":"short","address":2},"level":102},{"command":"level","target":{"scope":"short","address":3},"level":103},{"command":"level","target":{"scope":"short","address":4},"level":104},{"command":"level","target":{"scope":"short","address":5},"level":105},{"command":"level","target":{"scope":"short","address":6},"level":106},{"command":"level","target":{"scope":"short","address":7},"level":107}]}}} to "/api/v1/adapters/0/input-devices/5/keys/0/double_press"
    Then the response status should be 422
    And the JSON pointer "/error" should be "button_record_full"
    And the JSON pointer "/message" should be "without_controller"
    And nothing should be sent to the lamps or the input devices for 300 ms
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys"
    Then the JSON pointer "/keys/3/instance" should be 3
    And the JSON pointer "/keys/4" should be absent

  @id:KEYPAD-085
  Scenario: A button wired another way has other keys, and the actions of the old ones are gone
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 1 of button 5 for a short_press
    And another tool sets the button at address 5 up for a knob
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/port_mode" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "encoder_and_two_keys"
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys"
    Then the JSON pointer "/keys/0/instance" should be 1
    And the JSON pointer "/keys/0/action" should be null
    And the JSON pointer "/keys/0/without_controller/action/condition/target/address" should be 3
    And the JSON pointer "/keys/1" should be absent
    Given the DALI mock transport trace is cleared
    And the mock transport 24-bit trace is cleared
    When a 24-bit input event frame 0A 84 02 is observed on the bus
    Then nothing should be sent to the lamps or the input devices for 800 ms

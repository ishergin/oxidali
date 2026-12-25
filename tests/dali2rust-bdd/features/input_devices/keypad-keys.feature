@stage-R18
Feature: The controller runs the action of a key and gives the button its own part

  An action belongs to a key and a gesture. While the controller is alive the
  button only sends its event and the controller does the rest, on lamps of any
  kind it knows. Saving an action also puts what the button does without a
  controller into the button and sets the event up, and nothing is kept when the
  button refuses. A standard Part 301 button gets the same actions without the
  part of its own.

  @id:KEYPAD-050
  Scenario Outline: A press runs the saved action as exactly the frames of its commands
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":<action>} to key 0 of button 5 for a short_press
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "<frames>"
    And the first forward frame should be sent at priority 2

    Examples:
      | action | frames |
      | {"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128} | 0080 |
      | {"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1},{"scope":"group","adapter_id":0,"id":3}],"level":200} | 00C8, 86C8 |
      | {"kind":"off","targets":[{"scope":"broadcast","adapter_id":0}]} | FE00 |
      | {"kind":"scene","targets":[{"scope":"group","adapter_id":0,"id":3}],"scene":4} | 8714 |
      | {"kind":"temperature","targets":[{"scope":"group","adapter_id":0,"id":3}],"kelvin":3000,"level":100} | A34D, C301, C108, 87E7, 8664 |
      | {"kind":"colour","targets":[{"scope":"group","adapter_id":0,"id":3}],"rgb":[255,0,0],"level":null} | A3FE, C300, C500, C108, 87EB, A300, C300, C500, C108, 87EC, C108, 87E2 |
      | {"kind":"all_off"} | FE00, FE00 |
      | {"kind":"commands","depends_on":null,"lit":[{"command":"step_up","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"on_and_step_up","target":{"scope":"group","adapter_id":0,"id":3}},{"command":"step_down_and_off","target":{"scope":"broadcast","adapter_id":0}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}}],"dark":[],"repeats":false} | 0103, 8708, FF07, 0105 |

  @id:KEYPAD-051
  Scenario: A toggle of a lamp whose state is known asks the registry and not the lamp, and a second press switches off
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080, 0000"

  @id:KEYPAD-052
  Scenario: A saved action is in the button as its own part, ready to run and shown with its text
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys"
    Then the response status should be 200
    And the JSON pointer "/keys/0/instance" should be 0
    And the JSON pointer "/keys/0/gesture" should be "short_press"
    And the JSON pointer "/keys/0/action/kind" should be "toggle"
    And the JSON pointer "/keys/0/action/targets/0/id" should be 1
    And the JSON pointer "/keys/0/events_ready" should be true
    And the JSON pointer "/keys/0/without_controller/same" should be true
    And the JSON pointer "/keys/0/without_controller/simpler" should be false
    And the JSON pointer "/keys/0/without_controller/action/condition/target/address" should be 0
    And the JSON pointer "/keys/1" should be absent
    And the JSON pointer "/generation" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 8
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 200
    And the JSON pointer "/action/level" should be 128
    And the response body should contain "lamp(1, adapter=0).toggle(128)"
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"always"},"lit":[{"command":"off","target":{"scope":"group","address":16}}],"dark":[]}}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 422
    And the JSON pointer "/message" should be "without_controller.action.lit[0].target.address"

  @id:KEYPAD-053
  Scenario Outline: An action a key cannot do is refused by the name of the field, before the wire
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    Given the DALI mock transport trace is cleared
    And the mock transport 24-bit trace is cleared
    When I PUT JSON <body> to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 422
    And the JSON pointer "/error" should be "<error>"
    And the JSON pointer "/message" should be "<field>"
    And nothing should be sent to the lamps or the input devices for 300 ms

    Examples:
      | body | error | field |
      | {} | invalid_value | action |
      | {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1},{"scope":"virtual_lamp","adapter_id":0,"id":64}],"level":null}} | invalid_value | action.targets[1] |
      | {"action":{"kind":"commands","depends_on":null,"lit":[{"command":"raw16","frame":"FE80","twice":false}],"dark":[],"repeats":false}} | invalid_value | action.lit[0].command |
      | {"action":{"kind":"commands","depends_on":null,"lit":[{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}},{"command":"max","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}}],"dark":[],"repeats":false}} | invalid_value | action.lit |

  @id:KEYPAD-054
  Scenario: A key that is not there, a gesture nobody knows and a button nobody read are refused
    Given a DB4B button answers at control-device address 5
    When input devices are scanned on adapter 0 and the scan succeeds
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/4/short_press"
    Then the response status should be 404
    And the JSON pointer "/error" should be "instance_not_found"
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/triple_press"
    Then the response status should be 400
    And the JSON pointer "/error" should be "invalid_resource_id"
    When I send a GET request to "/api/v1/adapters/0/input-devices/6/keys"
    Then the response status should be 404
    And the JSON pointer "/error" should be "input_device_not_found"
    When I PUT JSON {"action":{"kind":"all_off"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "settings_not_read"

  @id:KEYPAD-055
  Scenario: A standard button gets the action at once and has no part of its own
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 3
    And the keys at address 3 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/3/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 3 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/3/keys/0/short_press"
    Then the JSON pointer "/action/kind" should be "toggle"
    And the JSON pointer "/without_controller" should be null
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 06 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"always"},"lit":[{"command":"off","target":{"scope":"group","address":1}}],"dark":[]}}} to "/api/v1/adapters/0/input-devices/3/keys/0/short_press"
    Then the response status should be 422
    And the JSON pointer "/message" should be "without_controller"

  @id:KEYPAD-056
  Scenario: The actions of two buttons do not mix, and one key runs one action
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 3
    And the keys at address 3 send every event with their address
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":31}} to key 0 of button 3 for a short_press
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":50}} to key 0 of button 5 for a short_press
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":51}} to key 1 of button 5 for a short_press
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":52}} to key 0 of button 5 for a double_press
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 06 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "001F"
    When a 24-bit input event frame 0A 84 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "001F, 0033"
    When a 24-bit input event frame 0A 80 05 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "001F, 0033, 0034"

  @id:KEYPAD-057
  Scenario: An action outlives a restart
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I restart the host stack
    Then the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"

  @id:KEYPAD-058
  Scenario: A button that stops answering half-way leaves the key as it was
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And the button at address 5 stops answering
    And I PUT JSON {"action":{"kind":"all_off"}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually fails within the full-segment budget
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/without_controller/same" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"

  @id:KEYPAD-059
  Scenario: A controller that does not run the bus runs no action either
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    Given virtual lamp 1 has been switched off
    When I PATCH JSON {"application_active":false} to "/api/v1/settings/dali"
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "false"
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then nothing should be sent to the lamps or the input devices for 800 ms
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "true"
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"

  @id:KEYPAD-060
  Scenario: A lamp that is gone is counted, and the other lamps still go on
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1},{"scope":"group","adapter_id":0,"id":3}],"level":128}} to key 0 of button 5 for a short_press
    And I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/1/binding"
    Then the response status should be 200
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8680"
    And within 3 seconds the stats pointer "/rules/effects_unbound" reaches 1

  @id:KEYPAD-061
  Scenario: A rule on the same press runs too and is named beside the key
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I PUT JSON {"base_revision":0,"source":"rule \"also\" {\n  when input(dev=5, inst=0) is short_press\n  do group(3).off()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/rules/0" should be "also"
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080, 8600"

  @id:KEYPAD-062
  Scenario: A screen hears that an action changed
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    Then the WebSocket client should receive a "KeyActionsChangedEvent" frame on channel "input" whose payload "short_address" is 5
    Given the WebSocket client drops the frames it has already received
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 200
    And the WebSocket client should receive a "KeyActionsChangedEvent" frame on channel "input" whose payload "short_address" is 5

  @id:KEYPAD-063
  Scenario: Clearing a key takes the action from the controller and the part from the button
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys"
    Then the JSON pointer "/keys/0" should be absent
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/button/settings"
    Then the JSON pointer "/settings/actions/0" should be absent
    Given the DALI mock transport trace is cleared
    And the mock transport 24-bit trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then nothing should be sent to the lamps or the input devices for 800 ms

  @id:KEYPAD-064
  Scenario: The part of the button follows the action until the operator writes another
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I save {"action":{"kind":"on_then_off","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":90,"seconds":60}} to key 0 of button 5 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/without_controller/same" should be true
    And the JSON pointer "/without_controller/simpler" should be true
    And the JSON pointer "/without_controller/action/dark/0/level" should be 90
    When I save {"action":{"kind":"all_off"},"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"always"},"lit":[{"command":"max","target":{"scope":"group","address":3}}],"dark":[]}}} to key 0 of button 5 for a short_press
    And I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/action/kind" should be "toggle"
    And the JSON pointer "/without_controller/same" should be false
    And the JSON pointer "/without_controller/action/lit/0/command" should be "max"

  @id:KEYPAD-065
  Scenario: An action turned into a rule runs once from the document, and the button keeps its part
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    And I add the rule text of key 0 of button 5 for a short_press to the rules document
    And I save {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"lamp","target":{"scope":"short","address":0}},"lit":[{"command":"off","target":{"scope":"short","address":0}}],"dark":[{"command":"level","target":{"scope":"short","address":0},"level":128}]}}} to key 0 of button 5 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/action" should be null
    And the JSON pointer "/rules/0" should be "key s5-i0 short_press"
    And the JSON pointer "/without_controller/action/dark/0/level" should be 128
    Given virtual lamp 1 has been switched off
    And the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0080"

  @id:KEYPAD-066
  Scenario: When there is no room for one more action the save is refused and the others stay
    Given ordinary panels with every event set up answer at control-device addresses 1 to 9
    When input devices are scanned on adapter 0 and the scan succeeds
    And every key of the panels at addresses 1 to 8 switches everything off at 4 gestures
    And I PUT JSON {"action":{"kind":"all_off"}} to "/api/v1/adapters/0/input-devices/9/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "key_actions_full"
    When I save {"action":{"kind":"off","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to key 0 of button 1 for a short_press
    Then the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/1/keys/0/short_press" should eventually be "off"

  @id:KEYPAD-068
  Scenario: A screen hears when the action of a DB4B button is in force and when it is cleared
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    When I save {"action":{"kind":"toggle","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":128}} to key 0 of button 5 for a short_press
    Then the WebSocket client should receive a "KeyActionsChangedEvent" frame on channel "input" whose payload "short_address" is 5
    Given the WebSocket client drops the frames it has already received
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the WebSocket client should receive a "KeyActionsChangedEvent" frame on channel "input" whose payload "short_address" is 5

  @id:KEYPAD-069
  Scenario: A standby that pulled the actions runs them only after it takes the bus over
    Given in-memory slice persistence is enabled for the host stack
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"off","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to key 0 of button 5 for a short_press
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    Given the mock bus answers 24-bit query "FF FE 3D" with "FF"
    And this controller has stood down
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    And I PUT the kept body to "/api/v1/config/slices/key_actions"
    Then the response status should be 202
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "off"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    And the mock bus no longer answers 24-bit query "FF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8600"

  @id:KEYPAD-134
  Scenario: A knob of another maker dims between its ends, and has no push of its own
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel with a knob answers at control-device address 3
    And the keys at address 3 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/3/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 100
    When I save {"action":{"kind":"turn_brightness","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}]}} to key 0 of button 3 for a turn
    And I PUT JSON {"action":{"kind":"turn_colour","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}]}} to "/api/v1/adapters/0/input-devices/3/keys/0/push_and_turn"
    Then the response status should be 409
    And the JSON pointer "/message" should be "knob_has_no_push"
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 06 80 C8 is observed on the bus
    And a 24-bit input event frame 06 82 58 is observed on the bus
    Then the DALI mock transport should eventually have sent forward frame 0x00AF
    And the DALI mock transport should have sent exactly the forward frames 0x00AF
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 06 82 58 is observed on the bus
    Then nothing should be sent to the lamps or the input devices for 300 ms
    When a 24-bit input event frame 06 80 00 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0001"

  @id:KEYPAD-135
  Scenario: A standby that pulled the action of a knob turns the lamps only after it takes the bus over
    Given in-memory slice persistence is enabled for the host stack
    And an ordinary panel with a knob answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to key 0 of button 5 for a turn
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be null
    Given the mock bus answers 24-bit query "FF FE 3D" with "FF"
    And this controller has stood down
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    And I PUT the kept body to "/api/v1/config/slices/key_actions"
    Then the response status should be 202
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be "turn_brightness"
    And the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 64 is observed on the bus
    And a 24-bit input event frame 0A 82 58 is observed on the bus
    And the mock bus no longer answers 24-bit query "FF FE 3D"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "true"
    When a 24-bit input event frame 0A 80 64 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "8702"

  @id:KEYPAD-136
  Scenario: A key and a knob drive a channel of the cluster, and the button alone has nothing to do for it
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And a DB4B button answers at control-device address 5
    And the keys at address 5 send every event with their address
    And an ordinary panel with a knob answers at control-device address 3
    And the keys at address 3 send every event with their address
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"}]
    Then the JSON pointer "/name" at "/api/v1/cluster/channels/16" should eventually be "Hall"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/3/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"on","targets":[{"scope":"cluster_channel","id":16}],"level":200}} to key 0 of button 5 for a short_press
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/without_controller/action" should be null
    When I save {"action":{"kind":"turn_brightness","targets":[{"scope":"cluster_channel","id":16}]}} to key 0 of button 3 for a turn
    And the cluster hub sets aside what this controller has sent so far
    And a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the cluster hub should carry from this controller the commands [{"channel":[16,1,5],"level":200,"source":"rules"}] in this order, each twice with one sequence number
    When the cluster hub sets aside what this controller has sent so far
    And a 24-bit input event frame 06 80 C8 is observed on the bus
    And a 24-bit input event frame 06 82 58 is observed on the bus
    Then the cluster hub should carry from this controller the commands [{"channel":[16,1,5],"dim":"on_and_step_up","source":"rules"}] in this order, each twice with one sequence number

  @id:KEYPAD-140
  Scenario: A key used again owes nothing of the list that waited in its pause
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"commands","depends_on":null,"lit":[{"command":"level","target":{"scope":"virtual_lamp","adapter_id":0,"id":1},"level":200},{"command":"pause","pause_ms":1000},{"command":"off","target":{"scope":"virtual_lamp","adapter_id":0,"id":1}}],"dark":[],"repeats":false}} to key 0 of button 5 for a short_press
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":90}} to key 0 of button 5 for a double_press
    And I save {"action":{"kind":"on_then_off","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":128,"seconds":2}} to key 1 of button 5 for a short_press
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "00C8"
    When a 24-bit input event frame 0A 80 05 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "00C8, 005A"
    When a 24-bit input event frame 0A 84 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "00C8, 005A, 8680, 8600"

  @id:KEYPAD-141
  Scenario: The first lamp of a held key decides how all its lamps are dimmed
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"dim","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1},{"scope":"group","adapter_id":0,"id":3}]}} to key 0 of button 5 for a long_press_start
    And I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the JSON pointer "/state/power" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "off"
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 09 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0108, 8708"

  @id:KEYPAD-142
  Scenario: An imported table of key actions brings back the action that was changed
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And an ordinary panel answers at control-device address 5
    And the keys at address 5 send every event with their address
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":50}} to key 0 of button 5 for a short_press
    And I export "/api/v1/config/slices/key_actions" once it is stored and keep the body
    And I save {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":90}} to key 0 of button 5 for a short_press
    Then the JSON pointer "/action/level" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 90
    When I PUT the kept body to "/api/v1/config/slices/key_actions"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the JSON pointer "/action/level" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 50
    Given the DALI mock transport trace is cleared
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the DALI mock transport forward trace should eventually be exactly "0032"

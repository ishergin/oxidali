@stage-R18
Feature: Actions of a DB4B knob

  @id:KEYPAD-126
  Scenario: A turned knob dims through the controller, and by itself when the controller hangs
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    And I PUT JSON {"physical_short_address":21} to "/api/v1/adapters/0/virtual-lamps/2/binding"
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/groups/3/target-state"
    Then lamps 20 and 21 on this bus turn on
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be "true"
    And the JSON pointer "/without_controller/same" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be "true"
    When a person turns the knob of button 5 by 5 detents clockwise within 200 ms
    Then lamps 20 and 21 on this bus reach level 140
    And the buttons sent no lamp command
    When a person turns the knob of button 5 by 3 detents counter-clockwise within 200 ms
    Then lamps 20 and 21 on this bus reach level 116
    When the controller under test hangs
    And its promise to answer runs out
    And a person turns the knob of button 5 by 3 detents clockwise within 200 ms
    Then the buttons sent the lamp command "87 01"

  @id:KEYPAD-127
  Scenario: A fast turn sends a few levels and always the last one
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 1
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    And I PUT JSON {"physical_short_address":21} to "/api/v1/adapters/0/virtual-lamps/2/binding"
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":10} to "/api/v1/adapters/0/groups/3/target-state"
    Then lamps 20 and 21 on this bus turn on
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When a person turns the knob of button 5 by 30 detents clockwise within 600 ms
    Then lamps 20 and 21 on this bus reach level 250
    And the controller under test sent no more levels to "86" than positions were reported, the last one 250

  @id:KEYPAD-128
  Scenario: A reversed knob and a recentred one turn on without a jump
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 1
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    And I PUT JSON {"physical_short_address":21} to "/api/v1/adapters/0/virtual-lamps/2/binding"
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":100} to "/api/v1/adapters/0/groups/3/target-state"
    Then lamps 20 and 21 on this bus turn on
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When a person turns the knob of button 5 by 12 detents clockwise within 300 ms
    Then lamps 20 and 21 on this bus reach level 196
    And the JSON pointer "/state/level" at "/api/v1/adapters/0/virtual-lamps/2" should eventually be 196
    When I reverse the knob of the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    When a person turns the knob of button 5 by 2 detents clockwise within 100 ms
    Then lamps 20 and 21 on this bus reach level 180
    When a person turns the knob of button 5 by 260 detents clockwise within 3000 ms
    Then lamps 20 and 21 on this bus reach level 1
    And the controller under test puts the knob back to its centre
    When a person turns the knob of button 5 by 2 detents counter-clockwise within 100 ms
    Then the bus heard from the buttons exactly "0A 82 01, BF FE 3D, 0A 82 02"
    And lamps 20 and 21 on this bus reach level 17

  @id:KEYPAD-129
  Scenario: Pushing and turning is an action of its own
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And tunable white lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    And I PUT JSON {"physical_short_address":21} to "/api/v1/adapters/0/virtual-lamps/2/binding"
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":100,"color_mode":"cct","color_temperature_kelvin":4000} to "/api/v1/adapters/0/groups/3/target-state"
    Then lamps 20 and 21 on this bus turn on
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_temperature","targets":[{"scope":"group","adapter_id":0,"id":3}],"from_kelvin":2700,"to_kelvin":6500}} to "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn" should eventually be "true"
    When a person turns the knob of button 5 by 5 detents clockwise while pushing it within 300 ms
    Then lamps 20 and 21 on this bus reach 230 mirek at level 100
    When a person turns the knob of button 5 by 5 detents clockwise within 300 ms
    Then lamps 20 and 21 on this bus reach 230 mirek at level 140

  @id:KEYPAD-130
  Scenario: A knob that acts by itself is left alone, and its turns become the controller's when the operator chooses so
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 1
    And lamps 20 and 21 in group 3
    And the encoder of button 5 dims group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_acts_itself"
    When a person turns the knob of button 5 by 1 detents clockwise within 100 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 08"
    And lamps 20 and 21 on this bus turn on
    And the controller under test never sent the lamp command "87 08"
    When I choose the mode "spare" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be "turn_brightness"
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be "true"
    When a person turns the knob of button 5 by 1 detents clockwise within 100 ms
    Then the bus heard from the buttons exactly "0A 82 01, BF FE 3D"

  @id:KEYPAD-131
  Scenario: A new button takes over the knob of a burnt one
    Given a DALI bus with buttons at addresses "0"
    And button 0 is configured with port mode 2
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/0/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/0/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/0/keys/0/push_and_turn"
    Then the last operation eventually succeeds within the full-segment budget
    When the button at address 0 burns out
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/1/button" should eventually be "DB4BB76875C50EF7"
    When I POST JSON {"new_short_address":1} to "/api/v1/adapters/0/input-devices/0/button/replace"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/0/keys/0/push_and_turn" should eventually be "turn_brightness"
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/0/keys/0/push_and_turn" should eventually be "true"
    When the new button is held as button 0
    And a person turns the knob of button 0 by 1 detents clockwise while pushing it within 100 ms
    Then the bus heard from the buttons the events "00 84 01, 00 82 01, 00 84 00" in this order and the question "BF FE 3D" once
    And lamps 20 and 21 on this bus turn on

  @id:KEYPAD-132
  Scenario: Another wiring and factory settings take the actions of the knob
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_colour","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn"
    Then the last operation eventually succeeds within the full-segment budget
    When I change what is connected to the button at address 5 to "encoder_and_two_keys" and choose the mode "spare"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be null
    And the JSON pointer "/without_controller/action" at "/api/v1/adapters/0/input-devices/5/keys/0/turn" should eventually be null
    When I PUT JSON {"action":{"kind":"turn_colour","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn"
    Then the response status should be 409
    And the JSON pointer "/message" should be "knob_has_no_push"
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/factory-reset"
    Then the last operation eventually succeeds within the full-segment budget
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the response status should be 404
    And the JSON pointer "/error" should be "not_a_knob"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"

  @id:KEYPAD-133
  Scenario Outline: A turn takes only what a knob can change, and a key takes no turn
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 1
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON <body> to "/api/v1/adapters/0/input-devices/5/keys/<gesture>"
    Then the response status should be <status>

    Examples:
      | gesture       | status | body                                                                                                                                   |
      | 0/turn        | 422    | {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}}                                           |
      | 0/turn        | 422    | {"action":{"kind":"turn_temperature","targets":[{"scope":"group","adapter_id":0,"id":3}],"from_kelvin":3000,"to_kelvin":3000}}          |
      | 0/turn        | 422    | {"action":{"kind":"turn_brightness","targets":[]}}                                                                                     |
      | 1/short_press | 422    | {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}}                                              |
      | 1/turn        | 404    | {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}}                                              |

  @id:KEYPAD-137
  Scenario: A detent belongs to the push it was made with, however soon the knob is let go
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And tunable white lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    And I PUT JSON {"physical_short_address":21} to "/api/v1/adapters/0/virtual-lamps/2/binding"
    Given adapter 0 desired membership includes virtual lamp 1 in group 3
    And adapter 0 desired membership includes virtual lamp 2 in group 3
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"power":"on","level":100,"color_mode":"cct","color_temperature_kelvin":4000} to "/api/v1/adapters/0/groups/3/target-state"
    Then lamps 20 and 21 on this bus turn on
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_brightness","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/turn"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"turn_temperature","targets":[{"scope":"group","adapter_id":0,"id":3}],"from_kelvin":2700,"to_kelvin":6500}} to "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/push_and_turn" should eventually be "true"
    When a person turns the knob of button 5 by 2 detents clockwise while pushing it within 40 ms
    Then lamps 20 and 21 on this bus reach 242 mirek at level 100
    When a person turns the knob of button 5 by 2 detents clockwise within 40 ms
    Then lamps 20 and 21 on this bus reach 242 mirek at level 116
    When a person turns the knob of button 5 by 3 detents counter-clockwise while pushing it within 60 ms
    Then lamps 20 and 21 on this bus reach 254 mirek at level 116
    When a person turns the knob of button 5 by 4 detents clockwise while pushing it within 120 ms
    Then lamps 20 and 21 on this bus reach 238 mirek at level 116

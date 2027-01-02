@stage-R19
Feature: The indicator of a key shows the light or an on and off of its own

  An indicator belongs to a key and goes by one of its gestures. It is lit while
  the next press would switch the light off, or it keeps a state of its own that
  every press flips. The controller lights it, whoever moved the lamps, and
  states it again when the button lost its power. The buttons here run their own
  firmware, so a lit indicator is one that shines.

  Background:
    Given a DALI bus with buttons at addresses "5"
    And button 5 has indicators fitted
    And lamps 20 and 21 in group 3
    And in-memory slice persistence is enabled for the host stack
    And the controller asks its buttons for their status every 500 ms
    And the controller under test runs on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read

  @id:KEYPAD-148
  Scenario: A key that shows the light is lit while its group is, whoever switched it
    When I give the "short_press" of key 1 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I PUT JSON {"mode":"light"} to "/api/v1/adapters/0/input-devices/5/keys/0/indicator"
    Then the response status should be 200
    And the JSON pointer "/instance" should be 0
    And the JSON pointer "/mode" should be "light"
    And the JSON pointer "/gesture" should be "short_press"
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And the lit indicators of button 5 on this bus are eventually "1"
    And the JSON pointer "/indicators/0/lit" at "/api/v1/adapters/0/input-devices/5/keys" should eventually be "true"
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    And I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/2/target-state"
    Then lamps 20 and 21 on this bus turn off
    And the lit indicators of button 5 on this bus are eventually ""

  @id:KEYPAD-149
  Scenario: A key with a state of its own flips at the chosen gesture only, and a restart leaves it off
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "input"
    When I set the indicator of key 2 of button 5 to {"mode":"own","gesture":"short_press"}
    Then the JSON pointer "/indicators/0/lit" at "/api/v1/adapters/0/input-devices/5/keys" should eventually be "false"
    When a person holds key 2 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "2"
    And the WebSocket client should receive a "KeyIndicatorChangedEvent" frame on channel "input" whose payload "lit" is true
    When a person holds key 2 of button 5 for 1200 ms
    Then the lit indicators of button 5 on this bus stay "2" for 500 ms
    When a person holds key 2 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually ""
    When a person holds key 2 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "2"
    When I restart the host stack
    Then the lit indicators of button 5 on this bus are eventually ""
    And the JSON pointer "/indicators/0/mode" at "/api/v1/adapters/0/input-devices/5/keys" should eventually be "own"

  @id:KEYPAD-150
  Scenario: A button that lost its power is lit again, and an indicator that is switched off goes dark
    When I set the indicator of key 1 of button 5 to {"mode":"own"}
    And a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"
    When this bus loses its power
    Then the lit indicators of button 5 on this bus are eventually ""
    When this bus has its power again
    Then the lit indicators of button 5 on this bus are eventually "1"
    When I PUT JSON {"mode":"none"} to "/api/v1/adapters/0/input-devices/5/keys/0/indicator"
    Then the response status should be 200
    And the JSON pointer "/mode" should be "none"
    And the lit indicators of button 5 on this bus are eventually ""
    When I send a GET request to "/api/v1/adapters/0/input-devices/5/keys"
    Then the JSON pointer "/indicators/0" should be absent

  @id:KEYPAD-151
  Scenario Outline: An indicator nobody could light is refused by name
    When I give the "short_press" of key 1 of button 5 the action {"kind":"all_off"}
    And I PUT JSON <body> to "/api/v1/adapters/0/input-devices/5/keys/<key>/indicator"
    Then the response status should be <status>
    And the JSON pointer "/error" should be "<error>"

    Examples:
      | key | body | status | error |
      | 1 | {"mode":"light"} | 422 | no_lamps_to_follow |
      | 0 | {"mode":"light","gesture":"double_press"} | 422 | no_lamps_to_follow |
      | 0 | {"mode":"own","gesture":"release"} | 422 | invalid_value |
      | 0 | {"mode":"own","channel":255} | 422 | invalid_value |
      | 0 | {"mode":"light","channel":4} | 422 | invalid_value |
      | 0 | {"gesture":"short_press"} | 422 | invalid_value |
      | 4 | {"mode":"own"} | 404 | instance_not_found |

  @id:KEYPAD-152
  Scenario: A key of a button that acts itself takes no indicator
    When I give the "short_press" of key 1 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I choose the mode "autonomous" for the button at address 5
    And I PUT JSON {"mode":"own"} to "/api/v1/adapters/0/input-devices/5/keys/0/indicator"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_acts_itself"

  @id:KEYPAD-153
  Scenario: A key with a state of its own is a switch in Home Assistant until it gives the state up
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    And I set the indicator of key 2 of button 5 to {"mode":"own"}
    Then the MQTT payload on "homeassistant/switch/ctl1/a0_in5_1_switch/config" should eventually have string field "command_topic" = "dali/ctl1/a0/in/5/1/switch/set"
    And MQTT should have a retained "OFF" on "dali/ctl1/a0/in/5/1/switch/state"
    When a person holds key 2 of button 5 for 200 ms
    Then MQTT should have a retained "ON" on "dali/ctl1/a0/in/5/1/switch/state"
    When a broker client publishes "OFF" on "dali/ctl1/a0/in/5/1/switch/set"
    Then the lit indicators of button 5 on this bus are eventually ""
    And MQTT should have a retained "OFF" on "dali/ctl1/a0/in/5/1/switch/state"
    When I PUT JSON {"mode":"none"} to "/api/v1/adapters/0/input-devices/5/keys/1/indicator"
    Then the response status should be 200
    And MQTT should have a retained "" on "homeassistant/switch/ctl1/a0_in5_1_switch/config"

  @id:KEYPAD-154
  Scenario: Indicators named in the settings after the scan can be chosen and lit
    When I tell the button at address 5 that its indicators are "not fitted"
    Then the last operation eventually succeeds
    When I PUT JSON {"mode":"own"} to "/api/v1/adapters/0/input-devices/5/keys/0/indicator"
    Then the response status should be 422
    And the JSON pointer "/error" should be "feedback_not_supported"
    When I tell the button at address 5 that its indicators are "fitted"
    Then the last operation eventually succeeds
    When I PUT JSON {"mode":"own"} to "/api/v1/adapters/0/input-devices/5/keys/0/indicator"
    Then the response status should be 202
    And the last operation eventually succeeds
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"

  @id:KEYPAD-155
  Scenario: An indicator goes dark while its button acts itself and is lit again when the button is back
    When I give the "short_press" of key 2 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I set the indicator of key 1 of button 5 to {"mode":"own"}
    And a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"
    When I choose the mode "autonomous" for the button at address 5
    Then the last operation eventually succeeds
    And the lit indicators of button 5 on this bus are eventually ""
    And the lit indicators of button 5 on this bus stay "" for 1500 ms
    When I choose the mode "events_only" for the button at address 5
    Then the last operation eventually succeeds
    And the lit indicators of button 5 on this bus are eventually "1"

  @id:KEYPAD-156
  Scenario: A key that gave up its state while the broker was away leaves nothing of its switch there
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    And I set the indicator of key 2 of button 5 to {"mode":"own"}
    Then MQTT should have a retained "OFF" on "dali/ctl1/a0/in/5/1/switch/state"
    When the MQTT broker drops the session and refuses new ones
    And I PUT JSON {"mode":"none"} to "/api/v1/adapters/0/input-devices/5/keys/1/indicator"
    Then the response status should be 200
    When the MQTT broker accepts sessions again
    Then MQTT should have a retained "" on "homeassistant/switch/ctl1/a0_in5_1_switch/config"
    And MQTT should have a retained "" on "dali/ctl1/a0/in/5/1/switch/state"

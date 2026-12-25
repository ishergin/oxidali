@stage-R18
Feature: The controller's API and the button's own firmware work together on one bus

  Nothing is scripted here: the controller sends its frames through a simulated
  line, and the firmware of the button answers them, sends its events and asks
  its question on the same line.

  @id:BTN-075
  Scenario: A new button gets an address, a name and a place in the controllers' group through the API
    Given a DALI bus with 1 buttons without addresses
    And the controller under test runs on this bus
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the response status should be 202
    And the last operation eventually succeeds
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BCA888F40C3CA"
    And the JSON pointer "/identity/firmware" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "1.0"
    And the JSON pointer "/port_mode" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "four_keys"
    And the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "present"
    And the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/0/button" should eventually be 31

  @id:BTN-076
  Scenario: An event scheme set through the API is the one the next press uses
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"
    When I PATCH JSON {"event_scheme":2} to "/api/v1/adapters/0/input-devices/5/instances/0" and the operation succeeds
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02"
    And the JSON pointer "/instances/0/runtime/last_event" at "/api/v1/adapters/0/input-devices/5" should eventually be "short_press"

  @id:BTN-077
  Scenario: The controller answers the button's question and its rule drives the lamps
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And key 1 of button 5 uses event scheme 2
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PUT JSON {"base_revision":0,"source":"rule \"on\" {\n  when input(dev=5, inst=0) is short_press\n  do broadcast.on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "FF 0A"

  @id:BTN-078
  Scenario: A controller that hangs stops answering and the button takes the lamps over
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02, BF FE 3D"
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02, BF FE 3D, BF FE 3D, 87 93, 87 91, 87 05"
    And lamps 20 and 21 on this bus turn on

  @id:BTN-079
  Scenario: A button whose own controller is switched off through the API never drives a lamp
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {"enabled":false} to "/api/v1/adapters/0/input-devices/5/application-controller" and the operation succeeds
    Then the JSON pointer "/presence/fallback_armed" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "false"
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"

  @id:BTN-080
  Scenario: Another master that switches the controller off hands the lamps to the button
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When another master sends "BF FE 17" twice on this bus
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "false"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02, BF FE 3D, BF FE 3D, 87 93, 87 91, 87 05"
    And lamps 20 and 21 on this bus turn on

  @id:BTN-081
  Scenario: Identify asked through the API makes the button blink
    Given a DALI bus with buttons at addresses "5"
    And button 5 has indicators fitted
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/5/identify"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the indicators of button 5 blink on this bus

  @id:BTN-082
  Scenario: The button's own counters are read through the API and tell an answered press
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    And the JSON pointer "/read_at_ms" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    And the JSON pointer "/supported" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    And the JSON pointer "/counters" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be null
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02, BF FE 3D"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/statistics/refresh"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/supported" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be "true"
    And the JSON pointer "/read_at_ms" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0
    And the JSON pointer "/counted_s" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0
    And the JSON pointer "/counting_since_ms" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0
    And the JSON pointer "/counters/sent/events" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/queries" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/commands" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/controller/answers" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/controller/silences" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/actions_executed" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/trouble/lost" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/discarded/events" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/received/frames" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0
    And the JSON pointer "/counters/sent/answers" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be greater than 0

  @id:BTN-083
  Scenario: A press nobody answered is counted as two silences and an action of the button itself
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When another master sends "BF FE 17" twice on this bus
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "false"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02, BF FE 3D, BF FE 3D, 87 93, 87 91, 87 05"
    When another master sends "BF FE 16" twice on this bus
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "true"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/statistics/refresh"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/counters/controller/silences" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 2
    And the JSON pointer "/counters/controller/answers" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/actions_executed" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/events" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/queries" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 4
    And the JSON pointer "/counters/sent/commands" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1

  @id:BTN-084
  Scenario: A button that acts itself counts its commands and neither events nor questions to the controllers
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 05"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/statistics/refresh"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/counters/actions_executed" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/commands" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 1
    And the JSON pointer "/counters/sent/queries" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 2
    And the JSON pointer "/counters/sent/events" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/discarded/events" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/controller/answers" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0
    And the JSON pointer "/counters/controller/silences" at "/api/v1/adapters/0/input-devices/5/button/statistics" should eventually be 0

  @id:KEYPAD-067
  Scenario: A saved key acts once and from the controller, and from the button when the controller hangs
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    And the JSON pointer "/without_controller/same" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "86 C8" exactly once
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 87 93, 87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-070
  Scenario: A new button takes the place of a burnt one with everything it did
    Given a DALI bus with buttons at addresses "0"
    And button 0 has indicators fitted
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/0/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/0/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/0"
    And I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/0/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"base_revision":0,"source":"rule \"second key\" {\n  when input(dev=0, inst=1) is short_press\n  do broadcast.off()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/0/events/setup"
    Then the last operation eventually succeeds within the full-segment budget
    When I PATCH JSON {"active_brightness":40} to "/api/v1/adapters/0/input-devices/0/instances/0/feedback" and the operation succeeds
    And the button at address 0 burns out
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BCA888F40C3CA"
    And the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/1/button" should eventually be "DB4BB76875C50EF7"
    When I POST JSON {"new_short_address":1} to "/api/v1/adapters/0/input-devices/0/button/replace"
    Then the response status should be 202
    And the JSON pointer "/type" should be "config_write"
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BB76875C50EF7"
    And the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/0" should eventually be "Hall"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/0/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/instances/0/feedback/active_brightness" at "/api/v1/adapters/0/input-devices/0" should eventually be 40
    When I send a GET request to "/api/v1/adapters/0/input-devices/1"
    Then the response status should be 404
    When the new button is held as button 0
    And a person holds key 1 of button 0 for 200 ms
    Then the bus heard from the buttons exactly "00 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "86 C8" exactly once
    When a person holds key 2 of button 0 for 200 ms
    Then the bus heard from the buttons exactly "00 84 02"
    And lamps 20 and 21 on this bus turn off
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 0 for 200 ms
    Then the bus heard from the buttons exactly "00 80 02, BF FE 3D, BF FE 3D, 87 93, 87 91, 86 C8"
    And lamps 20 and 21 on this bus turn on

  @id:KEYPAD-071
  Scenario: Factory settings leave a button with its address and its name and nothing to do
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/input-devices/5"
    And I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/factory-reset"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    And the JSON pointer "/without_controller/action" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    And the JSON pointer "/name" at "/api/v1/adapters/0/input-devices/5" should eventually be "Hall"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"

  @id:KEYPAD-077
  Scenario: Two quick presses do their own action, and the action of one press stays out of it
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"off","targets":[{"scope":"group","adapter_id":0,"id":3}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/double_press"
    Then the last operation eventually succeeds within the full-segment budget
    When a person presses key 1 of button 5 twice 100 ms apart
    Then the bus heard from the buttons exactly "0A 80 05, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "86 C8" exactly once
    When the controller under test hangs
    And its promise to answer runs out
    And a person presses key 1 of button 5 twice 100 ms apart
    Then the bus heard from the buttons exactly "0A 80 05, BF FE 3D, BF FE 3D, 87 93, 87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-078
  Scenario: A held key dims through the controller, and by itself when the controller hangs
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When I start a discovery run for adapter 0
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"physical_short_address":20} to "/api/v1/adapters/0/virtual-lamps/1/binding"
    Then the response status should be 200
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"on","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}],"level":100}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"dim","targets":[{"scope":"virtual_lamp","adapter_id":0,"id":1}]}} to "/api/v1/adapters/0/input-devices/5/keys/0/long_press_start"
    Then the last operation eventually succeeds within the full-segment budget
    When a person holds key 1 of button 5 for 200 ms
    Then the controller under test sent the lamp command "28 64" exactly once
    When a person holds key 1 of button 5 for 2000 ms
    Then the bus heard from the buttons "0A 80 09, BF FE 3D" first and "0A 80 0B" 3 times or more
    And the controller under test sent the lamp command "29 01" 3 times or more
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 2000 ms
    Then the bus heard from the buttons "0A 80 09, BF FE 3D, BF FE 3D" first and "29 01" 3 times or more

  @id:KEYPAD-079
  Scenario: A button set up with a phone keeps its keys when the operator puts it under the controller
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be null
    When I choose the mode "spare" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "commands"
    And the JSON pointer "/action/depends_on/id" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be 3
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    When the controller under test hangs
    And its promise to answer runs out
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, 87 93, 87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-088
  Scenario: A button that acts itself sends its own commands and no event, and takes no action of the controller
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And key 1 of button 5 uses event scheme 2
    And the memory writes of button 5 are counted from here
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    And the JSON pointer "/settings/controllers_group" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be null
    And button 5 has written nothing to its memory
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 05"
    And lamps 20 and 21 on this bus turn on
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly ""
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_acts_itself"
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"always"},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[]}}} to "/api/v1/adapters/0/input-devices/5/keys/1/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/settings/controllers_group" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be null
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-089
  Scenario: The chosen mode decides who acts, and in either mode one press acts once
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When I choose the mode "spare" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "spare"
    And the JSON pointer "/settings/controllers_group" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be 31
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "commands"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "87 05" exactly once
    When I choose the mode "autonomous" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    And the JSON pointer "/settings/controllers_group" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be null
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 00"
    And lamps 20 and 21 on this bus turn off
    And the controller under test never sent the lamp command "87 00"
    When I choose the mode "events_only" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "events_only"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02"
    And lamps 20 and 21 on this bus turn on
    When I choose the mode "autonomous" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":null} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-090
  Scenario: A button a phone made act itself acts once before the controller learns of it, and the next save finds out
    Given a DALI bus with buttons at addresses "5"
    And button 5 carries a protected NFC tag
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "spare"
    And the JSON pointer "/changed_elsewhere" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "false"
    When I PATCH JSON {"button_watch":false} to "/api/v1/settings/poller"
    Then the response status should be 200
    When a phone makes button 5 toggle group 3 with key 1 by itself
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 05"
    And lamps 20 and 21 on this bus turn on
    And the controller under test never sent the lamp command "86 C8"
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "spare"
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually fails within the full-segment budget
    And the operation error message should be "settings_changed"
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    And the JSON pointer "/changed_elsewhere" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "true"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    When I choose the mode "spare" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "spare"
    And the JSON pointer "/changed_elsewhere" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "false"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And the controller under test sent the lamp command "86 C8" exactly once

  @id:KEYPAD-091
  Scenario: Other wiring takes the commands of a button that acts itself only with another mode chosen
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When I change what is connected to the button at address 5 to "encoder_and_two_keys"
    Then the response status should be 409
    And the JSON pointer "/message" should be "no_own_action"
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 05"
    When I change what is connected to the button at address 5 to "encoder_and_two_keys" and choose the mode "events_only"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "events_only"
    And the JSON pointer "/settings/port_mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "encoder_and_two_keys"
    When a person holds key 3 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 84 02"

  @id:KEYPAD-092
  Scenario: A button that acts itself keeps its last command until it has another one or another mode
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "no_own_action"
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":null}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 409
    And the JSON pointer "/message" should be "no_own_action"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 91, 87 05"
    And lamps 20 and 21 on this bus turn on
    When I PUT JSON {"action":null,"without_controller":{"same":false,"action":{"repeats":false,"condition":{"kind":"always"},"lit":[{"command":"off","target":{"scope":"group","address":3}}],"dark":[]}}} to "/api/v1/adapters/0/input-devices/5/keys/1/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly ""
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 00"
    And lamps 20 and 21 on this bus turn off
    When I choose the mode "events_only" for the button at address 5
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    When I send a DELETE request to "/api/v1/adapters/0/input-devices/5/keys/1/short_press"
    Then the response status should be 202
    And the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/without_controller/action" at "/api/v1/adapters/0/input-devices/5/keys/1/short_press" should eventually be null
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "events_only"
    When a person holds key 2 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 84 02"

  @id:KEYPAD-086
  Scenario: A replacement cut off after the new button moved is finished by the next scan
    Given a DALI bus with buttons at addresses "0"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/0/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/0/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/0/keys/0/short_press"
    Then the last operation eventually succeeds within the full-segment budget
    When the button at address 0 burns out
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/1/button" should eventually be "DB4BB76875C50EF7"
    When the controller under test is about to lose the bus 6 frames after it moves a button
    And I POST JSON {"new_short_address":1} to "/api/v1/adapters/0/input-devices/0/button/replace"
    Then the response status should be 202
    And the last operation eventually fails within the full-segment budget
    And the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BCA888F40C3CA"
    When the controller under test is back on this bus
    And input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BB76875C50EF7"
    And the JSON pointer "/present" at "/api/v1/adapters/0/input-devices/0" should eventually be "true"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/0/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/0/keys/0/short_press" should eventually be "true"
    When the new button is held as button 0
    And a person holds key 1 of button 0 for 200 ms
    Then the bus heard from the buttons exactly "00 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on

  @id:KEYPAD-087
  Scenario: A button reports its reset state after a reset although it keeps its address
    Given a DALI bus with buttons at addresses "5"
    And key 1 of button 5 uses event scheme 2
    When the controller sends "0B FE 48"
    Then there is no answer
    When the controller sends "0B FE 10" twice
    And 1 seconds pass
    And the controller sends "0B FE 48"
    Then the answer is "FF"
    When the controller sends "0B FE 35"
    Then the answer is "04"

  @id:BTN-085
  Scenario: A colour chosen for a key is the same colour from the controller and from the button alone
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When button 5 is found and its settings are read
    And I give the "short_press" of key 1 of button 5 the action {"kind":"colour","targets":[{"scope":"group","adapter_id":0,"id":3}],"rgb":[200,40,10],"level":null}
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And the controller under test sent the lamp command "A3 93"
    And the controller under test sent the lamp command "C3 05"
    And the controller under test sent the lamp command "C5 01"
    When another master sends "BF FE 17" twice on this bus
    Then the JSON pointer "/application_active" at "/api/v1/settings/dali" should eventually be "false"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D, BF FE 3D, A3 93, C3 05, C5 01, C1 08, 87 EB, A3 00, C3 00, C5 00, C1 08, 87 EC, C1 08, 87 E2"

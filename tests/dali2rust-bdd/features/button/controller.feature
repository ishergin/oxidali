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

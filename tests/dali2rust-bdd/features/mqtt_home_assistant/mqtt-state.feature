@stage-I4
Feature: MQTT/HA — availability and per-commit state
  As a controller published into Home Assistant
  I want every entity to say whether I am alive and what it is doing
  So that a dashboard never shows a confident lie

  @id:MQTT-011
  Scenario: Enabling the bridge registers a will and announces itself first
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    Then the MQTT session should carry a retained last will on "dali/ctl1/availability"
    And MQTT should have a retained "online" on "dali/ctl1/availability"
    And the birth on "dali/ctl1/availability" should precede every discovery config

  @id:MQTT-005
  Scenario: A registry commit publishes lamp state exactly once
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/vl/0/state"
    And the MQTT payload on "dali/ctl1/a0/vl/0/state" should have string field "state" = "ON"
    And the MQTT payload on "dali/ctl1/a0/vl/0/state" should have numeric field "brightness" = 180

  @id:MQTT-007
  Scenario: The discovery payload keys the entity on the lamp, not on its binding
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_0/config" should have string field "unique_id" = "ctl1_a0_vl_0"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_0/config" should list availability topic "dali/ctl1/availability"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_0/config" should list availability topic "dali/ctl1/a0/vl/0/availability"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_0/config" should have string field "availability_mode" = "all"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_0/config" should have numeric field "brightness_scale" = 254

  @id:MQTT-021
  Scenario: A lamp's config and its availability travel together
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And MQTT should have a retained "online" on "dali/ctl1/a0/vl/0/availability"

  @id:MQTT-022
  Scenario: The bulk announce pairs availability too
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I POST JSON {} to "/api/v1/settings/home-assistant/discovery-publish"
    Then the response status should be 202
    And the last operation eventually succeeds
    And MQTT should have a retained "online" on "dali/ctl1/a0/vl/0/availability"

  @id:MQTT-023
  Scenario: A second state commit does not rewrite the availability flag
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And MQTT should have a retained "online" on "dali/ctl1/a0/vl/0/availability"
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/vl/0/state"
    Given a successful target-state script for level 90 on short address 0
    When I PUT JSON {"power":"on","level":90} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And MQTT should have exactly 2 publishes on "dali/ctl1/a0/vl/0/state"
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/vl/0/availability"

  @id:MQTT-025
  Scenario: A button press reaches Home Assistant as a named event
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/ctl1/a0/in/0/0/state" should have string field "event_type" = "short_press"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should have string field "unique_id" = "ctl1_a0_in0_0"

  @id:MQTT-053
  Scenario: A fresh session publishes the state a lamp reached while the broker was away
    Given a golden control-gear discovery script for short address 0
    When I start a discovery run for adapter 0
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"physical_short_address":0} to "/api/v1/adapters/0/virtual-lamps/0/binding"
    Then the response status should be 200
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "online" on "dali/ctl1/a0/vl/0/availability"
    When the MQTT broker drops the session and refuses new ones
    Then the JSON pointer "/mqtt/connected" at "/api/v1/stats" should eventually be "false"
    When the JSON pointer "/mqtt/bus_discarded_total" at "/api/v1/diagnostics" is noted
    Given a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the JSON pointer "/mqtt/bus_discarded_total" at "/api/v1/diagnostics" should eventually grow past the noted value
    And MQTT should have exactly 0 publishes on "dali/ctl1/a0/vl/0/state"
    When the MQTT broker accepts sessions again
    Then the JSON pointer "/mqtt/connected" at "/api/v1/stats" should eventually be "true"
    And the MQTT payload on "dali/ctl1/a0/vl/0/state" should eventually have string field "state" = "ON"
    And the MQTT payload on "dali/ctl1/a0/vl/0/state" should have numeric field "brightness" = 180
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/vl/0/state"

  @id:MQTT-055
  Scenario: A fresh session publishes the reading a sensor made while the broker was away and replays no press
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1,3"
    When input devices are scanned on adapter 0 and the scan succeeds
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/ctl1/a0/in/0/0/state" should eventually have string field "event_type" = "short_press"
    When the MQTT broker drops the session and refuses new ones
    Then the JSON pointer "/mqtt/connected" at "/api/v1/stats" should eventually be "false"
    When the JSON pointer "/mqtt/bus_discarded_total" at "/api/v1/diagnostics" is noted
    And a 24-bit input event frame 00 84 03 is observed on the bus
    Then the JSON pointer "/mqtt/bus_discarded_total" at "/api/v1/diagnostics" should eventually grow past the noted value
    And MQTT should have exactly 0 publishes on "dali/ctl1/a0/in/0/1/state"
    When the MQTT broker accepts sessions again
    Then the JSON pointer "/mqtt/connected" at "/api/v1/stats" should eventually be "true"
    And MQTT should have a retained "ON" on "dali/ctl1/a0/in/0/1/state"
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/in/0/1/state"
    And MQTT should have exactly 1 publish on "dali/ctl1/a0/in/0/0/state"

  @id:MQTT-057
  Scenario: One command to the whole line is told on the topic of each lamp
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And the Home Assistant bridge is enabled with controller id "ctl1"
    When another master sets the whole line to level 120
    Then MQTT should end on brightness 120 on "dali/ctl1/a0/vl/1/state" after at most 1 publish
    And MQTT should end on brightness 120 on "dali/ctl1/a0/vl/2/state" after at most 1 publish

  @id:MQTT-058
  Scenario: A broker that takes its time hears fewer steps of dimmed lamps and always the last one
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And the Home Assistant bridge is enabled with controller id "ctl1"
    Then MQTT should have a retained "online" on "dali/ctl1/a0/vl/1/availability"
    Given the bridge has said all it had and the MQTT broker takes 100 ms for each publish
    When another master moves the lamps at short addresses 0 and 1 in turn through levels 11 to 30
    Then MQTT should end on brightness 30 on "dali/ctl1/a0/vl/2/state" after at most 10 publishes
    When another master moves the lamps at short addresses 0 and 1 in turn through levels 31 to 60
    Then MQTT should end on brightness 60 on "dali/ctl1/a0/vl/1/state" after at most 10 publishes
    And MQTT should end on brightness 60 on "dali/ctl1/a0/vl/2/state" after at most 10 publishes
    And the JSON pointer "/mqtt/bus_coalesced_total" at "/api/v1/diagnostics" should eventually be at least 10
    And the JSON pointer "/mqtt/state_oldest_peak_ms" at "/api/v1/diagnostics" should eventually be at least 100

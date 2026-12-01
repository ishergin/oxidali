@stage-I6
Feature: MQTT/HA — an entity shown under the cluster's device or under its controller

  Each lamp, group, input device and the scene select of a node carries a
  Home Assistant device setting: the controller (the default) or the cluster.
  An entity on the cluster's device is still published by its own node on its
  own topics with its own unique_id, availability and command topic; only the
  device block of its config changes. Home Assistant moves an entity to
  another device only when its config is first removed, so a change of device
  is an empty retained config on the config topic, then the config with the
  other device block. A node outside a cluster shows everything under its
  controller. The node-wide default is applied when an entity is created, so
  changing it moves nothing that exists. Home Assistant is played on the
  broker side of the mock client.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:MQTT-046
  Scenario: A lamp moves to the cluster's device and back, keeping its topics and its commands
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should eventually have string field "device.name" = "DALI controller ctl1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/cluster_device" at "/api/v1/settings/home-assistant" should eventually be "hall"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"cluster"} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    And the JSON pointer "/ha_device" should be "cluster"
    And the MQTT config on "homeassistant/light/ctl1/a0_vl_1/config" should eventually move to device "dali-cluster-d0bebf32" through an empty retained config
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should have string field "unique_id" = "ctl1_a0_vl_1"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should have string field "command_topic" = "dali/ctl1/a0/vl/1/set"
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should have string field "state_topic" = "dali/ctl1/a0/vl/1/state"
    And no MQTT publish on "dali/ctl1/a0/vl/1/state" since noted should be empty
    And no MQTT publish on "dali/ctl1/a0/vl/1/availability" since noted should be empty
    And no MQTT publish on "dali/ctl1/availability" since noted should be empty
    Given a successful target-state script for level 90 on short address 0
    When Home Assistant publishes {"state":"ON","brightness":90} on "dali/ctl1/a0/vl/1/set"
    Then the virtual lamp 1 level on adapter 0 should eventually be 90
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"controller"} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    And the MQTT config on "homeassistant/light/ctl1/a0_vl_1/config" should eventually move to device "ctl1" through an empty retained config

  @id:MQTT-047
  Scenario: A group moves to the cluster's device and back
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_group_7/config" should eventually have string field "unique_id" = "ctl1_a0_group_7"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/cluster_device" at "/api/v1/settings/home-assistant" should eventually be "hall"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"cluster"} to "/api/v1/adapters/0/groups/7"
    Then the response status should be 200
    And the JSON pointer "/ha_device" should be "cluster"
    And the MQTT config on "homeassistant/light/ctl1/a0_group_7/config" should eventually move to device "dali-cluster-d0bebf32" through an empty retained config
    And no MQTT publish on "dali/ctl1/a0/group/7/state" since noted should be empty
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"controller"} to "/api/v1/adapters/0/groups/7"
    Then the response status should be 200
    And the MQTT config on "homeassistant/light/ctl1/a0_group_7/config" should eventually move to device "ctl1" through an empty retained config

  @id:MQTT-048
  Scenario: The scene select moves to the cluster's device under its controller's name and back
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/select/ctl1/a0_scene_select/config" should eventually have string field "unique_id" = "ctl1_a0_scene_select"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/cluster_device" at "/api/v1/settings/home-assistant" should eventually be "hall"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"scene_select_ha_device":"cluster"} to "/api/v1/adapters/0"
    Then the response status should be 200
    And the JSON pointer "/scene_select_ha_device" should be "cluster"
    And the MQTT config on "homeassistant/select/ctl1/a0_scene_select/config" should eventually move to device "dali-cluster-d0bebf32" through an empty retained config
    And the MQTT payload on "homeassistant/select/ctl1/a0_scene_select/config" should have string field "name" = "Scenes ctl1"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"scene_select_ha_device":"controller"} to "/api/v1/adapters/0"
    Then the response status should be 200
    And the MQTT config on "homeassistant/select/ctl1/a0_scene_select/config" should eventually move to device "ctl1" through an empty retained config
    And the MQTT payload on "homeassistant/select/ctl1/a0_scene_select/config" should have string field "name" = "Scenes"

  @id:MQTT-049
  Scenario: Every entity of an input device moves to the cluster's device and back together
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1,3"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "unique_id" = "ctl1_a0_in0_0"
    And the MQTT payload on "homeassistant/binary_sensor/ctl1/a0_in0_1/config" should eventually have string field "unique_id" = "ctl1_a0_in0_1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/cluster_device" at "/api/v1/settings/home-assistant" should eventually be "hall"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"cluster"} to "/api/v1/adapters/0/input-devices/0"
    Then the response status should be 200
    And the JSON pointer "/ha_device" should be "cluster"
    And the MQTT config on "homeassistant/event/ctl1/a0_in0_0/config" should eventually move to device "dali-cluster-d0bebf32" through an empty retained config
    And the MQTT config on "homeassistant/binary_sensor/ctl1/a0_in0_1/config" should eventually move to device "dali-cluster-d0bebf32" through an empty retained config
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/ctl1/a0/in/0/0/state" should have string field "event_type" = "short_press"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"controller"} to "/api/v1/adapters/0/input-devices/0"
    Then the response status should be 200
    And the MQTT config on "homeassistant/event/ctl1/a0_in0_0/config" should eventually move to device "ctl1" through an empty retained config
    And the MQTT config on "homeassistant/binary_sensor/ctl1/a0_in0_1/config" should eventually move to device "ctl1" through an empty retained config

  @id:MQTT-050
  Scenario: A node outside a cluster shows an entity set to the cluster under its controller
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should eventually have string field "device.name" = "DALI controller ctl1"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"ha_device":"cluster"} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    And the JSON pointer "/ha_device" should be "cluster"
    And for 1500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    And no MQTT publish on "homeassistant/light/ctl1/a0_vl_1/config" since noted should be empty

  @id:MQTT-051
  Scenario: The default for new entities places a lamp created after it and moves no lamp that existed
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PATCH JSON {"new_entities_ha_device":"cluster"} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    And the JSON pointer "/new_entities_ha_device" should be "cluster"
    And the JSON pointer "/cluster_device" should be "hall"
    When I send a GET request to "/api/v1/adapters/0/virtual-lamps/1"
    Then the JSON pointer "/ha_device" should be "controller"
    When I PATCH JSON {"name":"Desk"} to "/api/v1/adapters/0/virtual-lamps/2"
    Then the response status should be 200
    And the JSON pointer "/ha_device" should be "cluster"
    When I PATCH JSON {"new_entities_ha_device":"controller"} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    When I send a GET request to "/api/v1/adapters/0/virtual-lamps/2"
    Then the JSON pointer "/ha_device" should be "cluster"

  @id:MQTT-052
  Scenario: A device that is neither the controller nor the cluster is refused
    When I PATCH JSON {"ha_device":"elsewhere"} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 422
    When I PATCH JSON {"new_entities_ha_device":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 422

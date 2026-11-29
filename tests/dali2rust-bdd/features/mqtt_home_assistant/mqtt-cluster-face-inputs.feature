@stage-I6
Feature: MQTT/HA — the cluster's face shows every node's input devices to Home Assistant

  The face publishes the input devices of every node that shares its input
  events: each instance under the unique_id and discovery topic its own node
  uses, on the face's state topic, in the cluster's device, available while the
  node's input devices are heard whole. A neighbour's event reaches Home
  Assistant on that topic with the field set of a local event. A node whose
  input devices the face shows publishes none of its own; a node that does not
  share keeps its own. The scenarios play the neighbours on the cluster hub in
  frames of the production codec and Home Assistant on the broker side of the
  mock client.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:MQTT-033
  Scenario: The face publishes a neighbour's input instance under the neighbour's own identity on the cluster's topics
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should carry 1 publish on "dali/dali-cluster-d0bebf32/n1/in/availability" within the face's first pass
    And MQTT should have a retained "offline" on "dali/dali-cluster-d0bebf32/n1/in/availability"
    When the board "02:00:00:0a:0b:02" sends input info page 0 of set 1 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":1,"ha_entity":true},{"instance":[3,0],"instance_type":1}]
    Then the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "unique_id" = "site-b_a0_in3_0"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "object_id" = "a0_in3_0"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "name" = "Hall panel 0"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "state_topic" = "dali/dali-cluster-d0bebf32/n1/a0/in/3/0/state"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "device.name" = "DALI cluster hall"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should list availability topic "dali/dali-cluster-d0bebf32/availability"
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should list availability topic "dali/dali-cluster-d0bebf32/n1/in/availability"
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/n1/in/availability"

  @id:MQTT-034
  Scenario: A neighbour's press reaches Home Assistant on the topic its discovery names
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends input info page 0 of set 1 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":1,"ha_entity":true},{"instance":[3,0],"instance_type":1}]
    Then MQTT should carry 1 publish on "homeassistant/event/site-b/a0_in3_0/config" within the face's first pass
    And the MQTT payload on "homeassistant/event/site-b/a0_in3_0/config" should have string field "state_topic" = "dali/dali-cluster-d0bebf32/n1/a0/in/3/0/state"
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":3,"instance":0,"instance_type":1,"groups":[null,null,null],"scheme":2,"kind":"button","event_info":2,"value":2} twice with one sequence number
    Then the MQTT payload on "dali/dali-cluster-d0bebf32/n1/a0/in/3/0/state" should have string field "event_type" = "short_press"
    And MQTT should have exactly 1 publish on "dali/dali-cluster-d0bebf32/n1/a0/in/3/0/state"
    And the last MQTT publish on "dali/dali-cluster-d0bebf32/n1/a0/in/3/0/state" should not be retained

  @id:MQTT-035
  Scenario: The face's own input device moves into the cluster device and back under one identity
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "device.name" = "DALI controller ctl1"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "device.name" = "DALI cluster hall"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should have string field "unique_id" = "ctl1_a0_in0_0"
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/n0/in/availability"
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/dali-cluster-d0bebf32/n0/a0/in/0/0/state" should have string field "event_type" = "short_press"
    And MQTT should have exactly 0 publishes on "dali/ctl1/a0/in/0/0/state"
    And every MQTT publish on "homeassistant/event/ctl1/a0_in0_0/config" should carry a config
    When I PATCH JSON {"show_cluster":false} to "/api/v1/settings/home-assistant"
    Then the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "device.name" = "DALI controller ctl1"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should have string field "unique_id" = "ctl1_a0_in0_0"
    And every MQTT publish on "homeassistant/event/ctl1/a0_in0_0/config" should carry a config

  @id:MQTT-036
  Scenario: A silent neighbour's input devices are unavailable and keep their entity
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends input info page 0 of set 1 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":1,"ha_entity":true},{"instance":[3,0],"instance_type":1}]
    Then MQTT should carry 1 publish on "homeassistant/event/site-b/a0_in3_0/config" within the face's first pass
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/n1/in/availability"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then MQTT should have a retained "offline" on "dali/dali-cluster-d0bebf32/n1/in/availability"
    And MQTT should have exactly 1 publish on "homeassistant/event/site-b/a0_in3_0/config"
    And every MQTT publish on "homeassistant/event/site-b/a0_in3_0/config" should carry a config

  @id:MQTT-037
  Scenario: An instance the neighbour's next whole set no longer holds is retracted and the one it keeps stays
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends input info page 0 of set 1 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":2,"ha_entity":true},{"instance":[3,0],"instance_type":1},{"instance":[3,1],"instance_type":3}]
    Then MQTT should carry 1 publish on "homeassistant/binary_sensor/site-b/a0_in3_1/config" within the face's first pass
    And the MQTT payload on "homeassistant/binary_sensor/site-b/a0_in3_1/config" should have string field "device_class" = "occupancy"
    When the board "02:00:00:0a:0b:02" sends input info page 0 of set 2 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":1,"ha_entity":true},{"instance":[3,0],"instance_type":1}]
    Then MQTT should have a retained "" on "homeassistant/binary_sensor/site-b/a0_in3_1/config"
    And MQTT should have exactly 1 publish on "homeassistant/event/site-b/a0_in3_0/config"

  @id:MQTT-038
  Scenario: A new face session publishes the same discovery bytes for a neighbour's input instance
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends input info page 0 of set 1 as the last page with [{"owner":["site-b","homeassistant"]},{"device":3,"name":"Hall panel","instances":1,"ha_entity":true},{"instance":[3,0],"instance_type":1}]
    Then MQTT should carry 1 publish on "homeassistant/event/site-b/a0_in3_0/config" within the face's first pass
    And MQTT should have exactly 1 publish on "homeassistant/event/site-b/a0_in3_0/config"
    When I PATCH JSON {"show_cluster":false} to "/api/v1/settings/home-assistant"
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "off"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then MQTT should carry 2 publishes on "homeassistant/event/site-b/a0_in3_0/config" within the face's first pass
    And MQTT should have exactly 2 publishes on "homeassistant/event/site-b/a0_in3_0/config"
    And every MQTT publish on "homeassistant/event/site-b/a0_in3_0/config" should carry the same bytes

  @id:MQTT-039
  Scenario: A withdrawn node leaves its input devices to the face while it shares and keeps its own once it stops
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then MQTT should have exactly 1 publish on "homeassistant/event/ctl1/a0_in0_0/config"
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And MQTT should have a retained "" on "homeassistant/select/ctl1/a0_scene_select/config"
    And MQTT should have exactly 1 publish on "homeassistant/event/ctl1/a0_in0_0/config"
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then MQTT should carry no publish on "dali/ctl1/a0/in/0/0/state" within 600 ms
    When I PATCH JSON {"share_input_events":false} to "/api/v1/cluster"
    Then MQTT should have exactly 2 publishes on "homeassistant/event/ctl1/a0_in0_0/config"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should have string field "device.name" = "DALI controller ctl1"
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/ctl1/a0/in/0/0/state" should have string field "event_type" = "short_press"

  @id:MQTT-040
  Scenario: The face retracts its own input device once it stops exposing input devices
    When I PATCH JSON {"expose_input_devices":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    Given the mock bus answers a control-device scan with a device at address 0 holding instance types "1"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "device.name" = "DALI controller ctl1"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the MQTT payload on "homeassistant/event/ctl1/a0_in0_0/config" should eventually have string field "device.name" = "DALI cluster hall"
    When I PATCH JSON {"expose_input_devices":false} to "/api/v1/settings/home-assistant"
    Then MQTT should have a retained "" on "homeassistant/event/ctl1/a0_in0_0/config"
    And MQTT should have a retained "" on "dali/dali-cluster-d0bebf32/n0/a0/in/0/0/state"

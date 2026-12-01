@stage-I6
Feature: MQTT/HA — every node keeps its own entities beside the cluster's face

  Every node of a cluster publishes its own lamps, groups, scene select and
  input devices to Home Assistant exactly as it does without a cluster: the
  same unique_ids, topics, availability, device and last will. The face — the
  lowest live node whose setting "publish the cluster's channels and scenes"
  is on — publishes only what
  no single node has: the cluster's channels and its scene select. The
  scenarios play the neighbours on the cluster hub in frames of the production
  codec and Home Assistant on the broker side of the mock client.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:MQTT-030
  Scenario: A node beside a face keeps its lamp, group and scene select byte for byte
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should eventually have string field "unique_id" = "ctl1_a0_vl_1"
    And the MQTT payload on "homeassistant/light/ctl1/a0_group_7/config" should eventually have string field "unique_id" = "ctl1_a0_group_7"
    And the MQTT payload on "homeassistant/select/ctl1/a0_scene_select/config" should eventually have string field "unique_id" = "ctl1_a0_scene_select"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And for 1500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    And the MQTT session should carry a retained last will on "dali/ctl1/availability"
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/availability"

  @id:MQTT-042
  Scenario: A node's discovery does not change when it becomes the face, and a cluster without channels or scenes has no device
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should eventually have string field "state_topic" = "dali/ctl1/a0/vl/1/state"
    And the MQTT payload on "homeassistant/light/ctl1/a0_group_7/config" should eventually have string field "unique_id" = "ctl1_a0_group_7"
    And the MQTT payload on "homeassistant/select/ctl1/a0_scene_select/config" should eventually have string field "unique_id" = "ctl1_a0_scene_select"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/availability"
    And for 3500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    And the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    And MQTT should have a retained "" on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    And MQTT should have no discovery config of cluster "hall" but the retracted scene select
    And MQTT should have exactly 1 publish on "dali/ctl1/availability"
    And the MQTT session should carry a retained last will on "dali/ctl1/availability"
    When I POST JSON {"number":1,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the response status should be 201
    And this controller should eventually publish 1 discovery config of cluster "hall"
    When I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/1"
    Then the response status should be 204
    And this controller should eventually publish 0 discovery configs of cluster "hall"
    And MQTT should have exactly 3 publishes on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:MQTT-043
  Scenario: A node's discovery does not change when a face appears and leaves
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And adapter 0 desired membership includes virtual lamp 1 in group 7
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_group_7/config" should eventually have string field "unique_id" = "ctl1_a0_group_7"
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the MQTT publishes so far are noted
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And for 1500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "off"
    And for 1500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/availability"

  @id:MQTT-044
  Scenario: A face whose scene was deleted while its broker session was down retracts the scene select in the next session
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When I POST JSON {"number":1,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the response status should be 201
    And this controller should eventually publish 1 discovery config of cluster "hall"
    When the MQTT broker drops the session and refuses new ones
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/1"
    Then the response status should be 204
    When the MQTT broker accepts sessions again
    Then the MQTT broker should eventually observe 2 connects
    And this controller should eventually publish 0 discovery configs of cluster "hall"

  @id:MQTT-045 @wip
  Scenario: A face whose channel was deleted while its broker session was down retracts the channel in the next session
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When I POST JSON {"number":1,"name":"Hall"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    And this controller should eventually publish 1 discovery config of cluster "hall"
    When the MQTT broker drops the session and refuses new ones
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/channels/1"
    Then the response status should be 204
    When the MQTT broker accepts sessions again
    Then the MQTT broker should eventually observe 2 connects
    And this controller should eventually publish 0 discovery configs of cluster "hall"

  @id:MQTT-035
  Scenario: The face's own input device stays under its controller and publishes on its own topic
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
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/availability"
    When a 24-bit input event frame 00 80 02 is observed on the bus
    Then the MQTT payload on "dali/ctl1/a0/in/0/0/state" should have string field "event_type" = "short_press"
    And every MQTT publish on "homeassistant/event/ctl1/a0_in0_0/config" should carry the same bytes

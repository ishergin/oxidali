@stage-I6
Feature: MQTT/HA — the cluster's face shows every node to Home Assistant

  One node of a cluster, the face, publishes every node's lamps to Home
  Assistant under the unique_id and discovery topic their own node used, on the
  face's command and state topics, in one device that is the cluster. The face
  in force is the lowest live node whose "show the cluster" setting is on; every
  other node withdraws its own lamps and groups. A lamp whose state is unknown
  or stale is unavailable, never off, and a command to a neighbour's lamp goes
  to the cluster as a cluster command. The scenarios play the neighbours on the
  cluster hub in frames of the production codec and Home Assistant on the
  broker side of the mock client.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:MQTT-029
  Scenario: The face publishes a neighbour's lamp under the neighbour's own identity on the cluster's topics
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"owner":"site-b"},{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"on","level":180}]
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should have string field "unique_id" = "site-b_a0_vl_1"
    And the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should have string field "state_topic" = "dali/dali-cluster-d0bebf32/n1/a0/vl/1/state"
    And the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should have string field "device.name" = "DALI cluster hall"
    And the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should list availability topic "dali/dali-cluster-d0bebf32/availability"
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/n1/vl/1/availability"
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/availability"
    And the MQTT session should carry a retained last will on "dali/dali-cluster-d0bebf32/availability"

  @id:MQTT-030
  Scenario: A node that hears a lower node show the cluster withdraws its groups and scene select and keeps its lamp's entity
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And the JSON pointer "/own/home_assistant_face/node" at "/api/v1/cluster/status" should eventually be "0"
    And MQTT should have a retained "" on "homeassistant/select/ctl1/a0_scene_select/config"
    And the MQTT session should carry a retained last will on "dali/ctl1/availability"
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/availability"

  @id:MQTT-031
  Scenario: A Home Assistant command to a neighbour's lamp on the face's topic goes to the cluster as a cluster command
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"owner":"site-b"},{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should have string field "command_topic" = "dali/dali-cluster-d0bebf32/n1/a0/vl/1/set"
    When the cluster hub sets aside what this controller has sent so far
    And Home Assistant publishes {"state":"ON"} on "dali/dali-cluster-d0bebf32/n1/a0/vl/1/set"
    Then the cluster hub should carry from this controller the command {"lamp":[1,0,1],"power":"on","source":"home_assistant"} twice with one sequence number

  @id:MQTT-041
  Scenario: A Home Assistant command to a neighbour's lamp is not sent when that neighbour announced it takes no single lamps
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b" announcing {"accept_single_lamps":false,"share_input_events":true}
    Then the JSON pointer "/nodes/0/accepts_lamps" at "/api/v1/cluster/status" should eventually be "false"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"owner":"site-b"},{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the MQTT payload on "homeassistant/light/site-b/a0_vl_1/config" should have string field "command_topic" = "dali/dali-cluster-d0bebf32/n1/a0/vl/1/set"
    When the cluster hub sets aside what this controller has sent so far
    And Home Assistant publishes {"state":"ON"} on "dali/dali-cluster-d0bebf32/n1/a0/vl/1/set"
    Then the cluster hub should carry no command from this controller within 1000 ms

  @id:MQTT-032
  Scenario: A neighbour's lamp whose state is unknown is unavailable and never published off
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"owner":"site-b"},{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"unknown"}]
    Then MQTT should have a retained "offline" on "dali/dali-cluster-d0bebf32/n1/vl/1/availability"
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/n1/a0/vl/1/state"

@stage-I6
Feature: Cluster — which node shows the cluster to Home Assistant

  The Home Assistant setting "show the cluster" is off by default. A node says
  in its hello whether it is on: on every change, and in answer to a node heard
  anew. The face in force is the lowest live node with the setting on; a node
  that wants the face and hears a lower one wanting it too shows the conflict,
  and a face that falls silent is shown silent while the others stay withdrawn.
  The scenarios play the neighbours on the cluster hub in frames of the
  production codec.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:CLU-340
  Scenario: The setting is off by default, a hello says so, and turning it on is said at once
    When I send a GET request to "/api/v1/settings/home-assistant"
    Then the JSON pointer "/show_cluster" should be false
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    And the cluster hub should carry a hello from this controller with the Home Assistant face off
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then the response status should be 200
    And the cluster hub should carry a hello from this controller with the Home Assistant face on

  @id:CLU-341
  Scenario: A neighbour's hello is answered with this node's flag, and the neighbour's flag is shown
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the cluster hub sets aside what this controller has sent so far
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the cluster hub should carry a hello from this controller with the Home Assistant face on
    And the JSON pointer "/nodes/0/home_assistant_face" at "/api/v1/cluster/status" should eventually be "false"
    And the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"

  @id:CLU-342
  Scenario: Two nodes that both show the cluster — the lower one is the face and the higher one shows the conflict
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "conflict"
    And the JSON pointer "/own/home_assistant_face/node" at "/api/v1/cluster/status" should eventually be "0"
    And the JSON pointer "/home_assistant/cluster_face/state" at "/api/v1/controller" should eventually be "conflict"

  @id:CLU-343
  Scenario: A face that falls silent is shown silent and this node keeps its own discovery withdrawn
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "face_silent"
    And the MQTT session should carry a retained last will on "dali/ctl1/availability"
    And MQTT should have a retained "" on "homeassistant/select/ctl1/a0_scene_select/config"

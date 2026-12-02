@stage-I6
Feature: Cluster — which node publishes the cluster's channels and scenes to Home Assistant

  The Home Assistant setting "publish the cluster's channels and scenes"
  (show_cluster) is off by default. A node says
  in its hello whether it is on: on every change, and in answer to a node heard
  anew. The face — the lowest live node with the setting on — publishes the
  cluster's channels and scene select; every other node shows which node that
  is. When the face falls silent, the next live node with the setting on
  publishes the same entities on the same topics with the same bytes; with
  none left, a node that saw the face fall silent states the cluster offline.
  Every node keeps its own discovery whatever the face does. The scenarios
  play the neighbours on the cluster hub in frames of the production codec, or
  run a second controller on the same hub.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And the Home Assistant bridge is enabled with controller id "ctl1"

  @id:CLU-350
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

  @id:CLU-351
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

  @id:CLU-368
  Scenario: A second node with the setting on takes over a silent face's channel and scene select byte for byte
    Given a second controller runs on the cluster hub as board "02:00:00:0a:0b:02" at "10.0.0.2" with controller id "ctl0"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    And the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I POST JSON {"number":16,"name":"Hall"} to "/api/v1/cluster/channels"
    And I POST JSON {"number":16,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the second controller should eventually publish 2 discovery configs of cluster "hall"
    And the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" on the second controller should eventually be "publishing"
    And the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And the JSON pointer "/own/home_assistant_face/node" at "/api/v1/cluster/status" should eventually be "0"
    And the JSON pointer "/home_assistant/cluster_face/state" at "/api/v1/controller" should eventually be "another_node_publishes"
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/availability"
    When the second controller falls silent on the cluster hub
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And this controller should eventually publish every topic of cluster "hall" with the bytes the second controller published there
    And MQTT should have a retained "online" on "dali/dali-cluster-d0bebf32/availability"
    And MQTT should have exactly 1 publish on "dali/dali-cluster-d0bebf32/availability"

  @id:CLU-369
  Scenario: A face that falls silent with no successor is stated offline and this node keeps its own discovery
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a successful target-state script for level 180 on short address 0
    When I PUT JSON {"power":"on","level":180} to "/api/v1/adapters/0/physical-devices/0/target-state"
    Then the response status should be 200
    And the MQTT payload on "homeassistant/light/ctl1/a0_vl_1/config" should eventually have string field "unique_id" = "ctl1_a0_vl_1"
    When the MQTT publishes so far are noted
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And MQTT should have exactly 0 publishes on "dali/dali-cluster-d0bebf32/availability"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "off"
    And MQTT should have a retained "offline" on "dali/dali-cluster-d0bebf32/availability"
    And for 1500 ms every discovery config of "ctl1" should carry the bytes it held when noted
    And the MQTT session should carry a retained last will on "dali/ctl1/availability"
    And MQTT should have exactly 1 publish on "dali/dali-cluster-d0bebf32/availability"

  @id:CLU-370
  Scenario: A node that takes over from a dead face retracts the scene select the dead face left behind
    Given a second controller runs on the cluster hub as board "02:00:00:0a:0b:02" at "10.0.0.2" with controller id "ctl0"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I POST JSON {"number":16,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the response status should be 201
    And the second controller should eventually publish 1 discovery config of cluster "hall"
    And the cluster hub should carry an info page from the second controller with {"scene_select_homes":2} within 4000 ms
    When the second controller loses its broker
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/16"
    Then the response status should be 204
    When the second controller falls silent on the cluster hub
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the broker should eventually hold 0 discovery configs of cluster "hall" once this controller has published over the second controller
    And the second controller should have published 1 time on discovery configs of cluster "hall"

  @id:CLU-371
  Scenario: A node that takes over from a dead face retracts a channel the dead face left behind
    Given a second controller runs on the cluster hub as board "02:00:00:0a:0b:02" at "10.0.0.2" with controller id "ctl0"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster" on the second controller
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I POST JSON {"number":16,"name":"Hall"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    And the second controller should eventually publish 1 discovery config of cluster "hall"
    When the second controller loses its broker
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/channels/16"
    Then the response status should be 204
    When the second controller falls silent on the cluster hub
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the broker should eventually hold 0 discovery configs of cluster "hall" once this controller has published over the second controller
    And the second controller should have published 1 time on discovery configs of cluster "hall"

  @id:CLU-400
  Scenario: A node that takes over from a dead face keeps the scene select while the node of its scenes is not heard yet
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel_tombstone":3,"mark":[1,48879]},{"scene_select_homes":4}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch3_1_0000beef/config"
    And MQTT should have exactly 0 publishes on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    When a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the cluster status should eventually show node 2 heard
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with [{"scene":32,"mark":[1,7],"name":"Evening"}]
    Then this controller should eventually publish 1 discovery config of cluster "hall"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-401
  Scenario: A face keeps unheard nodes in its select's homes and follows a same-named scene to another node while the select's options stay the same
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"scene_select_homes":4}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When I POST JSON {"number":16,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":6} within 4000 ms
    When I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/16"
    And a board "02:00:00:0a:0b:04" at "10.0.0.4" pulses as node 3 of cluster "hall" for installation "site-d"
    Then the cluster status should eventually show node 3 heard
    When the board "02:00:00:0a:0b:04" sends info page 0 of set 1 as the last page with [{"scene":48,"mark":[1,9],"name":"Evening"}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":12} within 4000 ms
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    When the board "02:00:00:0a:0b:04" sends info page 0 of set 2 as the last page with []
    And a board "02:00:00:0a:0b:05" at "10.0.0.5" pulses as node 4 of cluster "hall" for installation "site-e"
    Then the cluster status should eventually show node 4 heard
    When the board "02:00:00:0a:0b:05" sends info page 0 of set 1 as the last page with [{"scene":64,"mark":[1,11],"name":"Evening"}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":20} within 4000 ms
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-402
  Scenario: A node that takes over from a dead face keeps the scene select while the node of its scenes is silent
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/1/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:03" stops pulsing
    Then the JSON pointer "/nodes/1/source" at "/api/v1/cluster/info" should eventually be "stale"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel_tombstone":3,"mark":[1,48879]},{"scene_select_homes":4}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch3_1_0000beef/config"
    And MQTT should have exactly 0 publishes on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-403
  Scenario: A node that takes over from a dead face retracts the emptied scene select only on a set its node sent after the takeover
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/1/set" at "/api/v1/cluster/info" should eventually be "1"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel_tombstone":3,"mark":[1,48879]},{"scene_select_homes":4}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch3_1_0000beef/config"
    And MQTT should have exactly 0 publishes on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 2 as the last page with []
    Then MQTT should have a retained "" on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-404
  Scenario: The face empties the topic of a recreated channel's tombstone and keeps the new channel
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":0,"mark":[2,8],"name":"Hall"},{"channel_tombstone":0,"mark":[1,7]}]
    Then MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch0_1_00000007/config"
    And this controller should eventually publish 1 discovery config of cluster "hall"
    And the MQTT payload on "homeassistant/light/dali-cluster-d0bebf32/ch0_2_00000008/config" should have string field "name" = "Hall"

  @id:CLU-405
  Scenario: The face keeps a live channel whose birth mark its home still holds as a tombstone
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":0,"mark":[1,7],"name":"Hall"},{"channel_tombstone":0,"mark":[1,7]}]
    Then this controller should eventually publish 1 discovery config of cluster "hall"
    And MQTT should have exactly 1 publish on "homeassistant/light/dali-cluster-d0bebf32/ch0_1_00000007/config"

  @id:CLU-406
  Scenario: A face keeps its scene select while the node of its scenes is silent even when that node's last set has no scenes
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"scene":16,"mark":[1,5],"name":"Evening"}]
    Then this controller should eventually publish 1 discovery config of cluster "hall"
    When the MQTT broker drops the session and refuses new ones
    And the board "02:00:00:0a:0b:02" sends info page 0 of set 2 as the last page with [{"channel_tombstone":16,"mark":[1,7]}]
    Then the JSON pointer "/nodes/1/set" at "/api/v1/cluster/info" should eventually be "2"
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/nodes/1/source" at "/api/v1/cluster/info" should eventually be "stale"
    When the MQTT broker accepts sessions again
    Then MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch16_1_00000007/config"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-407
  Scenario: A node that takes over from a dead face whose latest info set it did not receive whole keeps the emptied scene select
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/1/set" at "/api/v1/cluster/info" should eventually be "1"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel_tombstone":3,"mark":[1,48879]},{"scene_select_homes":4}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 2 as a page before the last with [{"scene_select_homes":12}]
    And the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch3_1_0000beef/config"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 2 as the last page with [{"channel_tombstone":32,"mark":[1,7]}]
    Then MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch32_1_00000007/config"
    And MQTT should have exactly 0 publishes on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-408
  Scenario: A face whose Home Assistant face is turned off keeps announcing its select's homes until the new face's set carries them
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the cluster status should eventually show node 2 heard
    When the board "02:00:00:0a:0b:03" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When a board "02:00:00:0a:0b:04" at "10.0.0.4" pulses as node 3 of cluster "hall" for installation "site-d"
    Then the cluster status should eventually show node 3 heard
    When the board "02:00:00:0a:0b:04" sends info page 0 of set 1 as the last page with [{"scene":48,"mark":[1,9],"name":"Evening"}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":8} within 4000 ms
    When I PATCH JSON {"show_cluster":false} to "/api/v1/settings/home-assistant"
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When the cluster hub sets aside what this controller has sent so far
    And I POST JSON {"number":16,"name":"Hall"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    And the cluster hub should carry an info page from this controller with {"scene_select_homes":8} within 4000 ms
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with [{"scene_select_homes":8}]
    Then the cluster hub should carry an info set from this controller without a scene select's homes within 4000 ms

  @id:CLU-409
  Scenario: A face that a lower-numbered node takes over from keeps announcing its select's homes until the new face's set carries them
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When a board "02:00:00:0a:0b:04" at "10.0.0.4" pulses as node 3 of cluster "hall" for installation "site-d"
    Then the cluster status should eventually show node 3 heard
    When the board "02:00:00:0a:0b:04" sends info page 0 of set 1 as the last page with [{"scene":48,"mark":[1,9],"name":"Evening"}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":8} within 4000 ms
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    And the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When the cluster hub sets aside what this controller has sent so far
    And I POST JSON {"number":16,"name":"Hall"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    And the cluster hub should carry an info page from this controller with {"scene_select_homes":8} within 4000 ms
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"scene_select_homes":8}]
    Then the cluster hub should carry an info set from this controller without a scene select's homes within 4000 ms

  @id:CLU-410
  Scenario: A node turned into the face after the former face stepped down keeps the emptied scene select while a node of the former face's homes is unheard
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"scene_select_homes":8}]
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "off"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I POST JSON {"number":16,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the response status should be 201
    And the cluster hub should carry an info page from this controller with {"scene_select_homes":10} within 8000 ms
    And this controller should eventually publish 1 discovery config of cluster "hall"
    When the MQTT publishes so far are noted
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/16"
    Then the response status should be 204
    And for 3000 ms every discovery config of "dali-cluster-d0bebf32" should carry the bytes it held when noted

  @id:CLU-411
  Scenario: A node that takes over from a dead face whose newer set lost its first page keeps the emptied scene select, also once the dead face is forgotten
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" sends info page 1 of set 2 as the last page with [{"scene_select_homes":8}]
    And the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with [{"scene":32,"mark":[1,7],"name":"Evening"}]
    Then this controller should eventually publish 1 discovery config of cluster "hall"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 2 as the last page with [{"channel_tombstone":32,"mark":[1,7]}]
    Then MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch32_1_00000007/config"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"
    When the MQTT publishes so far are noted
    And I send a DELETE request to "/api/v1/cluster/nodes/0"
    Then the response status should be 204
    And for 3000 ms every discovery config of "dali-cluster-d0bebf32" should carry the bytes it held when noted

  @id:CLU-412
  Scenario: A face takes the homes of a former face's set that was arriving when it took over once that set arrives whole
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    And I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face on
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "another_node_publishes"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" sends info page 1 of set 2 as the last page with [{"scene_select_homes":8}]
    And the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 1 as the last page with [{"scene":32,"mark":[1,7],"name":"Evening"}]
    Then this controller should eventually publish 1 discovery config of cluster "hall"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 3 as the last page with [{"scene_select_homes":8}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":12} within 8000 ms
    When the board "02:00:00:0a:0b:03" sends info page 0 of set 2 as the last page with [{"channel_tombstone":32,"mark":[1,7]}]
    Then MQTT should have a retained "" on "homeassistant/light/dali-cluster-d0bebf32/ch32_1_00000007/config"
    And MQTT should have exactly 1 publish on "homeassistant/select/dali-cluster-d0bebf32/scene_select/config"

  @id:CLU-413
  Scenario: A face takes the homes a former face announces in a set that arrives after it took over
    When I PATCH JSON {"cluster_name":"hall","node_number":1,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 0 of cluster "hall" for installation "site-a"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with []
    Then the JSON pointer "/nodes/0/set" at "/api/v1/cluster/info" should eventually be "1"
    When the board "02:00:00:0a:0b:02" says hello with the Home Assistant face off
    And I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then the JSON pointer "/own/home_assistant_face/state" at "/api/v1/cluster/status" should eventually be "publishing"
    And the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I POST JSON {"number":16,"name":"Evening"} to "/api/v1/cluster/scenes"
    Then the response status should be 201
    And the cluster hub should carry an info page from this controller with {"scene_select_homes":2} within 8000 ms
    And this controller should eventually publish 1 discovery config of cluster "hall"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 2 as the last page with [{"scene_select_homes":8}]
    Then the cluster hub should carry an info page from this controller with {"scene_select_homes":10} within 8000 ms
    When the MQTT publishes so far are noted
    And I DELETE JSON {"revision":1} to "/api/v1/cluster/scenes/16"
    Then the response status should be 204
    And for 3000 ms every discovery config of "dali-cluster-d0bebf32" should carry the bytes it held when noted

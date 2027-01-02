@stage-I6
Feature: Cluster — a channel without lamps is one on and off for every controller

  A channel made as a switch has no lamps. It remembers an on and an off, and
  any key, rule, request or Home Assistant of any node moves it for all. The
  nodes tell each other its state directly. The keys that go by it shine alike
  on every controller. Both controllers here are the whole production stack,
  each with a line and a button of its own.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And a DALI bus with buttons at addresses "5"
    And button 5 has indicators fitted
    And in-memory slice persistence is enabled for the host stack
    And the controller under test runs on this bus
    And a neighbour board "02:00:00:0a:0b:02" at "10.0.0.2" with a lit button at address 5 runs on the cluster hub
    When button 5 is found and its settings are read
    And I turn to the neighbour
    And button 5 is found and its settings are read
    And I turn to this controller
    And this controller and the neighbour are nodes 0 and 1 of one cluster
    And I POST JSON {"number":4,"name":"Party","kind":"switch"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    And the JSON pointer "/kind" should be "switch"
    And channel 4 is eventually called "Party" by the neighbour
    When I set the indicator of key 1 of button 5 to {"mode":"own","channel":4}
    And I turn to the neighbour
    And I set the indicator of key 2 of button 5 to {"mode":"own","channel":4}
    And I turn to this controller

  @id:CLU-433
  Scenario: Keys of two controllers flip one switch, and both shine alike
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually "2"
    When a person holds key 2 of button 5 of the neighbour for 200 ms
    Then the lit indicators of button 5 on this bus are eventually ""
    And the lit indicators of button 5 of the neighbour are eventually ""
    When I PUT JSON {"power":"on"} to "/api/v1/cluster/channels/4/target-state"
    Then the response status should be 200
    And the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually "2"
    When I turn to the neighbour
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/4" should eventually be "true"
    And the JSON pointer "/kind" at "/api/v1/cluster/channels/4" should eventually be "switch"

  @id:CLU-434
  Scenario: A controller that restarts takes the switch from its neighbour, and it is off once every controller restarted
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 of the neighbour are eventually "2"
    When this controller loses power
    And this controller is switched on again
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/4" should eventually be "true"
    And the lit indicators of button 5 on this bus are eventually "1"
    When this controller loses power
    And the neighbour loses power
    And this controller is switched on again
    And the neighbour is switched on again
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/4" should eventually be "false"
    And the lit indicators of button 5 on this bus are eventually ""
    And the lit indicators of button 5 of the neighbour are eventually ""
    When a person holds key 2 of button 5 of the neighbour for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"

  @id:CLU-435
  Scenario: Without a network each controller goes on by itself, and the latest press stands once it is back
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 of the neighbour are eventually "2"
    When the network goes down
    And a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually ""
    When a person holds key 2 of button 5 of the neighbour for 200 ms
    Then the lit indicators of button 5 of the neighbour are eventually ""
    When a person holds key 2 of button 5 of the neighbour for 200 ms
    Then the lit indicators of button 5 of the neighbour are eventually "2"
    And the lit indicators of button 5 on this bus stay "" for 500 ms
    When the network is back
    Then the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually "2"

  @id:CLU-436
  Scenario: A switch takes no lamps and no brightness, and only a channel is made one
    When I link channel 4 to group 3
    Then the response status should be 409
    And the JSON field "message" should be "cluster_channel_is_a_switch"
    When I put virtual lamp 1 into channel 4
    Then the response status should be 409
    And the JSON field "message" should be "cluster_channel_is_a_switch"
    When I PUT JSON {"level":100} to "/api/v1/cluster/channels/4/target-state"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_command_unsupported"
    When I POST JSON {"name":"Hall","kind":"relay"} to "/api/v1/cluster/channels"
    Then the response status should be 422
    When I POST JSON {"name":"Hall","kind":"switch"} to "/api/v1/cluster/scenes"
    Then the response status should be 400
    And the JSON field "error" should be "unknown_field"

  @id:CLU-437
  Scenario: A rule reads the switch and turns it
    When I PUT JSON {"base_revision":0,"source":"rule \"party\" {\n  when http trigger\n  if cluster.channel(4) all_off\n  do cluster.channel(4).on()\n}\nrule \"told\" {\n  when cluster.channel(4) becomes any_on\n  do log(\"told\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I POST JSON {} to "/api/v1/rules/party/run"
    Then the response status should be 202
    And the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually "2"
    And the rule "told" eventually has fired 1 time
    And the rule "party" should have fired 1 time
    When I POST JSON {} to "/api/v1/rules/party/run"
    Then the last operation eventually succeeds
    And within 3 seconds the stats pointer "/rules/conditions_rejected" reaches 1
    And the rule "party" should have fired 1 time

  @id:CLU-447
  Scenario: A controller without a network address knows its switch and turns it by key, by rule and by request
    When I PUT JSON {"base_revision":0,"source":"rule \"party\" cooldown 0ms {\n  when http trigger\n  do cluster.channel(4).toggle()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When this controller loses its network address
    And this controller loses power
    And this controller is switched on again
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "no_address"
    And the JSON pointer "/state/on" at "/api/v1/cluster/channels/4" should eventually be "false"
    When I POST JSON {} to "/api/v1/rules/party/run"
    Then the response status should be 202
    And the lit indicators of button 5 on this bus are eventually "1"
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually ""
    When I PUT JSON {"power":"on"} to "/api/v1/cluster/channels/4/target-state"
    Then the response status should be 200
    And the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually ""
    When this controller has its network address again
    And a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually ""
    When a person holds key 1 of button 5 for 200 ms
    Then the lit indicators of button 5 on this bus are eventually "1"
    And the lit indicators of button 5 of the neighbour are eventually "2"

  @id:CLU-438
  Scenario: Home Assistant has the switch once for the whole cluster and turns it with the keys
    Given the Home Assistant bridge is enabled with controller id "ctl1"
    When I PATCH JSON {"show_cluster":true} to "/api/v1/settings/home-assistant"
    Then the switches of cluster "hall" in Home Assistant are eventually "Party"
    And MQTT should have a retained "OFF" on "dali/dali-cluster-d0bebf32/ch/4/state"
    When a person holds key 2 of button 5 of the neighbour for 200 ms
    Then MQTT should have a retained "ON" on "dali/dali-cluster-d0bebf32/ch/4/state"
    When a broker client publishes "OFF" on "dali/dali-cluster-d0bebf32/ch/4/set"
    Then the lit indicators of button 5 on this bus are eventually ""
    And the lit indicators of button 5 of the neighbour are eventually ""
    And MQTT should have a retained "OFF" on "dali/dali-cluster-d0bebf32/ch/4/state"
    When I DELETE JSON {"revision":1} to "/api/v1/cluster/channels/4"
    Then the response status should be 204
    And the switches of cluster "hall" in Home Assistant are eventually ""

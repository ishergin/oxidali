@stage-I6
Feature: Cluster — rules act on the cluster, read its caches and fire on its changes

  A rule's action on a cluster lamp, channel or scene leaves as a cluster
  command of the rules class carrying the chain depth of the activation; one
  naming this node's own number runs as the local target. Conditions read the
  caches of the neighbours, and an unknown value is false. Triggers on a
  neighbour's lamp, channel or input fire on a change from a known value to
  another known value, never on a first appearance, except occupancy: a
  sensor's first report that is not a still repeat is an edge, here as on the
  own wire. A rules command received at the depth limit seeds the chain, so
  the rule it wakes here is cut. A standby fires no cluster trigger and sends nothing. A group of this
  node linked to a channel is read as the channel: group(n) waits for every
  part, group(n, reachable) for the parts of the nodes heard now, and
  group(n, local) reads the own wire. The scenarios play the neighbours on
  the cluster hub in frames of the production codec.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"

  @id:CLU-300
  Scenario: A rule's actions on a channel, a scene and a lamp of the cluster leave as rules commands with their depth
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"},{"scene":17,"mark":[1,6],"name":"Evening"}]
    And the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall","shared":true}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the JSON pointer "/state/power" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "off"
    And the JSON pointer "/name" at "/api/v1/cluster/channels/16" should eventually be "Hall"
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when http trigger\n  do cluster.channel(16).level(200)\n     cluster.scene(17).recall()\n     cluster.lamp(1, 1).on(level=120)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the cluster hub sets aside what this controller has sent so far
    And I POST JSON {} to "/api/v1/rules/far/run"
    Then the response status should be 202
    And the cluster hub should carry from this controller the commands [{"channel":[16,1,5],"level":200,"source":"rules"},{"scene":[17,1,6],"source":"rules"},{"lamp":[1,0,1],"level":120,"source":"rules"}] in this order, each twice with one sequence number
    And within 3 seconds the stats pointer "/rules/cluster_commands_published" reaches 3
    And the rule "far" should have the last outcome "ok"

  @id:CLU-301
  Scenario: A rule naming this node's own number drives the local lamp and sends nothing
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"near\" {\n  when http trigger\n  do cluster.lamp(0, 1).on(level=200)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a DALI mock transport with no response
    When the cluster hub sets aside what this controller has sent so far
    And I POST JSON {} to "/api/v1/rules/near/run"
    Then the response status should be 202
    And the DALI mock transport forward trace should eventually be exactly "00C8"
    And the cluster hub should carry no command from this controller within 1000 ms

  @id:CLU-302
  Scenario: A neighbour's lamp turning on fires its trigger, and the lamp's first appearance does not
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when cluster.lamp(1, 1) turns on\n  do log(\"far\")\n}\nrule \"dark\" {\n  when cluster.lamp(1, 1) turns off\n  do log(\"dark\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"on","level":180}]
    Then the JSON pointer "/state/level" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "180"
    And the JSON pointer "/rules/rules/0/runtime/fire_count" at "/api/v1/rules?format=json" should stay "0" for 1000 ms
    And the rule "dark" should have fired 0 times
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the rule "dark" eventually has fired 1 time
    And the rule "far" should have fired 0 times
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 3 as the last page with [{"lamp":1,"power":"on","level":90}]
    Then the rule "far" eventually has fired 1 time

  @id:CLU-303
  Scenario: A neighbour's press, sent twice with one sequence number, fires its trigger once
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when cluster.input(1, 3, 0) is short_press\n  do log(\"far\")\n}\nrule \"near\" {\n  when input(dev=3, inst=0) is short_press\n  do log(\"near\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":3,"instance":0,"instance_type":1,"groups":[null,null,null],"scheme":2,"kind":"button","event_info":2,"value":2} twice with one sequence number
    Then the rule "far" eventually has fired 1 time
    And the JSON pointer "/cluster/input_events_received_total" at "/api/v1/stats" should eventually be "1"
    And the rule "far" should have fired 1 time
    And the rule "near" should have fired 0 times

  @id:CLU-415
  Scenario: A neighbour's first occupancy report is an edge, as a local sensor's is
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"occupied\" cooldown 0ms {\n  when cluster.input(1, 5, 0) becomes occupied\n  do log(\"o\")\n}\nrule \"vacant\" cooldown 0ms {\n  when cluster.input(1, 5, 0) becomes vacant\n  do log(\"v\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":3,"groups":[null,null,null],"scheme":2,"kind":"occupancy","event_info":3,"value":3} twice with one sequence number
    Then the rule "occupied" eventually has fired 1 time
    When the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":3,"groups":[null,null,null],"scheme":2,"kind":"occupancy","event_info":3,"value":3} twice with one sequence number
    And the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":5,"instance":0,"instance_type":3,"groups":[null,null,null],"scheme":2,"kind":"occupancy","event_info":0,"value":0} twice with one sequence number
    Then the rule "vacant" eventually has fired 1 time
    And the rule "occupied" should have fired 1 time

  @id:CLU-304
  Scenario: A condition on a neighbour's lamp of unknown state is false, and a dry run says why
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall"}]
    Then the JSON pointer "/name" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "Hall"
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when http trigger\n  if cluster.lamp(1, 1) is off\n  do log(\"far\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rules"
    When I POST JSON {} to "/api/v1/rules/far/run?dry=1"
    Then the response status should be 202
    And the WebSocket client should receive a "RulesActivationEvent" frame on channel "rules" whose payload "cause" is "cluster_state_unknown"
    When I POST JSON {} to "/api/v1/rules/far/run"
    Then the response status should be 202
    And within 3 seconds the stats pointer "/rules/conditions_rejected" reaches 1
    And the rule "far" should have fired 0 times

  @id:CLU-305
  Scenario: A toggle of a channel whose state is unknown is refused with its cause and sends nothing
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"},{"channel_part":[0,3],"record":16,"mark":[1,5],"send":true,"accept":true}]
    Then the JSON pointer "/name" at "/api/v1/cluster/channels/16" should eventually be "Hall"
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when http trigger\n  do cluster.channel(16).toggle()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rules"
    When the cluster hub sets aside what this controller has sent so far
    And I POST JSON {} to "/api/v1/rules/far/run"
    Then the response status should be 202
    And the WebSocket client should receive a "RulesActivationEvent" frame on channel "rules" whose payload "cause" is "cluster_state_unknown"
    And the rule "far" should have the last outcome "refused"
    And the rule "far" should have the last error "cluster_state_unknown"
    And the cluster hub should carry no command from this controller within 1000 ms

  @id:CLU-306
  Scenario Outline: A neighbour's rules command seeds the chain, so a rule it wakes at the depth limit is cut
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And physical device 0 reports membership of group 7 read from the gear
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"echo\" {\n  when lamp(1) turns on\n  do log(\"echo\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the response status should be 200
    Given a DALI mock transport with no response
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"level":200,"source":"rules","depth":<depth>} twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "8EC8"
    And within 3 seconds the stats pointer "/rules/<counter>" reaches 1
    And the rule "echo" should have the last outcome "<outcome>"
    And the JSON pointer "/rules/chain_depth_exceeded" at "/api/v1/stats" should eventually be "<cut>"

    Examples:
      | depth | counter              | outcome | cut |
      | 2     | activations_total    | ok      | 0   |
      | 4     | chain_depth_exceeded | refused | 1   |

  @id:CLU-307
  Scenario: A rule woken by a neighbour's rules command forwards its group command one level deeper
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And physical device 0 reports membership of group 7 read from the gear
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true,"forward_rules":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And I PUT JSON {"record":{"number":18,"birth_mark":{"generation":1,"nonce":7}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/8"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"echo\" {\n  when lamp(1) turns on\n  do group(8).level(100)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the response status should be 200
    Given a DALI mock transport with no response
    When the cluster hub sets aside what this controller has sent so far
    And the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"level":200,"source":"rules","depth":2} twice with one sequence number
    Then the cluster hub should carry from this controller the command {"channel":[18,1,7],"level":100,"source":"rules","depth":3,"executed_on_wire":0} twice with one sequence number

  @id:CLU-308
  Scenario: A standby fires no cluster trigger and sends no cluster action
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall"}]
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when cluster.input(1, 3, 0) is short_press\n  do cluster.lamp(1, 1).on()\n}\nrule \"near\" {\n  when http trigger\n  do cluster.lamp(1, 1).on()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PATCH JSON {"application_active":false} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "standby"
    When the cluster hub sets aside what this controller has sent so far
    And the board "02:00:00:0a:0b:02" sends the input event {"adapter":0,"device":3,"instance":0,"instance_type":1,"groups":[null,null,null],"scheme":2,"kind":"button","event_info":2,"value":2} twice with one sequence number
    Then the JSON pointer "/cluster/input_events_received_total" at "/api/v1/stats" should eventually be "1"
    When I POST JSON {} to "/api/v1/rules/near/run"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rule "near" should have the last error "controller_passive"
    And the rule "far" should have fired 0 times
    And the cluster hub should carry no command from this controller within 1000 ms

  @id:CLU-309
  Scenario: A rule on a group linked to a channel fires on the channel's all_off and on a member lit without a group command, and group(n, local) on its own wire
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And physical device 0 reports membership of group 7 read from the gear
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the JSON pointer "/state/power" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "off"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"},{"channel_part":[0,5],"record":16,"mark":[1,5],"send":true,"accept":true}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"part":5,"channel":16,"mark":[1,5],"commanded":true,"lit":1,"known":2,"members":2}]
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/16" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"linked off\" {\n  when group(7) becomes all_off\n  do log(\"linked\")\n}\nrule \"linked on\" {\n  when group(7) becomes any_on\n  do log(\"linked on\")\n}\nrule \"own on\" {\n  when group(7, local) becomes any_on\n  do log(\"own on\")\n}\nrule \"own off\" {\n  when group(7, local) becomes all_off\n  do log(\"own off\")\n}\nrule \"barrier\" {\n  when http trigger\n  do log(\"barrier\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"part":5,"channel":16,"mark":[1,5],"commanded":false,"lit":0,"known":2,"members":2}]
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/16" should eventually be "false"
    And the rule "linked off" eventually has fired 1 time
    And the rule "own off" should have fired 0 times
    When I PUT JSON {"power":"on","level":200} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the rule "own on" eventually has fired 1 time
    And the rule "linked on" eventually has fired 1 time
    When I POST JSON {} to "/api/v1/rules/barrier/run"
    Then the rule "barrier" eventually has fired 1 time
    And the rule "linked off" should have fired 1 time
    And the rule "linked on" should have fired 1 time

  @id:CLU-310
  Scenario: A group read as reachable does not wait for a silent neighbour, and the cluster reading says why it is unknown
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And physical device 0 reports membership of group 7 read from the gear
    When I PUT JSON {"power":"off"} to "/api/v1/adapters/0/virtual-lamps/1/target-state"
    Then the JSON pointer "/state/power" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "off"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 1 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"},{"channel_part":[0,5],"record":16,"mark":[1,5],"send":true,"accept":true}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"part":5,"channel":16,"mark":[1,5],"commanded":true,"lit":1,"known":2,"members":2}]
    Then the JSON pointer "/state/on" at "/api/v1/cluster/channels/16" should eventually be "true"
    When I PUT JSON {"base_revision":0,"source":"rule \"reachable off\" {\n  when group(7, reachable) becomes all_off\n  do log(\"reachable\")\n}\nrule \"linked off\" {\n  when group(7) becomes all_off\n  do log(\"linked\")\n}\nrule \"check\" {\n  when http trigger\n  if group(7) all_off\n  do log(\"check\")\n}\nrule \"reach\" {\n  when http trigger\n  if group(7, reachable) all_off\n  do log(\"reach\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" stops pulsing
    Then the JSON pointer "/state/known" at "/api/v1/cluster/channels/16" should eventually be "1"
    And the rule "reachable off" eventually has fired 1 time
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rules"
    When I POST JSON {} to "/api/v1/rules/check/run?dry=1"
    Then the response status should be 202
    And the WebSocket client should receive a "RulesActivationEvent" frame on channel "rules" whose payload "cause" is "cluster_state_unknown"
    When I POST JSON {} to "/api/v1/rules/reach/run"
    Then the response status should be 202
    And the rule "reach" eventually has fired 1 time
    And the rule "check" should have fired 0 times
    And the rule "linked off" should have fired 0 times

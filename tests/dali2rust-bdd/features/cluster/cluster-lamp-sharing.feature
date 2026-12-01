@stage-I6
Feature: Cluster — which of this node's lamps the other nodes may command

  Every virtual lamp of a node is announced to the cluster. The lamp's own
  "Cluster lamp" flag decides whether another node may command it: a lamp
  without the flag is read-only to the neighbours. Its state is shown and a
  neighbour's rule trigger or condition reads it, but a neighbour's command to
  it, given over REST, from a rule's action or in a relayed batch of channel
  lamps, is refused with lamp_not_shared: by the sender from what the owner
  announced, and by the owner again. The flag is off from the factory, travels
  at the tail of the lamp's announced info, and the pulse tells whether the
  node has any cluster lamp at all. It replaces the node-wide
  accept_single_lamps: on the first start after the upgrade that value is
  carried onto every lamp, once. A batch of channel lamps may keep a member of the
  part that is not a cluster lamp; only a lamp it adds is refused. The scenarios play the neighbours on the
  cluster hub in frames of the production codec.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"

  @id:CLU-390
  Scenario: A lamp becomes a cluster lamp on the virtual lamp, and the node announces it in the lamp's info and in its pulse
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I send a GET request to "/api/v1/adapters/0/virtual-lamps/1"
    Then the JSON pointer "/cluster_lamp" should be false
    And the JSON pointer "/shared" at "/api/v1/cluster/nodes/0/lamps/1" should eventually be "false"
    And the cluster hub should carry a pulse from this controller announcing no cluster lamp
    When the cluster hub sets aside what this controller has sent so far
    And I PATCH JSON {"cluster_lamp":true} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    And the JSON pointer "/cluster_lamp" should be true
    And the cluster hub should carry a lamp info page from this controller showing lamp 1 as a cluster lamp within 5000 ms
    And the cluster hub should carry a pulse from this controller announcing a cluster lamp
    And the JSON pointer "/shared" at "/api/v1/cluster/nodes/0/lamps/1" should eventually be "true"
    And the JSON pointer "/cluster_lamp" at "/api/v1/cluster/nodes/0/lamps/1" should eventually be absent

  @id:CLU-391
  Scenario: A neighbour's lamp that is not a cluster lamp fires a rule's trigger, and the rule's command to it is refused with its cause
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"follow\" {\n  when cluster.lamp(1, 1) turns on\n  if cluster.lamp(1, 1) is on\n  do cluster.lamp(1, 1).level(40)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall"}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the JSON pointer "/state/power" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "off"
    And the JSON pointer "/rules/rules/0/runtime/fire_count" at "/api/v1/rules?format=json" should stay "0" for 1000 ms
    When the cluster hub sets aside what this controller has sent so far
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"lamp":1,"power":"on","level":180}]
    Then the rule "follow" eventually has fired 1 time
    And the rule "follow" should have the last outcome "refused"
    And the rule "follow" should have the last error "lamp_not_shared"
    And the cluster hub should carry no command from this controller within 1000 ms

  @id:CLU-392
  Scenario: A neighbour's cluster lamp takes the same rule's command
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    When I PUT JSON {"base_revision":0,"source":"rule \"follow\" {\n  when cluster.lamp(1, 1) turns on\n  if cluster.lamp(1, 1) is on\n  do cluster.lamp(1, 1).level(40)\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall","shared":true}]
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 1 as the last page with [{"lamp":1,"power":"off","level":0}]
    Then the JSON pointer "/state/power" at "/api/v1/cluster/nodes/1/lamps/1" should eventually be "off"
    And the JSON pointer "/rules/rules/0/runtime/fire_count" at "/api/v1/rules?format=json" should stay "0" for 1000 ms
    When the cluster hub sets aside what this controller has sent so far
    And the board "02:00:00:0a:0b:02" sends lamp state page 0 of set 2 as the last page with [{"lamp":1,"power":"on","level":180}]
    Then the rule "follow" eventually has fired 1 time
    And the cluster hub should carry from this controller the command {"lamp":[1,0,1],"level":40,"source":"rules"} twice with one sequence number
    And the rule "follow" should have the last outcome "ok"

  @id:CLU-393
  Scenario: A relayed batch of channel lamps naming a lamp that is not a cluster lamp is refused by its owner, and the node's own batch is not
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps?relayed=1"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 1
    And the DALI mock transport should have received 0 forward frames
    When I PATCH JSON {"cluster_lamp":true} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    Given gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps?relayed=1"
    Then the response status should be 202
    And the last operation eventually succeeds

  @id:CLU-394
  Scenario: A batch of channel lamps for a neighbour that names a lamp it announced as not a cluster lamp is refused before it is relayed
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall","shared":true},{"lamp":2,"name":"Desk"}]
    Then the JSON pointer "/shared" at "/api/v1/cluster/nodes/1/lamps/2" should eventually be "false"
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1,2]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 2
    And the neighbours' REST should have seen 0 requests for 300 ms
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1"}
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response should accept a relay to node 1

  @id:CLU-395
  Scenario: The node-wide accept_single_lamps an earlier firmware stored is carried onto every lamp once, when the node first reads it
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PUT cluster settings an earlier firmware stored with accept_single_lamps on to "/api/v1/config/slices/cluster_settings"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I restart the host stack
    Then the JSON pointer "/cluster_lamp" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "true"
    And the JSON pointer "/cluster_name" at "/api/v1/cluster" should eventually be "hall"
    When I send a GET request to "/api/v1/cluster"
    Then the JSON pointer "/accept_single_lamps" should be absent
    When I PATCH JSON {"cluster_lamp":false} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    When I export "/api/v1/config/slices/cluster_placement" once it is stored and keep the body
    And I restart the host stack
    Then the JSON pointer "/cluster_lamp" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "false"

  @id:CLU-396
  Scenario: Without the earlier firmware's flag no lamp becomes a cluster lamp on the upgrade
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_name":"hall","node_number":0} to "/api/v1/cluster"
    Then the response status should be 200
    When I restart the host stack
    Then the JSON pointer "/cluster_lamp" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "false"

  @id:CLU-397
  Scenario: The cluster lamps travel with the configuration a standby pulls
    Given in-memory slice persistence is enabled for the host stack
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    When I PATCH JSON {"cluster_lamp":true} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    When I send a GET request to "/api/v1/config/slices"
    Then the response body should contain "cluster_placement"
    When I export "/api/v1/config/slices/cluster_placement" once it is stored and keep the body
    And I PATCH JSON {"cluster_lamp":false} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    When I PUT the kept body to "/api/v1/config/slices/cluster_placement"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the JSON pointer "/cluster_lamp" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be "true"

  @id:CLU-398
  Scenario: A batch for a neighbour keeps a member of the channel part that is not a cluster lamp, only an added one is refused before it is relayed, and a part of another record keeps nothing
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When the board "02:00:00:0a:0b:02" sends lamp info page 0 of set 1 as the last page with [{"lamp":1,"name":"Hall","shared":true},{"lamp":2,"name":"Desk"},{"lamp":3,"name":"Shelf"}]
    And the board "02:00:00:0a:0b:02" sends info page 0 of set 2 as the last page with [{"channel":17,"mark":[1,5],"name":"Hall"},{"channel_part":[0,5],"record":17,"mark":[1,5],"send":true,"accept":true,"taken":true,"lamps":4}]
    Then the JSON pointer "/shared" at "/api/v1/cluster/nodes/1/lamps/3" should eventually be "false"
    And the JSON pointer "/parts/0/node" at "/api/v1/cluster/channels/17" should eventually be "1"
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1,2,3]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 3
    And the neighbours' REST should have seen 0 requests for 300 ms
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1"}
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1,2]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response should accept a relay to node 1
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":2,"nonce":9},"virtual_lamps":[2]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 2
    And the neighbours' REST should have seen 1 request for 300 ms

  @id:CLU-399
  Scenario: A relayed batch keeps a member of the channel part that is not a cluster lamp, its owner refuses only the lamp it adds, and a part of another record keeps nothing
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1,2]}]} to "/api/v1/cluster/channel-lamps?relayed=1"
    Then the response status should be 409
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 2
    When I PATCH JSON {"cluster_lamp":true} to "/api/v1/adapters/0/virtual-lamps/2"
    Then the response status should be 200
    Given adapter 0 group add for short 1 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1,2]}]} to "/api/v1/cluster/channel-lamps?relayed=1"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":5,"nonce":1},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps?relayed=1"
    Then the response status should be 409
    And the JSON field "message" should be "lamp_not_shared"
    And the JSON pointer "/virtual_lamp_id" should be 1

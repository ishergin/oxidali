@stage-I6
Feature: Cluster — a channel's part made of lamps

  A channel's part on this node is either linked to a group someone commissioned or
  taken: a free group the node chose, probed and owns. Either way the batch writes the
  group's membership from the lamps it names, and a linked part stays linked. The batch
  answers 202 and an operation; a new part probes each candidate group with QUERY
  CONTROL GEAR PRESENT against a broadcast positive control, takes the first silent one
  and writes each lamp's membership with read-back; a linked part's group is written
  without a probe. A channel group refuses the Groups screen's edits by naming the
  channel, and removing a taken part clears its group on the wire before it is freed.

  @id:CLU-320
  Scenario: A new part takes the first group no gear answers in and writes its lamp there
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 answers to QUERY CONTROL GEAR PRESENT
    And gear in group 1 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 1 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the DALI mock transport forward trace should eventually be exactly "8191, 8391, FF91, 0161, 0161, 01C0, 01C1"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/1"
    Then the response status should be 200
    And the JSON pointer "/record/number" should be 20
    And the JSON pointer "/taken" should be true
    And the JSON pointer "/lamps/0/virtual_lamp_id" should be 1
    And the JSON pointer "/lamps/0/mark" should be "written"
    And the JSON pointer "/lamps/1" should be absent

  @id:CLU-321
  Scenario: A silent positive control takes nothing and says the group is unknown
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT stays silent
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error message should be "cluster_group_unknown"
    And the DALI mock transport forward trace should eventually be exactly "8191, FF91"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 404

  @id:CLU-322
  Scenario: A batch is refused before the wire for an unbound lamp, an empty linked part and unapplied group edits
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[9]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_lamp_unbound"
    And the JSON pointer "/virtual_lamp_id" should be 9
    When I PUT JSON {"record":{"number":21,"birth_mark":{"generation":4,"nonce":77}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/5"
    Then the response status should be 200
    When I PUT JSON {"channels":[{"number":21,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_part_empty"
    And the JSON pointer "/channel" should be 21
    And the JSON pointer "/group_id" should be 5
    When adapter 0 desired membership includes virtual lamp 1 in group 7
    And I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_group_edits_pending"
    And the JSON pointer "/group_id" should be 7
    And the mock transport should have sent no frames

  @id:CLU-323
  Scenario: The Groups screen's edits of a taken group are refused naming the channel
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PATCH JSON {"name":"Hall"} to "/api/v1/adapters/0/groups/0"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_group_linked"
    And the JSON pointer "/channel" should be 20
    And the JSON pointer "/group_id" should be 0
    When I PATCH JSON {"rows":[{"virtual_lamp_id":2,"desired":[true,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false]}]} to "/api/v1/adapters/0/group-membership-matrix"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_group_linked"
    And the JSON pointer "/channel" should be 20

  @id:CLU-324
  Scenario: Removing a taken part frees its group and clears it on the wire in the same operation
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given a DALI mock transport with no response
    And adapter 0 group remove for short 0 group 0 is scripted
    When I send a DELETE request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the DALI mock transport forward trace should eventually be exactly "0170, 0170, 01C0, 01C1"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 404

  @id:CLU-325
  Scenario: A second batch and a group apply wait for the batch that runs
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And the DALI transport blocks indefinitely
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the DALI transport eventually holds an exchange
    When I PUT JSON {"channels":[{"number":22,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_lamps_in_progress"
    When I send a POST request to "/api/v1/adapters/0/groups/apply"
    Then the response status should be 409
    And the JSON field "message" should be "cluster_lamps_in_progress"
    When the DALI transport unblocks

  @id:CLU-326
  Scenario: A batch for another node is relayed to its own route and ends applied when its set shows the taken part
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1"}
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    And the neighbours' REST should have seen a "PUT" to "/api/v1/cluster/channel-lamps?relayed=1" at "http://10.0.0.2:80" with {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1]}]}
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with [{"channel_part":[0,3],"record":17,"mark":[1,5],"send":true,"accept":true,"taken":true,"lamps":2}] until the relayed operation is "succeeded"
    Then the relayed operation should eventually be "succeeded" with outcome "applied"
    When I send a GET request to "/api/v1/cluster/nodes/1/channel-parts"
    Then the JSON pointer "/channel_parts/0/taken" should be true
    And the JSON pointer "/channel_parts/0/lamps/0/virtual_lamp_id" should be 1
    And the JSON pointer "/channel_parts/0/lamps/0/mark" should be "waiting"

  @id:CLU-327
  Scenario: A relayed batch ends not applied when the neighbour's set shows the channel's part with other lamps
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1"}
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with [{"channel_part":[0,3],"record":17,"mark":[1,5],"send":true,"accept":true,"lamps":4}] until the relayed operation is "failed"
    Then the relayed operation should eventually be "failed" with outcome "not_applied"

  @id:CLU-328
  Scenario: Removing a taken part whose record was deleted clears and frees its group
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I POST JSON {"number":2,"name":"Corridor"} to "/api/v1/cluster/channels"
    Then the response status should be 201
    When I PUT the lamps [1] of the cluster record "/api/v1/cluster/channels/2" to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I DELETE JSON {"revision":1} to "/api/v1/cluster/channels/2"
    And I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the JSON pointer "/link" should be "orphan"
    And the JSON pointer "/taken" should be true
    Given a DALI mock transport with no response
    And adapter 0 group remove for short 0 group 0 is scripted
    When I send a DELETE request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the DALI mock transport forward trace should eventually be exactly "0170, 0170, 01C0, 01C1"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 404

  @id:CLU-329
  Scenario: Releasing a taken part is not held back by unapplied group edits and writes only its own group
    Given adapter 0 has a discovered and bound virtual lamp 1 on physical device 0
    And a DALI mock transport with no response
    And gear in group 0 stays silent to QUERY CONTROL GEAR PRESENT
    And the broadcast QUERY CONTROL GEAR PRESENT is answered
    And adapter 0 group add for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given adapter 0 desired membership includes virtual lamp 1 in groups 0 and 7
    And a DALI mock transport with no response
    And adapter 0 group remove for short 0 group 0 is scripted
    When I PUT JSON {"channels":[{"number":20,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the DALI mock transport forward trace should eventually be exactly "0170, 0170, 01C0, 01C1"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 404

  @id:CLU-362
  Scenario: A linked part's lamps are written into its own group without a probe and the part stays linked
    Given adapter 0 has discovered physical devices 0 and 1
    And virtual lamps 1 and 2 are bound to physical devices 0 and 1
    And physical device 1 reports membership of group 5 read from the gear
    And a DALI mock transport with no response
    When I PUT JSON {"record":{"number":21,"birth_mark":{"generation":4,"nonce":77}},"send":true,"accept":false} to "/api/v1/cluster/channel-parts/0/5"
    Then the response status should be 200
    Given adapter 0 group add for short 0 group 5 is scripted
    And adapter 0 group remove for short 1 group 5 is scripted
    When I PUT JSON {"channels":[{"number":21,"birth_mark":{"generation":4,"nonce":77},"virtual_lamps":[1]}]} to "/api/v1/cluster/channel-lamps"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the DALI mock transport forward trace should eventually be exactly "0165, 0165, 01C0, 01C1, 0375, 0375, 03C0, 03C1"
    When I send a GET request to "/api/v1/cluster/channel-parts/0/5"
    Then the response status should be 200
    And the JSON pointer "/record/number" should be 21
    And the JSON pointer "/taken" should be false
    And the JSON pointer "/send" should be true
    And the JSON pointer "/accept" should be false
    And the JSON pointer "/lamps/0/virtual_lamp_id" should be 1
    And the JSON pointer "/lamps/0/mark" should be "written"
    And the JSON pointer "/lamps/1" should be absent
    When I send a GET request to "/api/v1/cluster/channel-parts/0/0"
    Then the response status should be 404

  @id:CLU-363
  Scenario: A relayed batch for a neighbour's linked part ends applied when its set shows the part linked with those lamps
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1"}
    When I PUT JSON {"channels":[{"number":17,"birth_mark":{"generation":1,"nonce":5},"virtual_lamps":[1]}]} to "/api/v1/cluster/nodes/1/channel-lamps"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with [{"channel_part":[0,3],"record":17,"mark":[1,5],"send":true,"accept":true,"lamps":2}] until the relayed operation is "succeeded"
    Then the relayed operation should eventually be "succeeded" with outcome "applied"
    When I send a GET request to "/api/v1/cluster/nodes/1/channel-parts"
    Then the JSON pointer "/channel_parts/0/taken" should be false
    And the JSON pointer "/channel_parts/0/lamps/0/virtual_lamp_id" should be 1

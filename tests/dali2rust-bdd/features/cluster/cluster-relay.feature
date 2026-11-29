@stage-I6
Feature: Cluster — a write relayed to the node that holds it

  A setting of another node is written only through that node's own REST. A
  write that names another node, or a record in another node's block, is
  checked here, answered 202 with an operation, and sent by one relay worker
  to the neighbour as the neighbour's own route takes it. The operation ends
  applied, refused with the neighbour's answer word for word, or unreachable;
  when the neighbour's answer is lost, it stays unknown until the neighbour's
  next whole info set shows the change or a set announced after the change
  had time to show it does not. The operation id is the retry key: a repeat of
  an edit still open names the same operation and writes nothing twice, another
  edit of the same part or record waits until the open one ends, and an edit
  made again after it ended is sent again. A silent node, a full queue and a
  standby are refused before anything is sent. The
  scenarios play the neighbour's REST through a port double and its
  announcements on the cluster hub.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"

  @id:CLU-263
  Scenario: A part written on another node is relayed to that node's own route and ends applied
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 200 and {"adapter":0,"group":5,"revision":1}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true,"revision":2} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "succeeded" with outcome "applied"
    And the neighbours' REST should eventually have seen 1 request
    And the neighbours' REST should have seen a "PUT" to "/api/v1/cluster/channel-parts/0/5?relayed=1" at "http://10.0.0.2:80" with {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true,"revision":2}
    And the JSON pointer "/cluster/relays_sent_total" at "/api/v1/stats" should eventually be "1"

  @id:CLU-264
  Scenario: A neighbour's refusal is shown word for word
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 409 and {"error":"conflict","message":"cluster_part_taken"}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/scene-parts/0/4"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "failed" with outcome "refused"
    And the relayed operation's JSON pointer "/result/status" should be 409
    And the relayed operation's JSON pointer "/result/error" should be "conflict"
    And the relayed operation's JSON pointer "/result/message" should be "cluster_part_taken"
    And the JSON pointer "/cluster/relays_refused_total" at "/api/v1/stats" should eventually be "1"

  @id:CLU-265
  Scenario: A write to a node this one does not hear is refused at once and sends nothing
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/2/channel-parts/0/5"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON field "message" should be "cluster_node_silent"
    And the JSON pointer "/node" should be 2
    And the neighbours' REST should have seen 0 requests for 500 ms

  @id:CLU-266
  Scenario: A write whose answer is lost stays unknown until the neighbour's next set shows it
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    And the JSON pointer "/cluster/relays_unknown_open" at "/api/v1/stats" should eventually be "1"
    And the relayed operation should stay "running" with outcome "unknown" for 1500 ms
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with [{"channel_part":[0,5],"record":17,"mark":[1,5],"send":true,"accept":true}] until the relayed operation is "succeeded"
    Then the relayed operation should eventually be "succeeded" with outcome "applied"
    And the JSON pointer "/cluster/relays_unknown_open" at "/api/v1/stats" should eventually be "0"

  @id:CLU-267
  Scenario: A write whose answer is lost ends not applied when a later set does not show it
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with [{"channel":16,"mark":[1,5],"name":"Hall"}] until the relayed operation is "failed"
    Then the relayed operation should eventually be "failed" with outcome "not_applied"
    And the JSON pointer "/cluster/relays_unknown_open" at "/api/v1/stats" should eventually be "0"

  @id:CLU-354
  Scenario Outline: A write the neighbour accepted with 202 keeps its cause only while it is unknown
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 202 and {"operation_id":"op-1","status":"accepted"}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "running" with outcome "unknown"
    And the relayed operation's JSON pointer "/result/cause" should be "accepted"
    When the board "02:00:00:0a:0b:02" announces one-page sets from 1 with <set> until the relayed operation is "<status>"
    Then the relayed operation should eventually be "<status>" with outcome "<outcome>"
    And the relayed operation's JSON pointer "/result/status" should be 202
    And the relayed operation's JSON pointer "/result/cause" should be absent

    Examples:
      | set                                                                               | status    | outcome     |
      | [{"channel_part":[0,5],"record":17,"mark":[1,5],"send":true,"accept":true}]       | succeeded | applied     |
      | [{"channel":16,"mark":[1,5],"name":"Hall"}]                                       | failed    | not_applied |

  @id:CLU-268
  Scenario: A standby relays nothing
    When I PATCH JSON {"application_active":false} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "standby"
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    And the neighbours' REST should have seen 0 requests for 500 ms

  @id:CLU-269
  Scenario: A full relay queue refuses the next write with its cause
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST holds every request
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to the channel parts of node 1 for groups 1 to 1
    Then the neighbours' REST should eventually have seen 1 request
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to the channel parts of node 1 for groups 2 to 9
    And I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/10"
    Then the response status should be 503
    And the JSON error should be "cluster_relay_busy"
    When the neighbours' REST answers what it holds
    Then the neighbours' REST should eventually have seen 9 requests

  @id:CLU-270
  Scenario: A record created with a number in another node's block is created there with a nonce
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 201 and {"number":17,"name":"Hall"}
    When I POST JSON {"number":17,"name":"Hall"} to "/api/v1/cluster/channels"
    Then the response should accept a relay to node 1
    And the neighbours' REST should eventually have seen 1 request
    And the neighbours' REST should have seen a "POST" to "/api/v1/cluster/channels?relayed=1" with {"number":17,"name":"Hall"} and the accepted nonce
    And the relayed operation should eventually be "succeeded" with outcome "applied"

  @id:CLU-271
  Scenario: A repeat of an open edit names the same operation and writes nothing twice
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST holds every request
    And the neighbours' REST answers the next request with status 200 and {"adapter":0,"group":5,"revision":1}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the neighbours' REST should eventually have seen 1 request
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response status should be 202
    And the response should name the relayed operation
    When the neighbours' REST answers what it holds
    Then the relayed operation should eventually be "succeeded" with outcome "applied"
    And the neighbours' REST should have seen 1 request for 500 ms

  @id:CLU-275
  Scenario: Another edit of a part whose relay is still open is refused naming the open operation
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST holds every request
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the neighbours' REST should eventually have seen 1 request
    When I DELETE JSON {} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response status should be 409
    And the JSON error should be "conflict"
    And the JSON field "message" should be "cluster_relay_pending"
    And the response should name the relayed operation
    When the neighbours' REST answers what it holds
    Then the neighbours' REST should have seen 1 request for 500 ms

  @id:CLU-276
  Scenario: An edit made again after another one ended is sent again
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 200 and {"adapter":0,"group":5,"revision":1}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "succeeded" with outcome "applied"
    Given the neighbours' REST answers the next request with status 204 and {}
    When I DELETE JSON {} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "succeeded" with outcome "applied"
    Given the neighbours' REST answers the next request with status 200 and {"adapter":0,"group":5,"revision":1}
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the JSON field "status" should be "accepted"
    And the relayed operation should eventually be "succeeded" with outcome "applied"
    And the neighbours' REST should eventually have seen 3 requests

  @id:CLU-272
  Scenario: Removing a part of another node is relayed as a DELETE of that node's own route
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST answers the next request with status 204 and {}
    When I DELETE JSON {} to "/api/v1/cluster/nodes/1/scene-parts/0/4"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "succeeded" with outcome "applied"
    And the neighbours' REST should have seen a "DELETE" to "/api/v1/cluster/scene-parts/0/4?relayed=1" at "http://10.0.0.2:80" with {}

  @id:CLU-273
  Scenario: A relay that finds no free socket ends unreachable and names the cause
    When a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    Then the JSON pointer "/nodes/0/heard" at "/api/v1/cluster/status" should eventually be "true"
    Given the neighbours' REST has no free socket for the next request
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/1/channel-parts/0/5"
    Then the response should accept a relay to node 1
    And the relayed operation should eventually be "failed" with outcome "unreachable"
    And the relayed operation's JSON pointer "/result/cause" should be "no_socket"
    And the JSON pointer "/cluster/relays_unreachable_total" at "/api/v1/stats" should eventually be "1"

  @id:CLU-274
  Scenario: A part written on this node's own number is written here like the own route
    When I PUT JSON {"record":{"number":17,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/nodes/0/channel-parts/0/5"
    Then the response status should be 200
    And the JSON pointer "/group" should be 5
    And the JSON pointer "/revision" should be 1
    When I send a GET request to "/api/v1/cluster/channel-parts/0/5"
    Then the JSON pointer "/record/number" should be 17
    And the neighbours' REST should have seen 0 requests for 300 ms

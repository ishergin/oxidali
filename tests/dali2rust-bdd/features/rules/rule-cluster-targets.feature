@stage-I6
Feature: Cluster targets in the rules document: compiled, stored, refused while the cluster is off

  A rule may name a lamp, a channel, a scene or an input of the cluster by
  numbers: cluster.lamp(node, lamp), cluster.channel(n), cluster.scene(n),
  cluster.input(node, device, instance) (ADR-036). The document compiles,
  stores and lists them. While this node's cluster is off, a cluster action is
  refused with the named cause cluster_off and puts nothing on the wire, and a
  target naming this node's own number binds to its local twin. The cluster at
  work is in features/cluster/cluster-rules.feature.

  @id:RULE-096
  Scenario: A document with cluster targets is accepted and listed beside its local rules
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when cluster.input(2, 3, 0) is short_press\n  if cluster.channel(3) any_on\n  do cluster.lamp(1, 6).on(level=200)\n     cluster.scene(1).recall(cluster.channel(3))\n}\nrule \"near\" {\n  when http trigger\n  do log(\"near\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I send a GET request to "/api/v1/rules?format=json"
    Then the response status should be 200
    And the JSON pointer "/rules/rules/1/name" should be "near"
    And the JSON pointer "/rules/rules/0/triggers/0/kind" should be "cluster_input_event"
    And the JSON pointer "/rules/rules/0/triggers/0/node" should be 2
    And the JSON pointer "/rules/rules/0/actions/0/target/scope" should be "cluster_lamp"
    And the JSON pointer "/rules/rules/0/actions/1/kind" should be "cluster_scene_recall"
    When I send a GET request to "/api/v1/rules"
    Then the response body should contain "cluster.lamp(1, 6).on(level=200)"

  @id:RULE-097
  Scenario: A cluster address out of range is refused at its position and the stored document stays
    When I PUT JSON {"base_revision":0,"source":"rule \"near\" {\n  when http trigger\n  do log(\"near\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When I PUT JSON {"base_revision":1,"source":"rule \"far\" {\n  when http trigger\n  do cluster.lamp(8, 6).on()\n}\n"} to "/api/v1/rules"
    Then the response status should be 400
    And the JSON pointer "/error" should be "parse_error"
    And the JSON pointer "/line" should be 3
    And the JSON pointer "/column" should be 19
    And the JSON pointer "/message" should be "node must be 0..=7, got 8"
    When I send a GET request to "/api/v1/rules"
    Then the JSON pointer "/revision" should be 1
    And the response body should contain "log(\"near\")"

  @id:RULE-098
  Scenario: A cluster action is refused while the cluster is off and puts nothing on the wire
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when http trigger\n  do cluster.channel(3).off()\n     cluster.lamp(1, 6).on()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rules"
    And the DALI mock transport trace is cleared
    When I POST JSON {} to "/api/v1/rules/far/run"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the WebSocket client should receive a "RulesActivationEvent" frame on channel "rules" whose payload "cause" is "cluster_off"
    And the rule "far" should have the last outcome "refused"
    And the rule "far" should have the last error "cluster_off"
    And the mock transport should have sent no frames

  @id:RULE-099
  Scenario: A dotted cluster address is refused with the form to write instead
    When I POST JSON {"source":"rule \"far\" {\n  when http trigger\n  do cluster.lamp(1.6).on()\n}\n"} to "/api/v1/rules/parse"
    Then the response status should be 400
    And the JSON pointer "/error" should be "parse_error"
    And the JSON pointer "/line" should be 3
    And the response body should contain "write a cluster address as separate numbers, cluster.lamp(node, lamp[, adapter=N])"

  @id:RULE-100
  Scenario: A dry run of a cluster action shows the same refusal and records nothing
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when http trigger\n  do cluster.lamp(1, 6).on()\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "rules"
    When I POST JSON {} to "/api/v1/rules/far/run?dry=1"
    Then the response status should be 202
    And the WebSocket client should receive a "RulesActivationEvent" frame on channel "rules" whose payload "cause" is "cluster_off"
    And within 3 seconds the stats pointer "/rules/activations_dry" reaches 1
    And the rule "far" should have fired 0 times

  @id:RULE-101
  Scenario: A cluster input trigger on this node's own number fires on the frame its local twin fires on
    Given the mock bus answers 24-bit query "0B FE 35" with "01"
    And the mock bus answers 24-bit query "0B 00 80" with "01"
    When input devices are scanned on adapter 0 and the scan succeeds
    When I PUT JSON {"base_revision":0,"source":"rule \"far\" {\n  when cluster.input(0, 5, 0) is short_press\n  do log(\"far\")\n}\nrule \"near\" {\n  when input(dev=5, inst=0) is short_press\n  do log(\"near\")\n}\n"} to "/api/v1/rules"
    Then the response status should be 202
    And the last operation eventually succeeds
    When a 24-bit input event frame 0A 80 02 is observed on the bus
    Then the rule "near" eventually has fired 1 time
    And the rule "far" eventually has fired 1 time

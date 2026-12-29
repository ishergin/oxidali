@stage-I6
Feature: Cluster — a button of one node and the lamps of another

  A pair of controllers with a real button on its line, and a neighbour with a
  line of its own. Every controller is the whole production stack; the buttons
  run their own firmware. One channel names group 3 of both lines.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    And a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby board "02:00:00:0a:0b:03" at "10.0.0.3" are a pair on this bus
    And a neighbour board "02:00:00:0a:0b:02" at "10.0.0.2" with lamps 20 and 21 in group 3 runs on the cluster hub
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And I turn to the neighbour
    And lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And I turn to this controller
    And this controller and the neighbour are nodes 0 and 1 of one cluster and channel 2 is group 3 of both
    And I give the "short_press" of key 1 of button 5 the action {"kind":"on","targets":[{"scope":"cluster_channel","id":2}],"level":200}
    And I give the "short_press" of key 2 of button 5 the action {"kind":"off","targets":[{"scope":"cluster_channel","id":2}]}
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers

  @id:CLU-420
  Scenario: A key drives the lamps of both nodes before the primary dies, from the standby, and after the primary returns
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on
    When this controller loses power
    Then the standby should eventually be active
    And the neighbour should eventually hear node 0 again
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And lamps 20 and 21 of the neighbour turn off
    When this controller is switched on again
    Then the standby should eventually be passive
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on

  @id:CLU-439
  Scenario: A key drives the lamps of both nodes in the first seconds of the primary, while its cluster part still listens
    Given every board switched on from now on pulses as rarely as a real one
    When the neighbour loses power
    Then this controller should eventually hear node 1 stay away
    When the neighbour is switched on again
    Then this controller should eventually hear node 1 again
    When this controller loses power
    Then the standby should eventually be active
    When this controller is switched on again
    Then the standby should eventually be passive
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And lamps 20 and 21 of the neighbour turn off

  @id:CLU-421
  Scenario: While the neighbour is dead a key drives what is left of the channel, and the neighbour follows again once it is back
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn on
    When the neighbour loses power
    And a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    When the neighbour is switched on again
    Then this controller should eventually hear node 1 again
    And the light of lamps 20 and 21 of the neighbour stands still
    And lamps 20 and 21 of the neighbour turn on
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn off

  @id:CLU-422
  Scenario: Without a network a key drives its own line at once, and both lines again when the network is back
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn on
    When the network goes down
    And a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    When the network is back
    Then this controller should eventually hear node 1 again
    And the neighbour should eventually hear node 0 again
    And the light of lamps 20 and 21 of the neighbour stands still
    And lamps 20 and 21 of the neighbour turn on
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn off

  @id:CLU-423
  Scenario: With both controllers of its line dead a button keeps quiet for a channel, and drives its own group when the key names the group
    When I give the "short_press" of key 3 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I send a GET request to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the JSON pointer "/without_controller/action" should be null
    When the standby loses power
    And this controller loses power
    And a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02"
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn off

  @id:CLU-424
  Scenario: While the neighbour is dead a toggle and a held key drive the lamps of their own line, whether these are dark or lit
    When I give the "short_press" of key 3 of button 5 the action {"kind":"toggle","targets":[{"scope":"cluster_channel","id":2}],"level":100}
    And I give the "long_press_start" of key 4 of button 5 the action {"kind":"dim","targets":[{"scope":"cluster_channel","id":2}]}
    And a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    When the neighbour loses power
    Then this controller should eventually hear node 1 stay away
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    When a person holds key 4 of button 5 for 900 ms
    Then lamps 20 and 21 on this bus turn on
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off

  @id:CLU-425
  Scenario: A key held on a channel through the death of the primary leaves no lamp of either node running
    When I give the "long_press_start" of key 4 of button 5 the action {"kind":"dim","targets":[{"scope":"cluster_channel","id":2}]}
    Then the standby should eventually hold the configuration of this controller
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn on
    When a person presses key 4 of button 5 and keeps holding it
    And 900 ms pass on this bus
    And this controller loses power
    Then the standby should eventually be active
    When 900 ms pass on this bus
    And the person lets go of button 5
    Then the light of lamps 20 and 21 on this bus stands still
    And the light of lamps 20 and 21 of the neighbour stands still

  @id:CLU-426
  Scenario: A channel driven from both nodes in turn follows the last of them on both lines
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn on
    When I turn to the neighbour
    And I PUT JSON {"power":"off"} to "/api/v1/cluster/channels/2/target-state"
    Then the response status should be 200
    And lamps 20 and 21 on this bus turn off
    And lamps 20 and 21 of the neighbour turn off
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on

  @id:CLU-427
  Scenario: With the line torn between the pair both halves serve the node, and the node is one again when the line is whole
    When this controller is cut off from the DALI line
    Then the standby should eventually be active
    And the JSON pointer "/own/split_pair" at "/api/v1/cluster/status" should eventually be "true"
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on
    When this controller is back on the DALI line
    Then the standby should eventually be passive
    And the JSON pointer "/own/split_pair" at "/api/v1/cluster/status" should eventually be "false"
    When a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    And lamps 20 and 21 of the neighbour turn off

  @id:CLU-428
  Scenario: A command to a channel reaches the neighbour while this node's own line has no power
    When this bus loses its power
    And I PUT JSON {"power":"on","level":150} to "/api/v1/cluster/channels/2/target-state"
    Then the response status should be 200
    And lamps 20 and 21 of the neighbour turn on
    When this bus has its power again
    And 3000 ms pass on this bus
    And a person holds key 2 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn off
    And lamps 20 and 21 on this bus turn off

  @id:CLU-429
  Scenario: A button acting itself drives its own line, and the neighbour follows only when foreign commands are forwarded
    When I give the "short_press" of key 3 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I choose the mode "autonomous" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And the light of lamps 20 and 21 of the neighbour stands still
    When I PATCH JSON {"forward_foreign_master":true} to "/api/v1/cluster"
    Then the response status should be 200
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn off
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    And lamps 20 and 21 of the neighbour turn on

  @id:CLU-430
  Scenario: A button that only sends events does nothing once both controllers of its line are dead
    When I give the "short_press" of key 3 of button 5 the action {"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}
    And I choose the mode "events_only" for the button at address 5
    Then the last operation eventually succeeds within the full-segment budget
    When a person holds key 3 of button 5 for 200 ms
    Then lamps 20 and 21 on this bus turn on
    When the standby loses power
    And this controller loses power
    And a person holds key 3 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 88 02"
    And the light of lamps 20 and 21 on this bus stands still

  @id:CLU-431
  Scenario: A neighbour that takes another number leaves the channel working, and a rule naming its lamp by the old number says why it does nothing
    When I turn to the neighbour
    And I PATCH JSON {"cluster_lamp":true} to "/api/v1/adapters/0/virtual-lamps/1"
    Then the response status should be 200
    When I turn to this controller
    And I replace the rules with "when http trigger do cluster.lamp(1, 1).on(level=90)"
    And I turn to the neighbour
    And I PATCH JSON {"node_number":2} to "/api/v1/cluster"
    Then the response status should be 200
    And this controller should eventually hear node 2 again
    When I turn to this controller
    And I POST JSON {} to "/api/v1/rules/written/run"
    Then the response status should be 202
    And the rule "written" eventually has fired 1 time
    And the rule "written" should have the last outcome "refused"
    And the rule "written" should have the last error "cluster_node_silent"
    And the light of lamps 20 and 21 of the neighbour stands still
    When a person holds key 1 of button 5 for 200 ms
    Then lamps 20 and 21 of the neighbour turn on

  @id:CLU-432
  Scenario: A channel renamed on the standby while the primary was dead keeps its name on every node
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    Then the JSON pointer "/own/block" at "/api/v1/cluster/status" should eventually be "settled"
    When I rename channel 2 to "Kitchen"
    Then channel 2 is eventually called "Kitchen" by the standby
    And channel 2 is eventually called "Kitchen" by the neighbour
    When this controller is switched on again
    Then the standby should eventually be passive
    And channel 2 is eventually called "Kitchen" by this controller
    And channel 2 is eventually called "Kitchen" by the neighbour

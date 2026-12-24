@stage-R18
Feature: Redundancy — a device found by the standby and what names it

  The standby finds a lamp or a button while it holds the bus, and a person
  binds the lamp or gives the button an action. The primary must get the device
  together with what names it, or say what it is missing. Nothing is dropped in
  silence.

  Background:
    Given a DALI bus with buttons at addresses "5"
    And button 5 is configured with port mode 2
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus

  @id:RED-087
  Scenario: A lamp found and bound on the standby is bound on the primary that returns
    When button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I find the lamps and bind virtual lamp 1 to lamp 20
    And this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/binding/physical_short_address" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 20

  @id:RED-088
  Scenario: A button found on the standby comes to the primary with the action a person gave it there
    When button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When button 0 is found and its settings are read
    And I give the "short_press" of key 2 of button 0 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":100}
    And this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/keys/0/instance" at "/api/v1/adapters/0/input-devices/0/keys" should eventually be 1

  @id:RED-089
  Scenario: A binding to a lamp the primary has forgotten waits on the standby, both name the reason, and it lands once the lamp is found
    When button 5 is found and its settings are read
    And I find the lamps and bind virtual lamp 2 to lamp 21
    Then the standby should eventually hold the configuration of this controller
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I bind virtual lamp 1 to lamp 20
    And the standby loses power
    And this controller is switched on again
    And I turn to this controller
    And I send a DELETE request to "/api/v1/adapters/0/physical-devices/20"
    Then the response status should be 204
    When the standby is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "not_taken" as "peer_devices_differ" of its replication
    And the standby should eventually report "pending" as ["a0/virtual_lamps"] of its replication
    When I turn to this controller
    Then the JSON pointer "/replication/refused/0/slice" at "/api/v1/redundancy" should eventually be "a0/virtual_lamps"
    And the JSON pointer "/replication/refused/0/why" at "/api/v1/redundancy" should eventually be "devices_differ"
    When I POST JSON {"mode":"scan_known_short_addresses"} to "/api/v1/adapters/0/discovery-runs"
    Then the last operation eventually succeeds
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/binding/physical_short_address" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 20
    When I send a GET request to "/api/v1/redundancy"
    Then the JSON pointer "/replication/refused/0" should be absent

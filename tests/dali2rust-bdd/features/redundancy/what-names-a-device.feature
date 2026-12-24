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
    And the standby should eventually know the group that holds only controllers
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
    And the standby should eventually know the group that holds only controllers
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
    And the standby should eventually report "not_taken" as "peer_device_unknown" of its replication
    And the standby should eventually report "pending" as ["a0/virtual_lamps"] of its replication
    When I turn to this controller
    Then the JSON pointer "/replication/refused/0/slice" at "/api/v1/redundancy" should eventually be "a0/virtual_lamps"
    And the JSON pointer "/replication/refused/0/why" at "/api/v1/redundancy" should eventually be "device_unknown"
    When I POST JSON {"mode":"scan_known_short_addresses"} to "/api/v1/adapters/0/discovery-runs"
    Then the last operation eventually succeeds
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/binding/physical_short_address" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 20
    When I send a GET request to "/api/v1/redundancy"
    Then the JSON pointer "/replication/refused/0" should be absent

  @id:RED-091
  Scenario: A button that got another address while the standby led keeps its action on the primary that returns
    When button 5 is found and its settings are read
    And I give the "short_press" of key 3 of button 5 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":100}
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And another master sends "C1 30 07" twice on this bus
    And another master sends "0B FE 14" twice on this bus
    And button 7 is found and its settings are read
    Then the JSON pointer "/keys/0/instance" at "/api/v1/adapters/0/input-devices/7/keys" should eventually be 2
    When this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the JSON pointer "/keys/0/instance" at "/api/v1/adapters/0/input-devices/7/keys" should eventually be 2

  @id:RED-092
  Scenario: A button that got another address on the standby and lost its old record there leaves nothing waiting
    When button 5 is found and its settings are read
    And I give the "short_press" of key 3 of button 5 the action {"kind":"on","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":100}
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And another master sends "C1 30 07" twice on this bus
    And another master sends "0B FE 14" twice on this bus
    And button 7 is found and its settings are read
    And I send a DELETE request to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 200
    When this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication
    When I turn to this controller
    Then the JSON pointer "/keys/0/instance" at "/api/v1/adapters/0/input-devices/7/keys" should eventually be 2
    When I send a GET request to "/api/v1/adapters/0/input-devices/5"
    Then the response status should be 404

  @id:RED-093
  Scenario: A lamp removed on the standby and bound on the primary meanwhile waits, both say it is still used, and unbinding lets it go
    When I find the lamps
    And I send a DELETE request to "/api/v1/adapters/0/physical-devices/21"
    Then the response status should be 204
    When button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I find the lamps
    And I name lamp 21 "Hall", remove lamp 20 and wait until both are saved
    And the standby loses power
    And this controller is switched on again
    And I turn to this controller
    And I bind virtual lamp 1 to lamp 20
    And the standby is switched on again
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as ["a0/physical_devices_b5"] of its replication
    And the standby should eventually report "not_taken" as "peer_device_in_use" of its replication
    When I turn to this controller
    Then the JSON pointer "/replication/refused/0/why" at "/api/v1/redundancy" should eventually be "device_in_use"
    When I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/1/binding"
    Then the response status should be 200
    And the standby should eventually report "pending" as [] of its replication
    And the JSON pointer "/name" at "/api/v1/adapters/0/physical-devices/21" should eventually be "Hall"
    And the standby should eventually report "conflicts" as 0 of its replication
    When I send a GET request to "/api/v1/adapters/0/physical-devices/20"
    Then the response status should be 404

  @id:RED-094
  Scenario: A scan on the primary finds the lamp the waiting copy brings, and the name it got on the standby is not lost
    When I find the lamps
    And I send a DELETE request to "/api/v1/adapters/0/physical-devices/21"
    Then the response status should be 204
    When button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I find the lamps
    And I name lamp 21 "Hall", remove lamp 20 and wait until both are saved
    And the standby loses power
    And this controller is switched on again
    And I turn to this controller
    And I bind virtual lamp 1 to lamp 20
    And the standby is switched on again
    Then the standby should eventually be passive
    When I turn to this controller
    Then the JSON pointer "/replication/refused/0/slice" at "/api/v1/redundancy" should eventually be "a0/physical_devices_b5"
    When I find the lamps
    And I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/1/binding"
    Then the response status should be 200
    And the standby should eventually report "pending" as [] of its replication
    And the JSON pointer "/name" at "/api/v1/adapters/0/physical-devices/21" should eventually be "Hall"
    And the standby should eventually report "conflicts" as 0 of its replication

  @id:RED-095
  Scenario: A blank board that leads at once in place of the primary says which lamp it lacks, and takes everything once it is told to stay passive
    When I find the lamps
    And button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I bind virtual lamp 1 to lamp 20
    And a blank board takes the place of this controller and leads at once
    And I turn to this controller
    Then the JSON pointer "/replication/refused/0/why" at "/api/v1/redundancy" should eventually be "device_unknown"
    And the standby should eventually report "pending" as ["a0/virtual_lamps"] of its replication
    And the standby should eventually report "not_taken" as "leading" of its replication
    When I PATCH JSON {"application_active":false} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the JSON pointer "/binding/physical_short_address" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 20
    And the standby should eventually hold the configuration of this controller
    And the JSON pointer "/replication/refused" at "/api/v1/redundancy" should eventually be "[]"
    When I PATCH JSON {"application_active":true} to "/api/v1/settings/dali"
    Then the response status should be 200
    And the standby should eventually be passive
    And the standby should eventually report "pending" as [] of its replication

  @id:RED-096
  Scenario: A primary restored from a backup older than a lamp says the lamp is unknown, and a scan ends it
    When button 5 is found and its settings are read
    Then the standby should eventually hold the configuration of this controller
    When I save a backup of this controller
    And I find the lamps
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I bind virtual lamp 1 to lamp 20
    And a board restored from that backup takes the place of this controller
    Then the standby should eventually be passive
    And the standby should eventually report "pending" as ["a0/virtual_lamps"] of its replication
    And the standby should eventually report "not_taken" as "peer_device_unknown" of its replication
    When I turn to this controller
    Then the JSON pointer "/replication/refused/0/why" at "/api/v1/redundancy" should eventually be "device_unknown"
    When I find the lamps
    Then the standby should eventually report "pending" as [] of its replication
    And the JSON pointer "/binding/physical_short_address" at "/api/v1/adapters/0/virtual-lamps/1" should eventually be 20
    And the standby should eventually report "conflicts" as 0 of its replication

@stage-R20
Feature: Master switches — where they are kept

  The master switches are kept with the rooms: they are exported and imported
  together, and a standby copies them from the controller that leads.

  @id:MASTER-013
  Scenario: The master switches are there after a restart and come back by an import of the rooms
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 3 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And master 1 "Floor" with {"pause_ms":300,"night":"its_rooms"} is
      | row    | off                  | on        | pause |
      | room 1 | night light for 20 s | as it was | 700   |
      | lamp 2 | off                  | at 120    | -     |
    And master 2 "House" with {"night":"whole_house"} is
      | row      | off        | on         |
      | master 1 | off        | left alone |
      | lamp 3   | left alone | left alone |
    When I restart the host stack
    Then the masters should be "1 Floor, 2 House"
    When I export "/api/v1/config/slices/rooms" and keep the body
    And I delete master 2
    And I change master 1 to {"name":"Ground","pause_ms":0}
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the masters should eventually be "1 Floor, 2 House"
    And master 1 should say {"pause_ms":300,"night":"its_rooms","part_of":[2]}
    And master 1 should be made of
      | row    | off                  | on        | pause |
      | room 1 | night light for 20 s | as it was | 700   |
      | lamp 2 | off                  | at 120    | -     |
    And master 2 should say {"night":"whole_house"}
    And master 2 should be made of
      | row      | off        | on         |
      | master 1 | off        | left alone |
      | lamp 3   | left alone | left alone |

  @id:MASTER-014
  Scenario: A master switch the flash did not take is not told as saved
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And master 1 "Floor" is
      | row    |
      | lamp 1 |
    And writes of the stored rooms fail
    When I change master 1 to {"name":"Ground"}
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When I delete master 1
    Then the response status should be 503
    And the masters should be "1 Floor"
    When I restart the host stack
    Then the masters should be "1 Floor"

  @id:MASTER-015
  Scenario: The standby of a pair holds the same master switches, takes no change of them and turns none
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And I add a master "Floor" of
      | row     | on    | pause |
      | group 3 | at 90 | 700   |
    Then the standby should eventually hold the configuration of this controller
    When I turn to the standby
    Then the masters should eventually be "1 Floor"
    And master 1 should be made of
      | row     | on    | pause |
      | group 3 | at 90 | 700   |
    When I change master 1 to {"name":"Ground"}
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    When I delete master 1
    Then the response status should be 409
    When I turn master 1: on
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    And the masters should be "1 Floor"

@stage-R20
Feature: Rooms — where the table is kept

  The table is one slice of the configuration: it is exported and imported
  whole, a standby copies it from the controller that leads, and a copy that
  cannot be taken leaves the controller working without rooms.

  @id:ROOM-020
  Scenario: The rooms are exported and come back by an import
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light     | usual | night | pause |
      | lamp 1    | 100   | 3     | 700   |
      | channel 4 | 80    | -     | -     |
    And room 2 "Kitchen" is lit by
      | light  | usual | night |
      | lamp 2 | 60    | 1     |
    When I change room 1 to {"off_order":"same","pause_ms":300}
    And I export "/api/v1/config/slices/rooms" and keep the body
    And I delete room 1
    And I add a room "Porch"
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the response status should be 202
    And the last operation eventually succeeds
    And the rooms should eventually be "1 Hall, 2 Kitchen"
    And room 1 should say {"off_order":"same","pause_ms":300}
    And room 1 should be lit by
      | light     | usual | night | pause |
      | lamp 1    | 100   | 3     | 700   |
      | channel 4 | 80    | -     | -     |
    And room 2 should be lit by
      | light  | usual | night |
      | lamp 2 | 60    | 1     |

  @id:ROOM-021
  Scenario: Imported rooms may name a lamp that is gone
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 2 | 80    | 2     |
    When I export "/api/v1/config/slices/rooms" and keep the body
    And I delete room 1
    And I send a DELETE request to "/api/v1/adapters/0/virtual-lamps/2"
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the last operation eventually succeeds
    And the rooms should eventually be "1 Hall"
    When I send a GET request to "/api/v1/rooms/1"
    Then the JSON pointer "/rows/0/missing" should be false
    And the JSON pointer "/rows/1/missing" should be true

  @id:ROOM-022
  Scenario: Rooms a newer firmware wrote are refused, and the rooms here stay
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When I export "/api/v1/config/slices/rooms" and keep the body
    And I change room 1 to {"name":"Corridor"}
    And a newer firmware wrote the kept rooms
    And I PUT the kept body to "/api/v1/config/slices/rooms"
    Then the response status should be 202
    And the last operation eventually fails
    And the operation error code should be "invalid_value"
    And the operation error message should be "invalid_slice"
    And the rooms should be "1 Corridor"
    When I restart the host stack
    Then the rooms should be "1 Corridor"

  @id:ROOM-023
  Scenario: A controller that cannot read its rooms works without them and never writes over them
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    When another screen opens room 1
    Given reads of the stored "rooms" slice fail
    When I restart the host stack
    Then the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be "unreadable"
    And the rooms should be ""
    When I send a GET request to "/api/v1/rooms/1"
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When I add a room "Kitchen"
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When the other screen changes that room to {"name":"Corridor"}
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When the other screen deletes that room
    Then the response status should be 503
    And the JSON error should be "store_failed"
    When I send a GET request to "/api/v1/health"
    Then the response status should be 200
    Given reads of the stored slices succeed again
    Then the rooms should eventually be "1 Hall"
    And the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be null

  @id:ROOM-024
  Scenario: Rooms the flash did not take are not told as saved
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And writes of the stored rooms fail
    When I change room 1 to {"name":"Corridor"}
    Then the response status should be 503
    And the JSON error should be "store_failed"
    And the rooms should be "1 Hall"
    When I add a room "Kitchen"
    Then the response status should be 503
    When I delete room 1
    Then the response status should be 503
    And the rooms should be "1 Hall"
    When I restart the host stack
    Then the rooms should be "1 Hall"

  @id:ROOM-025
  Scenario: The standby of a pair holds the same rooms and takes no change of them
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    Then the standby should eventually hold the configuration of this controller
    When I turn to the standby
    Then the rooms should eventually be "1 Hall"
    And room 1 should be lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    When I change room 1 to {"name":"Corridor"}
    Then the response status should be 409
    And the JSON error should be "controller_standby"
    When I add a room "Kitchen"
    Then the response status should be 409
    When I delete room 1
    Then the response status should be 409
    And the rooms should be "1 Hall"

  @id:ROOM-026
  Scenario Outline: A record the controller cannot take is named, and the next change replaces it
    Given in-memory slice persistence is enabled for the host stack
    And virtual lamps 1 to 2 exist
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And the stored rooms are <record>
    When I restart the host stack
    Then the rooms should be ""
    And the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be "<diagnostic>"
    When I send a GET request to "/api/v1/rooms/1"
    Then the response status should be 404
    When I add a room "Kitchen"
    Then the response status should be 200
    And the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be null
    When I restart the host stack
    Then the rooms should be "1 Kitchen"
    And the JSON pointer "/diagnostic" at "/api/v1/rooms" should eventually be null

    Examples:
      | record                      | diagnostic    |
      | cut short                   | damaged       |
      | written by a newer firmware | newer_version |

  @id:ROOM-027
  Scenario: A room changed while the standby led is still changed after the primary returns
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And this controller and a standby are a pair on this bus
    When lamps 20 and 21 become virtual lamps 1 and 2 in group 3
    And button 5 is found and its settings are read
    And room 1 "Hall" is lit by
      | light   | usual | night |
      | group 3 | 100   | 3     |
    Then the standby should eventually hold the configuration of this controller
    And the standby should eventually know the group that holds only controllers
    When this controller loses power
    Then the standby should eventually be active
    When I turn to the standby
    And I change room 1 to {"name":"Corridor"}
    Then the response status should be 200
    When this controller is switched on again
    Then the standby should eventually be passive
    And the standby should eventually hold the configuration of this controller
    When I turn to this controller
    Then the rooms should eventually be "1 Corridor"
